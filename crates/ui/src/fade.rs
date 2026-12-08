//! The highlight under the mouse comes and goes gradually, as the controls of WinUI do (`BackgroundTransition` of
//! 83 ms): the part the mouse left fades out while the one it came to fades in.

use crate::{Color, Painter, Rect};
use std::cell::{Cell, RefCell};
use std::time::Instant;

/// The length of the change at the normal speed of the animations (WinUI: 83 ms).
pub const LENGTH: f32 = 83.0;
/// How often a window draws again while a highlight changes.
pub const FRAME_MS: u32 = crate::window::FRAME_MS;

/// The knob of a switch slides to its new side (WinUI `ToggleSwitch`: about 170 ms).
pub const KNOB: f32 = 170.0;

thread_local! {
    /// The factor of the animation speed of the settings (0 = no animations), for what has no window at hand.
    static SPEED: Cell<f32> = const { Cell::new(1.0) };
    /// The switches drawn: where (rounded), their state and where their knob started to slide from.
    static KNOBS: RefCell<Vec<Knob>> = const { RefCell::new(Vec::new()) };
    /// The layer drawn now: switches of two windows at the same place are not one switch.
    static LAYER: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn set_layer(layer: usize) {
    LAYER.with(|l| l.set(layer));
}

pub(crate) fn set_speed(speed: f32) {
    SPEED.with(|s| s.set(speed));
}

fn speed() -> f32 {
    SPEED.with(Cell::get)
}

struct Knob {
    at: (usize, i32, i32),
    on: bool,
    /// The place of the knob when it began to slide (0 = off, 1 = on).
    from: f32,
    since: Instant,
}

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

impl Knob {
    fn place(&self) -> f32 {
        let length = KNOB * speed();
        let t = if length <= 0.0 {
            1.0
        } else {
            (self.since.elapsed().as_secs_f32() * 1000.0 / length).clamp(0.0, 1.0)
        };
        let to = if self.on { 1.0 } else { 0.0 };
        self.from + (to - self.from) * ease(t)
    }
}

/// Where the knob of the switch drawn in `r` is: 0 = off, 1 = on; it slides when the state changed since the last
/// frame. A switch is known by its place, so one that moved (scrolled) simply shows its state.
pub fn knob(r: Rect, on: bool) -> f32 {
    let at = (
        LAYER.with(Cell::get),
        r.x.round() as i32,
        r.y.round() as i32,
    );
    KNOBS.with(|all| {
        let mut all = all.borrow_mut();
        match all.iter_mut().find(|k| k.at == at) {
            Some(k) if k.on != on => {
                k.from = k.place();
                k.on = on;
                k.since = Instant::now();
                k.place()
            }
            Some(k) => k.place(),
            None => {
                // a long list (the settings) keeps only the switches of the last pages
                if all.len() > 256 {
                    all.remove(0);
                }
                all.push(Knob {
                    at,
                    on,
                    from: if on { 1.0 } else { 0.0 },
                    since: Instant::now() - std::time::Duration::from_secs(1),
                });
                if on { 1.0 } else { 0.0 }
            }
        }
    })
}

/// A knob still slides: the window draws again after `FRAME_MS`.
pub fn knobs_running() -> bool {
    KNOBS.with(|all| {
        all.borrow().iter().any(|k| {
            let p = k.place();
            p > 0.0 && p < 1.0
        })
    })
}

/// Kept by a window: which part is under the mouse, which one was before and since when.
pub struct Fade<T> {
    now: Cell<Option<T>>,
    before: Cell<Option<T>>,
    since: Cell<Instant>,
    /// Milliseconds of a change (0 = at once: animations off).
    length: Cell<f32>,
}

impl<T: Copy + PartialEq> Default for Fade<T> {
    fn default() -> Self {
        Fade {
            now: Cell::new(None),
            before: Cell::new(None),
            since: Cell::new(Instant::now()),
            length: Cell::new(LENGTH * speed()),
        }
    }
}

impl<T: Copy + PartialEq> Fade<T> {
    /// `speed`: the factor of the animation speed of the settings (0 = no animations).
    pub fn set_speed(&self, speed: f32) {
        self.length.set(LENGTH * speed);
    }

    /// Follows the part under the mouse; called before drawing. True when it changed.
    pub fn follow(&self, hot: Option<T>) -> bool {
        if self.now.get() == hot {
            return false;
        }
        // a quick move back: the part still fading out comes back from where it is (no jump)
        self.before.set(self.now.get());
        self.now.set(hot);
        self.since.set(Instant::now());
        true
    }

    /// Shown at once (a window opened again: nothing fades from its last opening).
    pub fn reset(&self, hot: Option<T>) {
        self.now.set(hot);
        self.before.set(None);
        self.since
            .set(Instant::now() - std::time::Duration::from_secs(1));
    }

    fn progress(&self) -> f32 {
        let length = self.length.get();
        if length <= 0.0 {
            return 1.0;
        }
        let t = (self.since.get().elapsed().as_secs_f32() * 1000.0 / length).clamp(0.0, 1.0);
        // a soft stop, as Windows 11
        1.0 - (1.0 - t).powi(3)
    }

    /// Still changing: the window draws again after `FRAME_MS`.
    pub fn running(&self) -> bool {
        self.progress() < 1.0
    }

    /// The highlight now, for drawing.
    pub fn hover(&self) -> Hover<T> {
        Hover {
            now: self.now.get(),
            before: self.before.get(),
            k: self.progress(),
        }
    }
}

/// The highlight of one frame: the part under the mouse and the one fading out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hover<T> {
    now: Option<T>,
    before: Option<T>,
    k: f32,
}

