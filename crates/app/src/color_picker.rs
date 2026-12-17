//! A modern choice of a colour (asked 2026-12-06, instead of the colour dialog of Windows; HeMiDock has the ColorPicker
//! of WinUI): a spectrum of hue and saturation, a slider of brightness, the colour and its "#RRGGBB" to type. Enter or
//! OK confirms, Esc, Cancel or closing the window cancels.

use crate::control::on_accent;
use logic::text::t;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use ui::*;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::core::Result;

const TITLE: Style = Style::new(Font::Semibold, 18.0, Align::Start);
const BUTTON: Style = Style::new(Font::Text, 14.0, Align::Middle);
const SIZE: (f32, f32) = (460.0, 400.0);
const SPECTRUM: Rect = Rect::new(24.0, 60.0, 260.0, 200.0);
const SLIDER: Rect = Rect::new(24.0, 276.0, 260.0, 14.0);
const PREVIEW: Rect = Rect::new(304.0, 60.0, 132.0, 72.0);
const FIELD: Rect = Rect::new(304.0, 148.0, 132.0, 32.0);

type Answer = Box<dyn FnOnce(String)>;

/// Hue (0–360), saturation and value (0–1) to 0xRRGGBB.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> u32 {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h.rem_euclid(360.0) / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// 0xRRGGBB to hue, saturation and value.
pub fn rgb_to_hsv(rgb: u32) -> (f32, f32, f32) {
    let [r, g, b] = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8].map(|c| f32::from(c) / 255.0);
    let most = r.max(g).max(b);
    let d = most - r.min(g).min(b);
    let h = if d == 0.0 {
        0.0
    } else if most == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if most == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if most == 0.0 { 0.0 } else { d / most };
    (h, s, most)
}

/// "#RRGGBB" or "RRGGBB" to 0xRRGGBB.
pub fn parse_hex(text: &str) -> Option<u32> {
    let hex = text.trim().trim_start_matches('#');
    (hex.len() == 6).then(|| u32::from_str_radix(hex, 16).ok())?
}

fn pixels(w: u32, h: u32, color: impl Fn(f32, f32) -> u32) -> Pixels {
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let rgb = color(
                x as f32 / (w - 1).max(1) as f32,
                y as f32 / (h - 1).max(1) as f32,
            );
            data.extend([rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8, 255]);
        }
    }
    Pixels::new(w, h, data)
}

pub struct ColorPicker {
    window: Rc<Window>,
    layer: RefCell<Option<Layer>>,
    field: RefCell<TextField>,
    hsv: Cell<(f32, f32, f32)>,
    /// What the mouse moves: 0 = the spectrum, 1 = the slider.
    dragging: Cell<Option<u8>>,
    /// The button under the mouse: 0 = OK, 1 = Cancel.
    hot: Cell<Option<usize>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<usize>,
    answer: RefCell<Option<Answer>>,
    spectrum: Pixels,
}

impl ColorPicker {
    pub fn new(ui: &Rc<Ui>) -> Result<Rc<ColorPicker>> {
        let window = Window::new(ui, logic::brand::NAME, WindowKind::Dialog)?;
        // hue across, saturation down (as the spectrum of WinUI), at full brightness
        let spectrum = pixels(180, 120, |x, y| hsv_to_rgb(x * 360.0, 1.0 - y, 1.0));
        let me = Rc::new(ColorPicker {
            window,
            layer: RefCell::default(),
            field: RefCell::default(),
            hsv: Cell::new((0.0, 0.0, 1.0)),
            dragging: Cell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            answer: RefCell::default(),
            spectrum,
        });
        let weak: Weak<dyn Handler> = Rc::downgrade(&me) as Weak<ColorPicker>;
        me.window.set_handler(weak);
        Ok(me)
    }

    fn rgb(&self) -> u32 {
        let (h, s, v) = self.hsv.get();
        hsv_to_rgb(h, s, v)
    }

    /// The text of the field from the colour now.
    fn write_hex(&self) {
        let mut field = self.field.borrow_mut();
        field.clear();
        field.insert(&format!("#{:06X}", self.rgb()));
    }

