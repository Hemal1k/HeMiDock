//! Animations run by the compositor of Windows, so they stay smooth while the app works.

use windows::Foundation::TimeSpan;
use windows::UI::Composition::{
    CompositionEasingFunction, CompositionObject, Compositor, ICompositionAnimationBase, Visual,
};
use windows::core::{Interface, Result, h};
use windows_numerics::{Vector2, Vector3};

pub fn ms(ms: f32) -> TimeSpan {
    TimeSpan {
        Duration: (ms * 10_000.0) as i64,
    }
}

/// A soft stop, as Windows 11.
fn ease(c: &Compositor) -> Result<CompositionEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.1, Y: 0.9 }, Vector2 { X: 0.2, Y: 1.0 })?
        .cast()
}

/// The curve of the parts of a window that change their place or size together (`move_to`, `size_to`): a soft stop.
pub(crate) fn settle_curve(c: &Compositor) -> Result<CompositionEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.33, Y: 1.0 }, Vector2 { X: 0.68, Y: 1.0 })?
        .cast()
}

/// The property `name` (a `Vector3` or a `Vector2`) of a visual, geometry or clip goes to `to`, from where it is now
/// (also in the middle of another change), for `length` ms with a soft stop; without animations (0) with the next frame.
/// Changes of the same length started together keep together: a part moved by as much as its panel the other way stands
/// still on the screen.
fn go<T: Interface>(object: &T, name: &str, to: Vector3, two: bool, length: f32) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let c = object.Compositor()?;
    let name = windows::core::HSTRING::from(name);
    let length = length.max(1.0);
    if two {
        let a = c.CreateVector2KeyFrameAnimation()?;
        let to = Vector2 { X: to.X, Y: to.Y };
        if length > 1.0 {
            a.InsertExpressionKeyFrame(0.0, h!("this.StartingValue"))?;
        } else {
            a.InsertKeyFrame(0.0, to)?;
        }
        a.InsertKeyFrameWithEasingFunction(1.0, to, &settle_curve(&c)?)?;
        a.SetDuration(ms(length))?;
        object.StartAnimation(&name, &a)
    } else {
        let a = c.CreateVector3KeyFrameAnimation()?;
        if length > 1.0 {
            a.InsertExpressionKeyFrame(0.0, h!("this.StartingValue"))?;
        } else {
            a.InsertKeyFrame(0.0, to)?;
        }
        a.InsertKeyFrameWithEasingFunction(1.0, to, &settle_curve(&c)?)?;
        a.SetDuration(ms(length))?;
        object.StartAnimation(&name, &a)
    }
}

/// The place of a visual (pixels) goes to `to` (`go`).
pub fn move_to(v: &Visual, x: f32, y: f32, length: f32) -> Result<()> {
    go(v, "Offset", Vector3 { X: x, Y: y, Z: 0.0 }, false, length)
}

/// The size of a visual, a geometry or a clip (pixels) goes to `w` × `h` (`go`).
pub fn size_to<T: Interface>(object: &T, w: f32, h: f32, length: f32) -> Result<()> {
    go(object, "Size", Vector3 { X: w, Y: h, Z: 0.0 }, true, length)
}

/// Fades to `to` from where it is now, for `length` ms (0: with the next frame).
pub fn fade_to(v: &Visual, to: f32, length: f32) -> Result<()> {
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    let length = length.max(1.0);
    if length > 1.0 {
        a.InsertExpressionKeyFrame(0.0, h!("this.StartingValue"))?;
    } else {
        a.InsertKeyFrame(0.0, to)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &settle_curve(&c)?)?;
    a.SetDuration(ms(length))?;
    v.StartAnimation(h!("Opacity"), &a)
}

/// Comes in: moved by `from` (pixels) and transparent at first, to its place `to`. Without animations (length 0) at once.
pub fn come_in(v: &Visual, from: Vector2, to: Vector2, length: f32) -> Result<()> {
    if length <= 0.0 {
        return Ok(());
    }
    let c = v.Compositor()?;
    let at = |p: Vector2| Vector3 {
        X: p.X,
        Y: p.Y,
        Z: 0.0,
    };
    let slide = c.CreateVector3KeyFrameAnimation()?;
    slide.InsertKeyFrame(0.0, at(to + from))?;
    slide.InsertKeyFrameWithEasingFunction(1.0, at(to), &ease(&c)?)?;
    slide.SetDuration(ms(length))?;
    let fade = c.CreateScalarKeyFrameAnimation()?;
    fade.InsertKeyFrame(0.0, 0.0)?;
    fade.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease(&c)?)?;
    fade.SetDuration(ms(length * 0.75))?;
    v.StartAnimation(h!("Offset"), &slide)?;
    v.StartAnimation(h!("Opacity"), &fade)
}

