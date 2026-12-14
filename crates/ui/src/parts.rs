//! Parts of a window that the compositor moves and sizes on its own (`motion::move_to`, `motion::size_to`): a card drawn
//! as a rounded rectangle and a group that shows only what is inside it. With the panel of a window (`use_panel`) they
//! change together, in the same frames.

use crate::{Color, Rect, Ui, motion};
use windows::UI::Color as UiColor;
use windows::UI::Composition::{
    CompositionColorBrush, CompositionRoundedRectangleGeometry, CompositionShape, ContainerVisual,
    ShapeVisual, Visual,
};
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

fn ui_color(c: Color) -> UiColor {
    let [a, r, g, b] = c.argb();
    UiColor {
        A: a,
        R: r,
        G: g,
        B: b,
    }
}

/// A rounded rectangle, filled and outlined, whose place and size change smoothly.
pub struct Plate {
    visual: ShapeVisual,
    shape: CompositionRoundedRectangleGeometry,
    fill: CompositionColorBrush,
    line: CompositionColorBrush,
    scale: f32,
}

impl Plate {
    /// Corners of `radius` points.
    pub fn new(ui: &Ui, radius: f32, scale: f32) -> Result<Plate> {
        let c = ui.compositor();
        let shape = c.CreateRoundedRectangleGeometry()?;
        let r = radius * scale;
        shape.SetCornerRadius(Vector2 { X: r, Y: r })?;
        let fill = c.CreateColorBrush()?;
        let line = c.CreateColorBrush()?;
        let sprite = c.CreateSpriteShapeWithGeometry(&shape)?;
        sprite.SetFillBrush(&fill)?;
        sprite.SetStrokeBrush(&line)?;
        sprite.SetStrokeThickness(1.0)?;
        let visual = c.CreateShapeVisual()?;
        visual.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        visual
            .Shapes()?
            .Append(&sprite.cast::<CompositionShape>()?)?;
        Ok(Plate {
            visual,
            shape,
            fill,
            line,
            scale,
        })
    }

    pub fn visual(&self) -> Result<Visual> {
        self.visual.cast()
    }

    pub fn colors(&self, fill: Color, line: Color) -> Result<()> {
        self.fill.SetColor(ui_color(fill))?;
        self.line.SetColor(ui_color(line))
    }

    /// To `r` (points; the line half a pixel inside), for `length` ms (0: with the next frame).
    pub fn set(&self, r: Rect, length: f32) -> Result<()> {
        let s = self.scale;
        let (x, y) = ((r.x * s).round() + 0.5, (r.y * s).round() + 0.5);
        let (w, h) = ((r.w * s).round() - 1.0, (r.h * s).round() - 1.0);
        let offset = Vector2 { X: x, Y: y };
        // the place of the shape: a Vector2 as the size
        let c = self.shape.Compositor()?;
        let a = c.CreateVector2KeyFrameAnimation()?;
        if length > 0.0 {
            a.InsertExpressionKeyFrame(0.0, windows::core::h!("this.StartingValue"))?;
        } else {
            a.InsertKeyFrame(0.0, offset)?;
        }
        a.InsertKeyFrameWithEasingFunction(1.0, offset, &motion::settle_curve(&c)?)?;
        a.SetDuration(motion::ms(length.max(1.0)))?;
        self.shape.StartAnimation(windows::core::h!("Offset"), &a)?;
        motion::size_to(&self.shape, w.max(0.0), h.max(0.0), length)
    }
}

/// A part that shows only what is inside its size (a list), with an inner part that scrolls.
pub struct Group {
    visual: ContainerVisual,
    inner: ContainerVisual,
    scale: f32,
}

impl Group {
    pub fn new(ui: &Ui, scale: f32) -> Result<Group> {
        let c = ui.compositor();
        let visual = c.CreateContainerVisual()?;
        visual.SetClip(&c.CreateInsetClip()?)?;
        let inner = c.CreateContainerVisual()?;
        visual.Children()?.InsertAtTop(&inner)?;
        Ok(Group {
            visual,
            inner,
            scale,
        })
    }

    pub fn visual(&self) -> Result<Visual> {
        self.visual.cast()
    }

    /// Into the part that scrolls.
    pub fn add(&self, v: &Visual) -> Result<()> {
        self.inner.Children()?.InsertAtTop(v)
    }

    /// Over the part that scrolls, not scrolled (a scroll bar).
    pub fn add_fixed(&self, v: &Visual) -> Result<()> {
        self.visual.Children()?.InsertAtTop(v)
    }

    pub fn remove(&self, v: &Visual) -> Result<()> {
        let _ = self.inner.Children()?.Remove(v);
        Ok(())
    }

    /// To `r` (points), for `length` ms (0: with the next frame).
    pub fn set(&self, r: Rect, length: f32) -> Result<()> {
        let s = self.scale;
        let v: Visual = self.visual.cast()?;
        motion::move_to(&v, (r.x * s).round(), (r.y * s).round(), length)?;
        motion::size_to(&v, (r.w * s).round(), (r.h * s).round(), length)
    }

    /// Scrolled by `y` points.
    pub fn scroll_to(&self, y: f32, length: f32) -> Result<()> {
        let v: Visual = self.inner.cast()?;
        motion::move_to(&v, 0.0, -(y * self.scale).round(), length)
    }
}