    /// Opens on `hex`; `answer` gets "#RRGGBB" when it is confirmed.
    pub fn ask(&self, hex: &str, answer: impl FnOnce(String) + 'static) -> Result<()> {
        self.hsv.set(rgb_to_hsv(parse_hex(hex).unwrap_or(0x0078D4)));
        *self.answer.borrow_mut() = Some(Box::new(answer));
        self.window.set_title(t("Choose a colour"));
        self.write_hex();
        let mut at = POINT::default();
        // SAFETY: a local struct.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) };
        let (work, scale) = monitor_work_area(Some(at));
        let (w, h) = ((SIZE.0 * scale) as i32, (SIZE.1 * scale) as i32);
        let left = work.left + (work.right - work.left - w) / 2;
        let top = work.top + (work.bottom - work.top - h) / 2;
        self.window.place(RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        });
        self.window.show();
        self.resize()
    }

    fn done(&self, confirmed: bool) {
        self.dragging.set(None);
        self.window.release_capture();
        self.window.hide();
        let hex = format!("#{:06X}", self.rgb());
        if let Some(answer) = self.answer.take()
            && confirmed
        {
            answer(hex);
        }
    }

    fn resize(&self) -> Result<()> {
        let (w, h) = self.window.client_size();
        let ui = self.window.ui();
        self.window.clear()?;
        let layer = Layer::new(ui, w.max(1.0), h.max(1.0), self.window.scale())?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        self.redraw()
    }

    fn redraw(&self) -> Result<()> {
        let layer = self.layer.borrow();
        let Some(layer) = layer.as_ref() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let c = ui.palette();
        let (w, h) = self.window.client_size();
        self.fade.set_speed(ui.speed());
        self.fade.follow(self.hot.get());
        layer.draw(ui, |p| self.paint(p, w, h, &c))?;
        // the highlight still changing: drawn again in a moment
        if self.fade.running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        Ok(())
    }

    fn paint(&self, p: &Painter, w: f32, h: f32, c: &Palette) {
        p.fill(
            Rect::new(0.0, 0.0, w, h),
            0.0,
            crate::settings::window::back(c),
        );
        let title = Rect::new(24.0, 18.0, w - 48.0, 28.0);
        p.text(t("Choose a colour"), title, TITLE, c.text);
        let (hue, s, v) = self.hsv.get();
        // the spectrum and its mark
        p.picture_round(&self.spectrum, SPECTRUM, ITEM_RADIUS);
        p.outline(SPECTRUM, ITEM_RADIUS, c.control_stroke);
        let mx = SPECTRUM.x + hue / 360.0 * SPECTRUM.w;
        let my = SPECTRUM.y + (1.0 - s) * SPECTRUM.h;
        let ring = Rect::new(mx - 7.0, my - 7.0, 14.0, 14.0);
        p.outline_width(ring, 7.0, 3.0, Color(0xFF00_0000));
        p.outline_width(ring.inset(1.0), 6.0, 1.5, Color::WHITE);
        // the slider of brightness: from black to the colour at full brightness
        let full = hsv_to_rgb(hue, s, 1.0);
        let slider = pixels(64, 1, |x, _| {
            let [r, g, b] = [full >> 16 & 0xFF, full >> 8 & 0xFF, full & 0xFF]
                .map(|c| (c as f32 * x).round() as u32);
            r << 16 | g << 8 | b
        });
        p.picture_round(&slider, SLIDER, SLIDER.h / 2.0);
        p.outline(SLIDER, SLIDER.h / 2.0, c.control_stroke);
        let tx = SLIDER.x + v * SLIDER.w;
        let thumb = Rect::new(tx - 9.0, SLIDER.y + SLIDER.h / 2.0 - 9.0, 18.0, 18.0);
        p.fill(thumb, 9.0, c.control);
        p.outline(thumb, 9.0, c.control_stroke);
        p.fill(thumb.inset(5.0), 4.0, c.accent);
        // the colour and its text
        p.fill(PREVIEW, ITEM_RADIUS, Color(0xFF00_0000 | self.rgb()));
        p.outline(PREVIEW, ITEM_RADIUS, c.control_stroke);
        p.fill(FIELD, CONTROL_RADIUS, c.control);
        p.outline(FIELD, CONTROL_RADIUS, c.control_stroke);
        // as in Windows: only while the field has the keyboard
        if self.window.active() {
            ui::field_line(p, FIELD, c);
        }
        let inner = Rect::new(FIELD.x + 11.0, FIELD.y, FIELD.w - 22.0, FIELD.h);
        p.clip(inner, |p| self.field.borrow().paint(p, inner, "", c));
        let [ok, cancel] = buttons(w, h);
        p.fill(ok, CONTROL_RADIUS, c.accent);
        self.fade.hover().fill(p, 0, ok, CONTROL_RADIUS, c.hover);
        p.text(t("OK"), ok, BUTTON, on_accent(c));
        p.fill(cancel, CONTROL_RADIUS, c.control);
        p.outline(cancel, CONTROL_RADIUS, c.control_stroke);
        self.fade
            .hover()
            .fill(p, 1, cancel, CONTROL_RADIUS, c.hover);
        p.text(t("Cancel"), cancel, BUTTON, c.text);
    }

    /// A picture of the choice, to look at without the window.
    #[cfg(test)]
    pub fn picture(&self, hex: &str, c: &Palette) -> Result<Pixels> {
        self.hsv.set(rgb_to_hsv(parse_hex(hex).unwrap_or(0)));
        self.write_hex();
        let (w, h) = SIZE;
        let gfx = self.window.ui().gfx();
        gfx.off_screen(w, h, 1.0, crate::settings::window::back(c), |p| {
            self.paint(p, w, h, c)
        })
    }

    /// The mouse on the spectrum or the slider moves the colour.
    fn drag(&self, what: u8, x: f32, y: f32) {
        let (mut h, mut s, mut v) = self.hsv.get();
        if what == 0 {
            h = ((x - SPECTRUM.x) / SPECTRUM.w).clamp(0.0, 1.0) * 359.9;
            s = 1.0 - ((y - SPECTRUM.y) / SPECTRUM.h).clamp(0.0, 1.0);
        } else {
            v = ((x - SLIDER.x) / SLIDER.w).clamp(0.0, 1.0);
        }
        self.hsv.set((h, s, v));
        self.write_hex();
    }

    /// The typed text, when it is a colour.
    fn typed(&self) {
        if let Some(rgb) = parse_hex(self.field.borrow().text()) {
            self.hsv.set(rgb_to_hsv(rgb));
        }
    }

    fn handle(&self, e: Event) -> Result<()> {
        match e {
            Event::Timer(FADE_TIMER) | Event::Active(_) => self.redraw()?,
            Event::Size | Event::Scale | Event::Theme => self.resize()?,
            Event::Close => self.done(false),
            Event::Key(VK_RETURN, _) => {
                self.typed();
                self.done(true);
            }
            Event::Key(VK_ESCAPE, _) => self.done(false),
            Event::Key(key, mods) => {
                if self.field.borrow_mut().key(self.window.hwnd(), key, mods) {
                    self.typed();
                    self.redraw()?;
                }
            }
            Event::Char(ch) => {
                self.field.borrow_mut().insert(ch.encode_utf8(&mut [0; 4]));
                self.typed();
                self.redraw()?;
            }
            Event::Down(Button::Left, x, y) => {
                let what = if SPECTRUM.contains(x, y) {
                    Some(0)
                } else if SLIDER.inset(-8.0).contains(x, y) {
                    Some(1)
                } else {
                    None
                };
                if let Some(what) = what {
                    self.dragging.set(Some(what));
                    self.window.capture();
                    self.drag(what, x, y);
                    self.redraw()?;
                }
            }
            Event::Move(x, y) => {
                if let Some(what) = self.dragging.get() {
                    self.drag(what, x, y);
                    self.redraw()?;
                    return Ok(());
                }
                let (w, h) = self.window.client_size();
                let hot = buttons(w, h).iter().position(|b| b.contains(x, y));
                if self.hot.replace(hot) != hot {
                    self.redraw()?;
                }
            }
            Event::Leave => {
                if self.hot.take().is_some() {
                    self.redraw()?;
                }
            }
            Event::Up(Button::Left, x, y) => {
                if self.dragging.take().is_some() {
                    self.window.release_capture();
                    return Ok(());
                }
                let (w, h) = self.window.client_size();
                match buttons(w, h).iter().position(|b| b.contains(x, y)) {
                    Some(0) => {
                        self.typed();
                        self.done(true);
                    }
                    Some(_) => self.done(false),
                    None if FIELD.contains(x, y) => {
                        let gfx = self.window.ui().gfx();
                        self.field
                            .borrow_mut()
                            .click(gfx, x - FIELD.x - 11.0, false);
                        self.redraw()?;
                    }
                    None => {}
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// OK and Cancel at the bottom right.
fn buttons(w: f32, h: f32) -> [Rect; 2] {
    let y = h - 24.0 - 32.0;
    let cancel = Rect::new(w - 24.0 - 90.0, y, 90.0, 32.0);
    [Rect::new(cancel.x - 8.0 - 90.0, y, 90.0, 32.0), cancel]
}

impl Handler for ColorPicker {
    fn event(&self, e: Event) {
        if let Err(err) = self.handle(e) {
            crate::diag::error("colour", &err.to_string());
        }
    }
}

/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_there_and_back() {
        for rgb in [0x0078D4, 0xC239B3, 0x000000, 0xFFFFFF, 0x3FB950, 0xFF7AB6] {
            let (h, s, v) = rgb_to_hsv(rgb);
            assert_eq!(hsv_to_rgb(h, s, v), rgb, "{rgb:06X}");
        }
        assert_eq!(parse_hex("#0078d4"), Some(0x0078D4));
        assert_eq!(parse_hex("0078D4"), Some(0x0078D4));
        assert_eq!(parse_hex("#0078D"), None);
        assert_eq!(parse_hex("#GG78D4"), None);
    }
}
