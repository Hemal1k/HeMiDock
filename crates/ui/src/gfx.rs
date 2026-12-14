//! Drawing: Direct2D for shapes and pictures, DirectWrite for text.

use crate::{Rect, theme::Color};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Foundation::{GENERIC_WRITE, HMODULE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{BOOL, HSTRING, Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Font {
    Text,
    Semibold,
    Icons,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Start,
    Middle,
    End,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub font: Font,
    pub size: f32,
    pub align: Align,
}

impl Style {
    pub const fn new(font: Font, size: f32, align: Align) -> Style {
        Style { font, size, align }
    }
}

/// The devices of one thread of the interface.
pub struct Gfx {
    /// Made again when the GPU was reset (`renew`).
    device: RefCell<ID2D1Device>,
    d3d: RefCell<ID3D11Device>,
    write: IDWriteFactory,
    text_family: HSTRING,
    icon_family: HSTRING,
    formats: RefCell<HashMap<(Font, u32), IDWriteTextFormat>>,
    /// The bitmaps on the GPU of the pixels drawn (by their number, `Kept`): made once, not on every drawing (it was
    /// the most of the work of the GPU while the mouse went over the icons of Start, 2026-12-09).
    bitmaps: RefCell<HashMap<u64, ID2D1Bitmap>>,
}

/// The Direct3D device and the Direct2D device on it: the graphics card, else drawn by the processor.
fn devices() -> Result<(ID3D11Device, ID2D1Device)> {
    let mut d3d = None;
    for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        // SAFETY: plain creation, the result goes into a local value.
        let made = unsafe {
            D3D11CreateDevice(
                None,
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )
        };
        if made.is_ok() {
            break;
        }
    }
    let d3d: ID3D11Device = d3d.ok_or_else(windows::core::Error::from_thread)?;
    // SAFETY: a COM call on a live object.
    let device = unsafe { D2D1CreateDevice(&d3d.cast::<IDXGIDevice>()?, None)? };
    Ok((d3d, device))
}

/// The errors of a device lost: the GPU was reset (a new driver, a crash of the driver, the card woke up).
pub(crate) fn device_lost(e: &windows::core::Error) -> bool {
    matches!(
        e.code().0 as u32,
        0x887A_0005 | 0x887A_0006 | 0x887A_0007 | 0x887A_0020 | 0x8899_000C
    )
}

impl Gfx {
    pub fn new() -> Result<Gfx> {
        let (d3d, device) = devices()?;
        // SAFETY: COM calls on live objects.
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts: Option<IDWriteFontCollection> = None;
            write.GetSystemFontCollection(&mut fonts, false)?;
            let has = |name: &HSTRING| {
                let (mut at, mut found) = (0, BOOL(0));
                fonts.as_ref().is_some_and(|c| {
                    c.FindFamilyName(name, &mut at, &mut found).is_ok() && found.as_bool()
                })
            };
            // Windows 11 first, then what Windows 10 has
            let first = |a: &str, b: &str| {
                let a = HSTRING::from(a);
                if has(&a) { a } else { HSTRING::from(b) }
            };
            Ok(Gfx {
                text_family: first("Segoe UI Variable Text", "Segoe UI"),
                icon_family: first("Segoe Fluent Icons", "Segoe MDL2 Assets"),
                device: RefCell::new(device),
                d3d: RefCell::new(d3d),
                write,
                formats: RefCell::default(),
                bitmaps: RefCell::default(),
            })
        }
    }

    pub(crate) fn device(&self) -> ID2D1Device {
        self.device.borrow().clone()
    }

    /// The GPU was reset since the devices were made: what was drawn on them is gone.
    pub(crate) fn lost(&self) -> bool {
        // SAFETY: a call on a live object.
        unsafe { self.d3d.borrow().GetDeviceRemovedReason().is_err() }
    }

    /// New devices after the GPU was reset; the bitmaps of the old ones go.
    pub(crate) fn renew(&self) -> Result<()> {
        let (d3d, device) = devices()?;
        *self.d3d.borrow_mut() = d3d;
        *self.device.borrow_mut() = device;
        self.bitmaps.borrow_mut().clear();
        Ok(())
    }

    fn format(&self, font: Font, size: f32) -> Result<IDWriteTextFormat> {
        let key = (font, size.to_bits());
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        let (family, weight) = match font {
            Font::Text => (&self.text_family, DWRITE_FONT_WEIGHT_NORMAL),
            Font::Semibold => (&self.text_family, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            Font::Icons => (&self.icon_family, DWRITE_FONT_WEIGHT_NORMAL),
        };
        // SAFETY: COM calls on live objects, the strings live through them.
        let f = unsafe {
            let f = self.write.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f
        };
        self.formats.borrow_mut().insert(key, f.clone());
        Ok(f)
    }

    /// One line of text in the middle of `height`.
    pub(crate) fn layout(
        &self,
        text: &str,
        style: Style,
        width: f32,
        height: f32,
    ) -> Result<IDWriteTextLayout> {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let format = self.format(style.font, style.size)?;
        // SAFETY: COM calls on live objects.
        unsafe {
            let l = self
                .write
                .CreateTextLayout(&utf16, &format, width, height)?;
            l.SetTextAlignment(match style.align {
                Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            Ok(l)
        }
    }

    /// Text wrapped into lines of `width`, from the top.
    fn wrapped(&self, text: &str, style: Style, width: f32) -> Result<IDWriteTextLayout> {
        self.wrapped_in(text, style, width, 10_000.0)
    }

    fn wrapped_in(
        &self,
        text: &str,
        style: Style,
        width: f32,
        height: f32,
    ) -> Result<IDWriteTextLayout> {
        let l = self.layout(text, style, width.max(1.0), height.max(1.0))?;
        // SAFETY: COM calls on a live object.
        unsafe {
            l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        }
        Ok(l)
    }

    /// The height of text wrapped into lines of `width`.
    pub fn wrapped_height(&self, text: &str, style: Style, width: f32) -> f32 {
        let Ok(l) = self.wrapped(text, style, width) else {
            return 0.0;
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: a COM call into a local struct.
        let _ = unsafe { l.GetMetrics(&mut m) };
        m.height.ceil()
    }

    /// The width of a line of text.
    pub fn measure(&self, text: &str, style: Style) -> f32 {
        let start = Style {
            align: Align::Start,
            ..style
        };
        let Ok(l) = self.layout(text, start, 10_000.0, 100.0) else {
            return 0.0;
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: a COM call into a local struct.
        let _ = unsafe { l.GetMetrics(&mut m) };
        m.widthIncludingTrailingWhitespace.ceil()
    }

    /// Draws without a window: a picture `w` × `h` points at `scale`.
    pub fn off_screen(
        &self,
        w: f32,
        h: f32,
        scale: f32,
        back: Color,
        draw: impl FnOnce(&Painter),
    ) -> Result<Pixels> {
        let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
        let size = D2D_SIZE_U {
            width: pw,
            height: ph,
        };
        // SAFETY: COM calls on live objects; the mapped memory is read row by row within its pitch.
        unsafe {
            let ctx = self
                .device
                .borrow()
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let target = ctx.CreateBitmap(size, None, 0, &bitmap(D2D1_BITMAP_OPTIONS_TARGET))?;
            ctx.SetTarget(&target);
            ctx.SetDpi(96.0 * scale, 96.0 * scale);
            ctx.BeginDraw();
            ctx.Clear(Some(&color(back)));
            draw(&Painter::new(self, &ctx, scale));
            ctx.EndDraw(None, None)?;
            let readable = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            let read = ctx.CreateBitmap(size, None, 0, &bitmap(readable))?;
            read.CopyFromBitmap(None, &target, None)?;
            let map = read.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut data = Vec::with_capacity((pw * ph * 4) as usize);
            for y in 0..ph as usize {
                let row = map.bits.add(y * map.pitch as usize);
                data.extend_from_slice(std::slice::from_raw_parts(row, pw as usize * 4));
            }
            read.Unmap()?;
            Ok(Pixels::new(pw, ph, data))
        }
    }
}

fn bitmap(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        ..Default::default()
    }
}

fn color(c: Color) -> D2D1_COLOR_F {
    let [a, r, g, b] = c.argb().map(|v| v as f32 / 255.0);
    D2D1_COLOR_F { r, g, b, a }
}

/// Pixels of a picture: blue, green, red, alpha (premultiplied). Not changed once drawn: their bitmap on the GPU is
/// kept (a changed picture is a new `Pixels`).
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
    kept: Kept,
}

/// The number of pixels drawn at least once (0: not yet), under which `Gfx` keeps their bitmap; a copy gets a number
/// of its own.
#[derive(Debug, Default)]
struct Kept(AtomicU64);

/// The next number of `Kept`.
static NEXT_KEPT: AtomicU64 = AtomicU64::new(1);
/// The numbers of the pixels gone (on any thread): their bitmaps go at the next drawing.
static GONE: Mutex<Vec<u64>> = Mutex::new(Vec::new());

impl Kept {
    fn number(&self) -> u64 {
        match self.0.load(Ordering::Relaxed) {
            0 => {
                let n = NEXT_KEPT.fetch_add(1, Ordering::Relaxed);
                self.0.store(n, Ordering::Relaxed);
                n
            }
            n => n,
        }
    }
}

impl Clone for Kept {
    fn clone(&self) -> Kept {
        Kept::default()
    }
}

impl PartialEq for Kept {
    fn eq(&self, _: &Kept) -> bool {
        true
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let n = *self.0.get_mut();
        if n != 0
            && let Ok(mut gone) = GONE.lock()
        {
            gone.push(n);
        }
    }
}

impl Pixels {
    pub fn new(w: u32, h: u32, data: Vec<u8>) -> Pixels {
        Pixels {
            w,
            h,
            data,
            kept: Kept::default(),
        }
    }

    /// Without the empty (transparent) margin around, kept square.
    pub fn trimmed(self) -> Pixels {
        let seen = |x: u32, y: u32| self.data[((y * self.w + x) * 4 + 3) as usize] > 8;
        let (mut left, mut top, mut right, mut bottom) = (self.w, self.h, 0, 0);
        for y in 0..self.h {
            for x in 0..self.w {
                if seen(x, y) {
                    (left, top) = (left.min(x), top.min(y));
                    (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
                }
            }
        }
        if right <= left || bottom <= top {
            return self;
        }
        // a square around the middle of what is seen, inside the picture
        let side = (right - left).max(bottom - top).min(self.w.min(self.h));
        let x0 = ((left + right) / 2)
            .saturating_sub(side / 2)
            .min(self.w - side);
        let y0 = ((top + bottom) / 2)
            .saturating_sub(side / 2)
            .min(self.h - side);
        if (x0, y0, side) == (0, 0, self.w) && side == self.h {
            return self;
        }
        let mut data = Vec::with_capacity((side * side * 4) as usize);
        for y in y0..y0 + side {
            let from = ((y * self.w + x0) * 4) as usize;
            data.extend_from_slice(&self.data[from..from + (side * 4) as usize]);
        }
        Pixels::new(side, side, data)
    }

    /// Exactly `size` × `size`: halved with an average as long as it is twice as big, then linear (a plain scaling made light
    /// dots on the edges of icons).
    pub fn scaled(mut self, size: u32) -> Pixels {
        while self.w >= size * 2 && self.h >= size * 2 && self.w > 1 && self.h > 1 {
            let (w, h) = (self.w / 2, self.h / 2);
            let at = |x: u32, y: u32, c: u32| self.data[((y * self.w + x) * 4 + c) as usize] as u32;
            let mut data = Vec::with_capacity((w * h * 4) as usize);
            for (y, x) in (0..h).flat_map(|y| (0..w).map(move |x| (y * 2, x * 2))) {
                for c in 0..4 {
                    let sum = at(x, y, c) + at(x + 1, y, c) + at(x, y + 1, c) + at(x + 1, y + 1, c);
                    data.push(((sum + 2) / 4) as u8);
                }
            }
            self = Pixels::new(w, h, data);
        }
        if (self.w, self.h) == (size, size) || self.w == 0 || self.h == 0 {
            return self;
        }
        let place = |i: u32, from: u32| {
            let p = (i as f32 + 0.5) * from as f32 / size as f32 - 0.5;
            let p = p.clamp(0.0, from as f32 - 1.0);
            (p as u32, (p as u32 + 1).min(from - 1), p.fract())
        };
        let mut data = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            let (y0, y1, fy) = place(y, self.h);
            for x in 0..size {
                let (x0, x1, fx) = place(x, self.w);
                for c in 0..4 {
                    let at = |x: u32, y: u32| self.data[((y * self.w + x) * 4 + c) as usize] as f32;
                    let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
                    let low = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
                    data.push((top * (1.0 - fy) + low * fy).round() as u8);
                }
            }
        }
        Pixels::new(size, size, data)
    }

    /// A picture from the bytes of an image file (PNG, JPEG, …).
    pub fn decode(bytes: &[u8]) -> Result<Pixels> {
        // SAFETY: COM calls on live objects; the buffer has the size of the picture.
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let decoder = wic.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;
            let converter = wic.CreateFormatConverter()?;
            converter.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let (mut w, mut h) = (0, 0);
            converter.GetSize(&mut w, &mut h)?;
            let mut data = vec![0u8; (w * h * 4) as usize];
            converter.CopyPixels(std::ptr::null(), w * 4, &mut data)?;
            Ok(Pixels::new(w, h, data))
        }
    }

    pub fn save_png(&self, file: &std::path::Path) -> Result<()> {
        // SAFETY: COM calls on live objects; the stride and the length match the pixels.
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(file), GENERIC_WRITE.0)?;
            let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or_else(windows::core::Error::from_thread)?;
            frame.Initialize(None)?;
            let source = wic.CreateBitmapFromMemory(
                self.w,
                self.h,
                &GUID_WICPixelFormat32bppPBGRA,
                self.w * 4,
                &self.data,
            )?;
            frame.WriteSource(&source, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()
        }
    }
}

/// Draws in points into a surface.
pub struct Painter<'a> {
    pub gfx: &'a Gfx,
    ctx: &'a ID2D1DeviceContext,
    pub scale: f32,
}