/// Two hops up, the second one lower (an app starts): `height` in pixels, from its place `at`. 560 ms at speed 1.
pub fn bounce(v: &Visual, at: Vector2, height: f32, speed: f32) -> Result<()> {
    const LENGTH: f32 = 560.0;
    const STEPS: u32 = 28;
    let c = v.Compositor()?;
    let a = c.CreateVector3KeyFrameAnimation()?;
    let linear = c.CreateLinearEasingFunction()?;
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        // (start, length, height) of the hop
        let (from, length, top) = if t * LENGTH < 320.0 {
            (0.0, 320.0, 1.0)
        } else {
            (320.0, 240.0, 0.45)
        };
        let hop = (t * LENGTH - from) / length;
        let p = Vector3 {
            X: at.X,
            Y: at.Y - height * top * 4.0 * hop * (1.0 - hop),
            Z: 0.0,
        };
        a.InsertKeyFrameWithEasingFunction(t, p, &linear)?;
    }
    a.SetDuration(ms(LENGTH * speed))?;
    v.StartAnimation(h!("Offset"), &a)
}

/// From now on the scale of the visual changes gradually.
pub fn soften_scale(v: &Visual, length: f32) -> Result<()> {
    soften_scale_with(v, length, false)
}

/// The same, `linear`: evenly (it only smooths the steps of the mouse while the icons follow it), else with the soft
/// stop of Windows (the wave of the magnification begins or ends).
pub fn soften_scale_with(v: &Visual, length: f32, linear: bool) -> Result<()> {
    let c = v.Compositor()?;
    let a = c.CreateVector3KeyFrameAnimation()?;
    a.SetTarget(h!("Scale"))?;
    let easing: CompositionEasingFunction = if linear {
        c.CreateLinearEasingFunction()?.cast()?
    } else {
        ease(&c)?
    };
    a.InsertExpressionKeyFrameWithEasingFunction(1.0, h!("this.FinalValue"), &easing)?;
    a.SetDuration(ms(length.max(1.0)))?;
    let all = c.CreateImplicitAnimationCollection()?;
    all.Insert(h!("Scale"), &a.cast::<ICompositionAnimationBase>()?)?;
    v.SetImplicitAnimations(&all)
}

/// From now on the place of the visual changes gradually (the icons making room for a dragged one), besides what else
/// already changes gradually.
pub fn soften_offset(v: &Visual, length: f32) -> Result<()> {
    let c = v.Compositor()?;
    let a = c.CreateVector3KeyFrameAnimation()?;
    a.SetTarget(h!("Offset"))?;
    a.InsertExpressionKeyFrameWithEasingFunction(1.0, h!("this.FinalValue"), &ease(&c)?)?;
    a.SetDuration(ms(length.max(1.0)))?;
    let all = match v.ImplicitAnimations() {
        Ok(all) => all,
        Err(_) => c.CreateImplicitAnimationCollection()?,
    };
    all.Insert(h!("Offset"), &a.cast::<ICompositionAnimationBase>()?)?;
    v.SetImplicitAnimations(&all)
}

/// Glides from `from` to `to` (pixels) with the curve of the window it is in (`in_out`: a soft start and stop, else
/// only a soft stop), so the content and the edges of a dock changing its length move together.
pub fn glide(v: &Visual, from: Vector2, to: Vector2, length: f32, in_out: bool) -> Result<()> {
    if length <= 0.0 {
        return Ok(());
    }
    let c = v.Compositor()?;
    let at = |p: Vector2| Vector3 {
        X: p.X,
        Y: p.Y,
        Z: 0.0,
    };
    // the cubic curves of the window (`move_step` of the dock)
    let (a, b) = if in_out {
        (Vector2 { X: 0.65, Y: 0.0 }, Vector2 { X: 0.35, Y: 1.0 })
    } else {
        (Vector2 { X: 0.33, Y: 1.0 }, Vector2 { X: 0.68, Y: 1.0 })
    };
    let curve = c.CreateCubicBezierEasingFunction(a, b)?;
    let slide = c.CreateVector3KeyFrameAnimation()?;
    slide.InsertKeyFrame(0.0, at(from))?;
    slide.InsertKeyFrameWithEasingFunction(1.0, at(to), &curve)?;
    slide.SetDuration(ms(length))?;
    v.StartAnimation(h!("Offset"), &slide)
}

