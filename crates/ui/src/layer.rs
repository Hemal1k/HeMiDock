//! A drawn part of a window that the compositor can move, scale and fade on its own.

use crate::{Painter, Ui};
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Graphics::SizeInt32;
use windows::UI::Composition::{CompositionDrawingSurface, SpriteVisual, Visual};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::System::WinRT::Composition::ICompositionDrawingSurfaceInterop;
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2, Vector3};

pub struct Layer {
    sprite: SpriteVisual,
    surface: CompositionDrawingSurface,
    scale: f32,
}

impl Layer {
    /// `w` × `h` points at `scale` pixels in a point.
    pub fn new(ui: &Ui, w: f32, h: f32, scale: f32) -> Result<Layer> {
        let size = SizeInt32 {
            Width: (w * scale).round().max(1.0) as i32,
            Height: (h * scale).round().max(1.0) as i32,
        };
        let surface = ui.graphics().CreateDrawingSurface2(
            size,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let c = ui.compositor();
        let sprite = c.CreateSpriteVisual()?;
        sprite.SetBrush(&c.CreateSurfaceBrushWithSurface(&surface)?)?;
        let size = Vector2 {
            X: size.Width as f32,
            Y: size.Height as f32,
        };
        sprite.SetSize(size)?;
        // it grows from its middle
        sprite.SetCenterPoint(Vector3 {
            X: size.X / 2.0,
            Y: size.Y / 2.0,
            Z: 0.0,
        })?;
        Ok(Layer {
            sprite,
            surface,
            scale,
        })
    }

    pub(crate) fn surface(&self) -> &CompositionDrawingSurface {
        &self.surface
    }

    pub fn visual(&self) -> Result<Visual> {
        self.sprite.cast()
    }

    /// A place in the window (points) in whole pixels, so that text stays sharp.
    pub fn pixel_place(&self, x: f32, y: f32) -> Vector2 {
        Vector2 {
            X: (x * self.scale).round(),
            Y: (y * self.scale).round(),
        }
    }

    pub fn place(&self, x: f32, y: f32) -> Result<()> {
        let p = self.pixel_place(x, y);
        self.sprite.SetOffset(Vector3 {
            X: p.X,
            Y: p.Y,
            Z: 0.0,
        })
    }

    /// To a place in the window (points, in whole pixels) for `length` ms (`motion::move_to`; 0: with the next frame).
    pub fn go(&self, x: f32, y: f32, length: f32) -> Result<()> {
        let p = self.pixel_place(x, y);
        crate::motion::move_to(&self.visual()?, p.X, p.Y, length)
    }

    /// Fades to `to` for `length` ms (0: with the next frame).
    pub fn fade(&self, to: f32, length: f32) -> Result<()> {
        crate::motion::fade_to(&self.visual()?, to, length)
    }

    pub fn set_opacity(&self, to: f32) -> Result<()> {
        self.sprite.SetOpacity(to)
    }

    pub fn set_scale(&self, f: f32) -> Result<()> {
        self.sprite.SetScale(Vector3 { X: f, Y: f, Z: 1.0 })
    }

    pub fn draw(&self, ui: &Ui, draw: impl FnOnce(&Painter)) -> Result<()> {
        let drawn = self.draw_now(ui, draw);
        // the GPU was reset: new devices, and all is drawn again a moment later
        if let Err(e) = &drawn
            && crate::gfx::device_lost(e)
        {
            ui.renew();
        }
        drawn
    }

    fn draw_now(&self, ui: &Ui, draw: impl FnOnce(&Painter)) -> Result<()> {
        let interop: ICompositionDrawingSurfaceInterop = self.surface.cast()?;
        let mut at = POINT::default();
        // SAFETY: COM calls on live objects; EndDraw always follows a successful BeginDraw.
        unsafe {
            let ctx: ID2D1DeviceContext = interop.BeginDraw(None, &mut at)?;
            // the surface is a part of a bigger texture, at a place that differs from one drawing to the next: points
            // become pixels and the place is added in whole pixels. With the DPI of the scale the place was divided by it
            // (at 150 % never exact), and text and lines on half a pixel jumped by one pixel from drawing to drawing.
            ctx.SetDpi(96.0, 96.0);
            ctx.Clear(None);
            let s = self.scale;
            ctx.SetTransform(&Matrix3x2 {
                M11: s,
                M12: 0.0,
                M21: 0.0,
                M22: s,
                M31: at.x as f32,
                M32: at.y as f32,
            });
            crate::fade::set_layer(self as *const Self as usize);
            draw(&Painter::new(ui.gfx(), &ctx, self.scale));
            interop.EndDraw()
        }
    }
}