impl<'a> Painter<'a> {
    pub(crate) fn new(gfx: &'a Gfx, ctx: &'a ID2D1DeviceContext, scale: f32) -> Painter<'a> {
        // SAFETY: a COM call on a live object. ClearType does not work on a transparent surface.
        unsafe { ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
        Painter { gfx, ctx, scale }
    }

    /// What `draw` draws is moved by (x, y) points.
    pub fn at(&self, x: f32, y: f32, draw: impl FnOnce(&Painter)) {
        // SAFETY: COM calls on a live object.
        unsafe {
            let mut old = Matrix3x2::default();
            self.ctx.GetTransform(&mut old);
            self.ctx.SetTransform(&(Matrix3x2::translation(x, y) * old));
            draw(self);
            self.ctx.SetTransform(&old);
        }
    }

    /// What `draw` draws is made `f` times bigger around (cx, cy).
    pub fn zoomed(&self, f: f32, cx: f32, cy: f32, draw: impl FnOnce(&Painter)) {
        if f == 1.0 {
            return draw(self);
        }
        // SAFETY: COM calls on a live object.
        unsafe {
            let mut old = Matrix3x2::default();
            self.ctx.GetTransform(&mut old);
            let zoom = Matrix3x2 {
                M11: f,
                M12: 0.0,
                M21: 0.0,
                M22: f,
                M31: cx - f * cx,
                M32: cy - f * cy,
            };
            self.ctx.SetTransform(&(zoom * old));
            draw(self);
            self.ctx.SetTransform(&old);
        }
    }