/// Grows from small and transparent to its size, from its middle (a new icon of a dock, while the others make room).
pub fn grow_in(v: &Visual, length: f32) -> Result<()> {
    if length <= 0.0 {
        return Ok(());
    }
    let c = v.Compositor()?;
    let curve = c.CreateCubicBezierEasingFunction(
        Vector2 { X: 0.65, Y: 0.0 },
        Vector2 { X: 0.35, Y: 1.0 },
    )?;
    let fade = c.CreateScalarKeyFrameAnimation()?;
    fade.InsertKeyFrame(0.0, 0.0)?;
    fade.InsertKeyFrameWithEasingFunction(1.0, 1.0, &curve)?;
    fade.SetDuration(ms(length))?;
    let grow = c.CreateVector3KeyFrameAnimation()?;
    grow.InsertKeyFrame(
        0.0,
        Vector3 {
            X: 0.3,
            Y: 0.3,
            Z: 1.0,
        },
    )?;
    grow.InsertKeyFrameWithEasingFunction(
        1.0,
        Vector3 {
            X: 1.0,
            Y: 1.0,
            Z: 1.0,
        },
        &curve,
    )?;
    grow.SetDuration(ms(length))?;
    v.StartAnimation(h!("Opacity"), &fade)?;
    v.StartAnimation(h!("Scale"), &grow)
}

/// From now on the opacity of the visual changes gradually (the highlight under the mouse: WinUI 83 ms).
pub fn soften_opacity(v: &Visual, length: f32) -> Result<()> {
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    a.SetTarget(h!("Opacity"))?;
    a.InsertExpressionKeyFrameWithEasingFunction(1.0, h!("this.FinalValue"), &ease(&c)?)?;
    a.SetDuration(ms(length.max(1.0)))?;
    let all = c.CreateImplicitAnimationCollection()?;
    all.Insert(h!("Opacity"), &a.cast::<ICompositionAnimationBase>()?)?;
    v.SetImplicitAnimations(&all)
}

/// Calls for attention, again and again.
pub fn pulse(v: &Visual) -> Result<()> {
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, 0.45)?;
    a.InsertKeyFrame(0.5, 1.0)?;
    a.InsertKeyFrame(1.0, 0.45)?;
    a.SetDuration(ms(1800.0))?;
    a.SetIterationBehavior(windows::UI::Composition::AnimationIterationBehavior::Forever)?;
    v.StartAnimation(h!("Opacity"), &a)
}

/// The caret of a text field: on and off without any drawing.
pub fn blink(v: &Visual) -> Result<()> {
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    let step = c.CreateStepEasingFunction()?;
    a.InsertKeyFrame(0.0, 1.0)?;
    a.InsertKeyFrameWithEasingFunction(0.5, 0.0, &step)?;
    a.InsertKeyFrameWithEasingFunction(1.0, 1.0, &step)?;
    a.SetDuration(ms(1060.0))?;
    a.SetIterationBehavior(windows::UI::Composition::AnimationIterationBehavior::Forever)?;
    v.StartAnimation(h!("Opacity"), &a)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows checks the animations when they start.
    #[test]
    fn windows_takes_the_animations() {
        let ui = crate::Ui::new().unwrap();
        let v: Visual = ui
            .compositor()
            .CreateSpriteVisual()
            .unwrap()
            .cast()
            .unwrap();
        let at = Vector2 { X: 5.0, Y: 5.0 };
        soften_scale(&v, 100.0).unwrap();
        v.SetScale(Vector3 {
            X: 2.0,
            Y: 2.0,
            Z: 1.0,
        })
        .unwrap();
        come_in(&v, at, at, 190.0).unwrap();
        bounce(&v, at, 5.0, 1.2).unwrap();
        blink(&v).unwrap();
    }
}
