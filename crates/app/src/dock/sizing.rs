//! Edit mode of the dock (`DockWindow.Drag` of the original): the grip at the inner edge changes the size of the icons,
//! the grips at the two ends its width (the spacing of the apps, or free room after them), and the dock dragged by an
//! empty place goes to the edge of the monitor nearest to the mouse.

use super::Dock;
use crate::tray::cursor;
use ui::{Color, Painter, Rect};
use windows::Win32::Foundation::POINT;
use windows::core::Result;

/// What the mouse holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hold {
    /// The inner edge: the size of the icons.
    Size,
    /// An end: the width (true at the start).
    Width(bool),
    /// An empty place: the dock to another edge.
    Edge,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sizing {
    hold: Hold,
    /// Where it was pressed, pixels of the screen.
    from: POINT,
    /// The value at the press: the size of the icons, the spacing, or the length of the dock.
    base: f64,
    /// The gaps between the apps (the spacing is shared by them).
    gaps: f64,
    /// The length of the dock without free room, and the longest it can be (points).
    natural: f64,
    longest: f64,
}

/// The edge the inner grip is at: 0 bottom dock (its top), 1 left (its right), 2 right (its left), 3 top (its bottom).
fn inner(edge: i32, w: f32, h: f32, x: f32, y: f32) -> bool {
    match edge {
        1 => x > w - 6.0,
        2 => x < 6.0,
        3 => y > h - 6.0,
        _ => y < 6.0,
    }
}

/// The edge nearest to the point (the top only without the top bar), as `DockPosition`.
pub(crate) fn nearest_edge(monitor: (i32, i32, i32, i32), p: POINT, top_bar: bool) -> i32 {
    let (left, top, right, bottom) = monitor;
    let near = [
        (0, bottom - p.y),
        (1, p.x - left),
        (2, right - p.x),
        (3, p.y - top),
    ];
    near.into_iter()
        .filter(|(e, _)| *e != 3 || !top_bar)
        .min_by_key(|(_, at)| *at)
        .map_or(0, |(e, _)| e)
}

impl Dock {
    /// The window in points, along and across as drawn.
    fn window_points(&self) -> Option<(f32, f32)> {
        let l = self.layers()?;
        Some(l.places.size())
    }

    /// The grips shown in edit mode, in points of the window.
    pub(super) fn grips(&self) -> Vec<Rect> {
        let s = &self.look().settings;
        if !s.dock_edit_mode {
            return vec![];
        }
        let Some((w, h)) = self.window_points() else {
            return vec![];
        };
        let vertical = matches!(s.dock_position, 1 | 2);
        let mut out = vec![match s.dock_position {
            1 => Rect::new(w - 2.0, (h - 44.0) / 2.0, 2.0, 44.0),
            2 => Rect::new(0.0, (h - 44.0) / 2.0, 2.0, 44.0),
            3 => Rect::new((w - 44.0) / 2.0, h - 2.0, 44.0, 2.0),
            _ => Rect::new((w - 44.0) / 2.0, 0.0, 44.0, 2.0),
        }];
        // a full-width dock has the width of the screen
        if vertical || s.dock_full == 0 {
            if vertical {
                out.push(Rect::new((w - 24.0) / 2.0, 0.0, 24.0, 2.0));
                out.push(Rect::new((w - 24.0) / 2.0, h - 2.0, 24.0, 2.0));
            } else {
                out.push(Rect::new(0.0, (h - 24.0) / 2.0, 2.0, 24.0));
                out.push(Rect::new(w - 2.0, (h - 24.0) / 2.0, 2.0, 24.0));
            }
        }
        out
    }

    pub(super) fn paint_grips(&self, p: &Painter, accent: Color) {
        for g in self.grips() {
            p.fill(g, 1.0, accent);
        }
    }