    /// What `draw` draws is cut at the edges of `r`.
    pub fn clip(&self, r: Rect, draw: impl FnOnce(&Painter)) {
        // SAFETY: COM calls on a live object; every push is followed by its pop.
        unsafe {
            self.ctx
                .PushAxisAlignedClip(&rect(r), D2D1_ANTIALIAS_MODE_ALIASED);
            draw(self);
            self.ctx.PopAxisAlignedClip();
        }
    }

    fn brush(&self, c: Color) -> Option<ID2D1SolidColorBrush> {
        // SAFETY: a COM call on a live object.
        unsafe { self.ctx.CreateSolidColorBrush(&color(c), None) }.ok()
    }

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        if let Some(b) = self.brush(c) {
            // SAFETY: a COM call on live objects.
            unsafe { self.ctx.FillRoundedRectangle(&rounded(r, radius), &b) };
        }
    }

    /// Two colours from the top left to the bottom right corner of a square `size` wide.
    pub fn fill_gradient(&self, r: Rect, radius: f32, size: f32, from: Color, to: Color) {
        let stop = |position, c| D2D1_GRADIENT_STOP {
            position,
            color: color(c),
        };
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: 0.0, Y: 0.0 },
            endPoint: Vector2 { X: size, Y: size },
        };
        let (gamma, mode) = (D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP);
        // SAFETY: COM calls on live objects.
        unsafe {
            let target: &ID2D1RenderTarget = self.ctx;
            let stops = [stop(0.0, from), stop(1.0, to)];
            if let Ok(stops) = target.CreateGradientStopCollection(&stops, gamma, mode)
                && let Ok(b) = self.ctx.CreateLinearGradientBrush(&line, None, &stops)
            {
                self.ctx.FillRoundedRectangle(&rounded(r, radius), &b);
            }
        }
    }

    /// A line one pixel wide inside the edge.
    pub fn outline(&self, r: Rect, radius: f32, c: Color) {
        let px = 1.0 / self.scale;
        if let Some(b) = self.brush(c) {
            let r = rounded(r.inset(px / 2.0), radius);
            // SAFETY: a COM call on live objects.
            unsafe { self.ctx.DrawRoundedRectangle(&r, &b, px, None) };
        }
    }

    /// The edge of a rounded rect in a given width.
    pub fn outline_width(&self, r: Rect, radius: f32, width: f32, c: Color) {
        if let Some(b) = self.brush(c) {
            let r = rounded(r.inset(width / 2.0), radius);
            // SAFETY: a COM call on live objects.
            unsafe { self.ctx.DrawRoundedRectangle(&r, &b, width, None) };
        }
    }

    /// A straight line between two points.
    pub fn line(&self, from: (f32, f32), to: (f32, f32), width: f32, c: Color) {
        if let Some(b) = self.brush(c) {
            let (a, z) = (
                Vector2 {
                    X: from.0,
                    Y: from.1,
                },
                Vector2 { X: to.0, Y: to.1 },
            );
            // SAFETY: a COM call on live objects.
            unsafe { self.ctx.DrawLine(a, z, &b, width, None) };
        }
    }

    /// The moon of Do not disturb as HeMiDock draws it at the clock: an outlined crescent on 16 × 16 ("M9.3,1.6
    /// A6.5,6.5 0 1 0 14.6,10.9 A5.3,5.3 0 0 1 9.3,1.6 Z", stroke 1.3), scaled into the square `r`.
    pub fn moon(&self, r: Rect, c: Color) {
        let Some(b) = self.brush(c) else { return };
        let k = r.w.min(r.h) / 16.0;
        let (x, y) = (r.x + (r.w - 16.0 * k) / 2.0, r.y + (r.h - 16.0 * k) / 2.0);
        let at = |px: f32, py: f32| Vector2 {
            X: x + px * k,
            Y: y + py * k,
        };
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        // SAFETY: COM calls on live objects; the sink is closed before the geometry is drawn.
        unsafe {
            let Ok(factory) = self.ctx.GetFactory() else {
                return;
            };
            let Ok(path) = factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else { return };
            sink.BeginFigure(at(9.3, 1.6), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: at(14.6, 10.9),
                size: D2D_SIZE_F {
                    width: 6.5 * k,
                    height: 6.5 * k,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_LARGE,
            });
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: at(9.3, 1.6),
                size: D2D_SIZE_F {
                    width: 5.3 * k,
                    height: 5.3 * k,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_err() {
                return;
            }
            let style = factory.CreateStrokeStyle(&props, None).ok();
            self.ctx.DrawGeometry(&path, &b, 1.3 * k, style.as_ref());
        }
    }

    /// Lines through the points with round ends and joins (a `Polyline` with round caps).
    pub fn polyline(&self, points: &[(f32, f32)], width: f32, c: Color) {
        let Some(b) = self.brush(c) else { return };
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        // SAFETY: COM calls on live objects.
        unsafe {
            let style = self
                .ctx
                .GetFactory()
                .and_then(|f| f.CreateStrokeStyle(&props, None))
                .ok();
            // round ends meet as a round join
            for pair in points.windows(2) {
                let a = Vector2 {
                    X: pair[0].0,
                    Y: pair[0].1,
                };
                let z = Vector2 {
                    X: pair[1].0,
                    Y: pair[1].1,
                };
                self.ctx.DrawLine(a, z, &b, width, style.as_ref());
            }
        }
    }

    /// One line, cut with "…" when it does not fit.
    pub fn text(&self, text: &str, r: Rect, style: Style, c: Color) {
        let Ok(l) = self.gfx.layout(text, style, r.w.max(0.0), r.h) else {
            return;
        };
        let Some(b) = self.brush(c) else { return };
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            ..Default::default()
        };
        let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        // SAFETY: COM calls on live objects.
        unsafe {
            if let Ok(sign) = self.gfx.write.CreateEllipsisTrimmingSign(&l) {
                let _ = l.SetTrimming(&trim, &sign);
            }
            self.ctx
                .DrawTextLayout(Vector2 { X: r.x, Y: r.y }, &l, &b, options);
        }
    }

    /// Text in lines as wide as `r`, from its top.
    pub fn text_wrapped(&self, text: &str, r: Rect, style: Style, c: Color) {
        let Ok(l) = self.gfx.wrapped(text, style, r.w) else {
            return;
        };
        let Some(b) = self.brush(c) else { return };
        let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        // SAFETY: a COM call on live objects.
        unsafe {
            self.ctx
                .DrawTextLayout(Vector2 { X: r.x, Y: r.y }, &l, &b, options);
        }
    }

    /// Text in lines as wide as `r`, from its top; what does not fit into its height ends with "…".
    pub fn text_wrapped_cut(&self, text: &str, r: Rect, style: Style, c: Color) {
        let Ok(l) = self.gfx.wrapped_in(text, style, r.w, r.h) else {
            return;
        };
        let Some(b) = self.brush(c) else { return };
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            ..Default::default()
        };
        let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP;
        // SAFETY: COM calls on live objects.
        unsafe {
            if let Ok(sign) = self.gfx.write.CreateEllipsisTrimmingSign(&l) {
                let _ = l.SetTrimming(&trim, &sign);
            }
            self.ctx
                .DrawTextLayout(Vector2 { X: r.x, Y: r.y }, &l, &b, options);
        }
    }

    pub fn glyph(&self, glyph: char, r: Rect, size: f32, c: Color) {
        let style = Style::new(Font::Icons, size, Align::Middle);
        self.text(glyph.encode_utf8(&mut [0; 4]), r, style, c);
    }

    /// The picture filling a rounded rectangle (a circle for a square with half its width), cut to its middle.
    /// The bitmap of the pixels on the GPU: kept from the first drawing.
    fn bitmap_of(&self, p: &Pixels) -> Option<ID2D1Bitmap> {
        let mut kept = self.gfx.bitmaps.borrow_mut();
        if let Ok(mut gone) = GONE.try_lock()
            && !gone.is_empty()
        {
            for n in gone.drain(..) {
                kept.remove(&n);
            }
        }
        let n = p.kept.number();
        if let Some(b) = kept.get(&n) {
            return Some(b.clone());
        }
        let size = D2D_SIZE_U {
            width: p.w,
            height: p.h,
        };
        // SAFETY: the pixels have w × h × 4 bytes and the pitch w × 4.
        let b: ID2D1Bitmap = unsafe {
            let data = Some(p.data.as_ptr().cast());
            let props = bitmap(D2D1_BITMAP_OPTIONS_NONE);
            self.ctx
                .CreateBitmap(size, data, p.w * 4, &props)
                .ok()?
                .cast()
                .ok()?
        };
        kept.insert(n, b.clone());
        Some(b)
    }

    pub fn picture_round(&self, p: &Pixels, r: Rect, radius: f32) {
        let scale = (r.w / p.w as f32).max(r.h / p.h as f32);
        let (x, y) = (
            r.x + (r.w - p.w as f32 * scale) / 2.0,
            r.y + (r.h - p.h as f32 * scale) / 2.0,
        );
        let Some(b) = self.bitmap_of(p) else {
            return;
        };
        // SAFETY: COM calls on live objects.
        unsafe {
            let brush_props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            };
            if let Ok(brush) = self.ctx.CreateBitmapBrush(&b, Some(&brush_props), None) {
                brush
                    .SetTransform(&(Matrix3x2::scale(scale, scale) * Matrix3x2::translation(x, y)));
                self.ctx.FillRoundedRectangle(&rounded(r, radius), &brush);
            }
        }
    }

    pub fn picture(&self, p: &Pixels, r: Rect) {
        let to = rect(r);
        let mode = D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC;
        if let Some(b) = self.bitmap_of(p) {
            // SAFETY: COM calls on live objects.
            unsafe { self.ctx.DrawBitmap(&b, Some(&to), 1.0, mode, None, None) };
        }
    }
}

fn rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

fn rounded(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect(r),
        radiusX: radius,
        radiusY: radius,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logos_lose_their_empty_margin() {
        // 8 × 8, seen only in 3 × 2 from (2, 3): a square of 3 around it
        let mut data = vec![0u8; 8 * 8 * 4];
        for (x, y) in [(2, 3), (3, 3), (4, 3), (2, 4), (3, 4), (4, 4)] {
            data[(y * 8 + x) * 4 + 3] = 255;
        }
        let p = Pixels::new(8, 8, data).trimmed();
        assert_eq!((p.w, p.h), (3, 3));
        assert_eq!(p.data.len(), 3 * 3 * 4);
        // nothing seen: as it was
        let empty = Pixels::new(4, 4, vec![0; 64]);
        assert_eq!(empty.trimmed().w, 4);
    }

    #[test]
    fn pictures_are_scaled_exactly() {
        let white = |w, h| Pixels::new(w, h, vec![255; (w * h * 4) as usize]);
        for size in [16, 34, 48, 100, 128, 200] {
            assert_eq!(white(128, 128).scaled(size), white(size, size));
        }
    }
}
