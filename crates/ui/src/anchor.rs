//! Where a popup of the dock opens: on the inner side of the dock, from a point at its edge, inside the work area.

use windows::Win32::Foundation::{POINT, RECT};
use windows_numerics::Vector2;

/// The side of its point a popup goes to: above a dock at the bottom, below one at the top, right of one at the
/// left edge, left of one at the right edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Above,
    Below,
    Right,
    Left,
}

impl Side {
    /// The side for a dock at an edge (`DockPosition`: 0 bottom, 1 left, 2 right, 3 top).
    pub fn of_edge(edge: i32) -> Side {
        match edge {
            1 => Side::Right,
            2 => Side::Left,
            3 => Side::Below,
            _ => Side::Above,
        }
    }

    /// A popup of `w` × `h` pixels at `at`, `gap` pixels from the sides of `work`.
    pub fn rect(self, at: POINT, w: i32, h: i32, work: RECT, gap: i32) -> RECT {
        let across = |from: i32, low: i32, high: i32, size: i32| {
            (from - size / 2).clamp(low + gap, (high - size - gap).max(low))
        };
        let (left, top) = match self {
            Side::Above => {
                let bottom = at.y.min(work.bottom - gap);
                (
                    across(at.x, work.left, work.right, w),
                    (bottom - h).max(work.top),
                )
            }
            Side::Below => (
                across(at.x, work.left, work.right, w),
                at.y.max(work.top + gap),
            ),
            Side::Right => (
                at.x.max(work.left + gap),
                across(at.y, work.top, work.bottom, h),
            ),
            Side::Left => (
                at.x.min(work.right - gap) - w,
                across(at.y, work.top, work.bottom, h),
            ),
        };
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    /// The most height a popup at `at` has, in pixels.
    pub fn room(self, at: POINT, work: RECT, gap: i32) -> i32 {
        match self {
            Side::Above => at.y.min(work.bottom - gap) - work.top - gap,
            Side::Below => work.bottom - gap - at.y.max(work.top + gap),
            Side::Right | Side::Left => work.bottom - work.top - 2 * gap,
        }
    }

    /// Where a popup comes in from, `d` pixels away: out of the dock.
    pub fn come_from(self, d: f32) -> Vector2 {
        match self {
            Side::Above => Vector2 { X: 0.0, Y: d },
            Side::Below => Vector2 { X: 0.0, Y: -d },
            Side::Right => Vector2 { X: -d, Y: 0.0 },
            Side::Left => Vector2 { X: d, Y: 0.0 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popups_on_the_inner_side() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 800,
        };
        let at = POINT { x: 500, y: 700 };
        let r = Side::Above.rect(at, 200, 100, work, 10);
        assert_eq!((r.left, r.top, r.bottom), (400, 600, 700));
        let r = Side::Below.rect(POINT { x: 990, y: 60 }, 200, 100, work, 10);
        assert_eq!((r.left, r.top, r.right), (790, 60, 990));
        let r = Side::Right.rect(POINT { x: 60, y: 400 }, 200, 100, work, 10);
        assert_eq!((r.left, r.top), (60, 350));
        let r = Side::Left.rect(POINT { x: 940, y: 5 }, 200, 100, work, 10);
        assert_eq!((r.right, r.top), (940, 10));
        assert_eq!(Side::Above.room(at, work, 10), 690);
        assert_eq!(Side::Below.room(POINT { x: 0, y: 60 }, work, 10), 730);
        assert_eq!(Side::of_edge(3), Side::Below);
    }
}
