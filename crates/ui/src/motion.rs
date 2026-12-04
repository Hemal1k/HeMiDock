//! Animations run by the compositor of Windows, so they stay smooth while the app works.

use windows::Foundation::TimeSpan;
use windows::UI::Composition::{CompositionEasingFunction, Compositor, Visual};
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

/// Comes in: moved by `from` (pixels) and transparent at first, to its place `to`.
pub fn come_in(v: &Visual, from: Vector2, to: Vector2, length: f32) -> Result<()> {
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

/// Two hops away from the edge of the screen (an app starts): `height` in pixels, at its place `at`.
pub fn bounce(v: &Visual, at: Vector2, height: f32) -> Result<()> {
    let c = v.Compositor()?;
    let a = c.CreateVector3KeyFrameAnimation()?;
    let linear = c.CreateLinearEasingFunction()?;
    // parabolas in small steps
    const STEPS: u32 = 16;
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let hop = if t < 0.5 { t * 2.0 } else { t * 2.0 - 1.0 };
        let top = if t < 0.5 { 1.0 } else { 0.45 };
        let y = at.Y - height * top * 4.0 * hop * (1.0 - hop);
        let p = Vector3 {
            X: at.X,
            Y: y,
            Z: 0.0,
        };
        a.InsertKeyFrameWithEasingFunction(t, p, &linear)?;
    }
    a.SetDuration(ms(560.0))?;
    v.StartAnimation(h!("Offset"), &a)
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
