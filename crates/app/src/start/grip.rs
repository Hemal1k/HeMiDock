//! Edit mode of Start (`StartWindow` of the original): a grip in the upper right corner sets the height (and the width
//! in the look Modern), a line at the inner edge of the side column its width (Two columns).

use super::{Look, Start};
use crate::tray::cursor;
use config::Settings;
use ui::{Color, Cursor, Painter, Rect};
use windows::Win32::Foundation::POINT;
use windows::core::Result;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hold {
    /// The corner: the height, and the width when true.
    Corner(bool),
    /// The line of the side column.
    Side,
}

/// A press on a grip: what, where (pixels of the screen) and the size then (points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sizing {
    hold: Hold,
    from: POINT,
    width: f32,
    height: f32,
    side: f32,
}

impl Start {
    /// The corner grip and the line of the side column, none outside edit mode or full screen.
    fn grips(&self) -> (Option<Rect>, Option<Rect>) {
        let s = self.settings.borrow();
        let look = Look::of(s.start_layout);
        if !s.dock_edit_mode || look == Look::FullScreen {
            return (None, None);
        }
        let corner = Rect::new(self.width.get() - 18.0, 0.0, 18.0, 18.0);
        let line = match (look, self.frame().side) {
            (Look::TwoColumns, Some(side)) => {
                let x = if s.classic_side_left {
                    side.x + side.w - 6.0
                } else {
                    side.x
                };
                Some(Rect::new(x, 0.0, 6.0, side.h))
            }
            _ => None,
        };
        (Some(corner), line)
    }

    pub(super) fn paint_grips(&self, p: &Painter, accent: Color) {
        let (corner, line) = self.grips();
        if let Some(r) = line {
            p.fill(r, 0.0, accent.with_alpha(179));
        }
        if let Some(r) = corner {
            p.fill(r, 2.0, accent.with_alpha(204));
        }
    }

    fn hold_at(&self, x: f32, y: f32) -> Option<Hold> {
        let (corner, line) = self.grips();
        if corner.is_some_and(|r| r.contains(x, y)) {
            let modern = Look::of(self.settings.borrow().start_layout) == Look::Modern;
            return Some(Hold::Corner(modern));
        }
        line.is_some_and(|r| r.contains(x, y)).then_some(Hold::Side)
    }

    /// The cursor of sizing over a grip; true when it is over one.
    pub(super) fn grip_cursor(&self, x: f32, y: f32) -> bool {
        let hold = self.sizing.get().map(|z| z.hold).or(self.hold_at(x, y));
        self.window.set_cursor(match hold {
            Some(Hold::Corner(_)) => Cursor::SizeNesw,
            Some(Hold::Side) => Cursor::SizeWestEast,
            None => Cursor::Arrow,
        });
        hold.is_some()
    }

    pub(super) fn press_grip(&self, x: f32, y: f32) -> bool {
        let Some(hold) = self.hold_at(x, y) else {
            return false;
        };
        let side = self.settings.borrow().classic_side_width.clamp(160, 320) as f32;
        self.sizing.set(Some(Sizing {
            hold,
            from: cursor(),
            width: self.width.get(),
            height: self.height.get(),
            side,
        }));
        self.window.capture();
        true
    }

    /// Up makes it higher (the bottom stays at the dock), right wider; the line follows the mouse.
    pub(super) fn move_grip(&self) -> Result<bool> {
        let Some(z) = self.sizing.get() else {
            return Ok(false);
        };
        let c = cursor();
        let s = self.window.scale();
        let (dx, dy) = ((c.x - z.from.x) as f32 / s, (c.y - z.from.y) as f32 / s);
        match z.hold {
            Hold::Corner(width) => {
                let h = (z.height - dy).clamp(440.0, 960.0).round();
                let w = (z.width + dx).clamp(460.0, 960.0).round();
                {
                    let mut set = self.settings.borrow_mut();
                    set.start_height = f64::from(h);
                    if width {
                        set.start_width = f64::from(w);
                    }
                }
                if h != self.height.get() || (width && w != self.width.get()) {
                    self.place(self.at.get())?;
                }
            }
            Hold::Side => {
                let left = self.settings.borrow().classic_side_left;
                let w = (z.side + if left { dx } else { -dx })
                    .clamp(160.0, 320.0)
                    .round() as i32;
                if w != self.settings.borrow().classic_side_width {
                    self.settings.borrow_mut().classic_side_width = w;
                    self.apply_look();
                    self.redraw()?;
                }
            }
        }
        Ok(true)
    }

    /// Let go: the size is kept in the settings of the dock.
    pub(super) fn release_grip(&self) -> bool {
        if self.sizing.take().is_none() {
            return false;
        }
        self.window.release_capture();
        let (w, h, side) = {
            let s = self.settings.borrow();
            (s.start_width, s.start_height, s.classic_side_width)
        };
        if let Some(change) = &*self.on_change.borrow() {
            change(&|s: &mut Settings| {
                s.start_width = w;
                s.start_height = h;
                s.classic_side_width = side;
            });
        }
        true
    }
}