    /// A left press in edit mode at a grip or an empty place starts sizing or moving the dock.
    pub(super) fn press_edit(&self, x: f32, y: f32) -> bool {
        let look = self.look();
        let s = &look.settings;
        if !s.dock_edit_mode {
            return false;
        }
        let (Some((w, h)), Some(l)) = (self.window_points(), self.layers()) else {
            return false;
        };
        let vertical = matches!(s.dock_position, 1 | 2);
        let along = if vertical { y } else { x };
        let length = if vertical { h } else { w };
        let hold = if inner(s.dock_position, w, h, x, y) {
            Hold::Size
        } else if (vertical || s.dock_full == 0) && along < 6.0 {
            Hold::Width(true)
        } else if (vertical || s.dock_full == 0) && along > length - 6.0 {
            Hold::Width(false)
        } else if self.under(x, y).is_none() && self.part_at(ui::Button::Left, x, y).is_none() {
            Hold::Edge
        } else {
            return false;
        };
        let (work, scale) = ui::monitor_work_area(self.monitor());
        let longest = if vertical {
            work.bottom - work.top
        } else {
            work.right - work.left
        } as f64
            / f64::from(scale);
        let base = match hold {
            Hold::Size => s.icon_size,
            Hold::Width(_) if s.widen_spreads_icons => s.icon_spacing,
            _ => f64::from(length),
        };
        self.sizing.set(Some(Sizing {
            hold,
            from: cursor(),
            base,
            gaps: (look.entries.len().max(2) - 1) as f64,
            natural: f64::from(l.places.width - l.places.fill),
            longest,
        }));
        self.tip.hide();
        self.preview.hide();
        self.window.capture();
        true
    }

    /// The mouse moves while a grip is held.
    pub(super) fn move_edit(&self) -> Result<bool> {
        let Some(z) = self.sizing.get() else {
            return Ok(false);
        };
        let s = self.look().settings.clone();
        let c = cursor();
        let scale = f64::from(self.window.scale());
        let vertical = matches!(s.dock_position, 1 | 2);
        match z.hold {
            Hold::Size => {
                // inwards makes it bigger
                let d = match s.dock_position {
                    1 => c.x - z.from.x,
                    2 => z.from.x - c.x,
                    3 => c.y - z.from.y,
                    _ => z.from.y - c.y,
                } as f64
                    / scale;
                let now = (z.base + d).clamp(24.0, 96.0).round();
                if now != s.icon_size {
                    self.change_settings(|s| s.icon_size = now)?;
                }
            }
            Hold::Width(start) => {
                // outwards, in points; the dock stays in the middle, so both ends move
                let moved = if vertical {
                    c.y - z.from.y
                } else {
                    c.x - z.from.x
                };
                let d = f64::from(moved) * if start { -1.0 } else { 1.0 } / scale;
                if s.widen_spreads_icons {
                    let now = (z.base + 2.0 * d / z.gaps).clamp(0.0, 40.0).round();
                    if now != s.icon_spacing {
                        self.change_settings(|s| s.icon_spacing = now)?;
                    }
                } else {
                    // narrower than the apps need: back to automatic
                    let mut now = (z.base + 2.0 * d).min(z.longest).round();
                    if now <= z.natural - 1.0 {
                        now = 0.0;
                    }
                    if now != s.dock_min_length {
                        self.change_settings(|s| s.dock_min_length = now)?;
                    }
                }
            }
            Hold::Edge => {}
        }
        Ok(true)
    }

    /// Let go: the sizing ends; the dock dragged far enough goes to the nearest edge.
    pub(super) fn release_edit(&self) -> Result<bool> {
        let Some(z) = self.sizing.take() else {
            return Ok(false);
        };
        self.window.release_capture();
        self.pressed.set(None);
        if z.hold == Hold::Edge {
            let c = cursor();
            let scale = f64::from(self.window.scale());
            let far = f64::from((c.x - z.from.x).abs() + (c.y - z.from.y).abs()) / scale >= 40.0;
            if far {
                let (m, _) = ui::monitor_bounds(self.monitor());
                let s = &self.look().settings;
                let edge = nearest_edge((m.left, m.top, m.right, m.bottom), c, s.top_bar);
                if edge != s.dock_position {
                    self.change_settings(|s| s.dock_position = edge)?;
                }
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges() {
        let m = (0, 0, 1000, 800);
        let at = |x, y| POINT { x, y };
        assert_eq!(nearest_edge(m, at(500, 790), false), 0);
        assert_eq!(nearest_edge(m, at(5, 400), false), 1);
        assert_eq!(nearest_edge(m, at(995, 400), false), 2);
        assert_eq!(nearest_edge(m, at(500, 5), false), 3);
        // the top bar is there: not the top
        assert_ne!(nearest_edge(m, at(500, 5), true), 3);
        assert!(inner(0, 100.0, 40.0, 50.0, 3.0));
        assert!(inner(3, 100.0, 40.0, 50.0, 37.0));
        assert!(!inner(0, 100.0, 40.0, 50.0, 20.0));
    }
}