impl<T> Default for Hover<T> {
    fn default() -> Self {
        Hover {
            now: None,
            before: None,
            k: 1.0,
        }
    }
}

impl<T: Copy + PartialEq> Hover<T> {
    /// At once, without fading (pictures, tests).
    pub fn at(hot: Option<T>) -> Hover<T> {
        Hover {
            now: hot,
            before: None,
            k: 1.0,
        }
    }

    /// The part is under the mouse (for what changes at once: the colour of a text, a cursor).
    pub fn is(&self, spot: T) -> bool {
        self.now == Some(spot)
    }

    /// The part under the mouse.
    pub fn get(&self) -> Option<T> {
        self.now
    }

    /// How much of the highlight the part has now (0 – 1).
    pub fn level(&self, spot: T) -> f32 {
        if self.now == Some(spot) {
            self.k
        } else if self.before == Some(spot) {
            1.0 - self.k
        } else {
            0.0
        }
    }

    /// The colour of the highlight of the part now (its alpha by the level), none when it has none.
    pub fn tint(&self, spot: T, c: Color) -> Option<Color> {
        let level = self.level(spot);
        (level > 0.0).then(|| {
            let a = c.argb()[0] as f32 * level;
            c.with_alpha(a.round() as u8)
        })
    }

    /// Fills the highlight of the part, faded in or out.
    pub fn fill(&self, p: &Painter, spot: T, r: Rect, radius: f32, c: Color) {
        if let Some(c) = self.tint(spot, c) {
            p.fill(r, radius, c);
        }
    }

    /// The parts lit now with their level: the one under the mouse and the one fading out.
    pub fn parts(&self) -> impl Iterator<Item = (T, f32)> {
        [(self.now, self.k), (self.before, 1.0 - self.k)]
            .into_iter()
            .filter_map(|(spot, k)| spot.filter(|_| k > 0.0).map(|s| (s, k)))
    }

    /// The same for a part of another kind inside this one (a page with its own parts).
    pub fn map<U: Copy + PartialEq>(&self, f: impl Fn(T) -> Option<U>) -> Hover<U> {
        Hover {
            now: self.now.and_then(&f),
            before: self.before.and_then(&f),
            k: self.k,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fades_in_and_out() {
        let f: Fade<u8> = Fade::default();
        f.reset(Some(1));
        assert_eq!(f.hover().level(1), 1.0);
        assert!(f.follow(Some(2)));
        let h = f.hover();
        assert!(h.level(2) < 0.5 && h.level(1) > 0.5 && h.is(2));
        std::thread::sleep(std::time::Duration::from_millis(100));
        let h = f.hover();
        assert_eq!((h.level(2), h.level(1)), (1.0, 0.0));
        assert!(!f.running());
        let inner = Hover::at(Some(7u8)).map(|s| (s == 7).then_some("seven"));
        assert!(inner.is("seven"));
        let off: Fade<u8> = Fade::default();
        off.set_speed(0.0);
        off.follow(Some(3));
        assert_eq!(off.hover().level(3), 1.0);
    }
}
