//! Edit mode of the calendar (`CalendarWindow` of the original): a grip in the corner away from the dock sets its width
//! and the height of the notifications with the mouse.

use super::Calendar;
use crate::tray::cursor;
use ui::anchor::Side;
use ui::{Color, Cursor, Painter, Rect};
use windows::Win32::Foundation::POINT;
use windows::core::Result;

/// A press on the grip: where, the width and the height of the notifications then, and how much the width follows the
/// mouse (2 in the middle of its button, where both sides move; 1 kept at the edge of the monitor).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sizing {
    from: POINT,
    width: f64,
    height: f64,
    factor: f64,
}

impl Calendar {
    /// The grip opens downwards when the dock is at the top.
    fn grip_down(&self) -> bool {
        self.side.get() == Side::Below
    }

    /// Where the grip is, none outside edit mode.
    pub(super) fn grip(&self, height: f32) -> Option<Rect> {
        if !self.settings.borrow().dock_edit_mode {
            return None;
        }
        let y = if self.grip_down() { height - 25.0 } else { 3.0 };
        Some(Rect::new(3.0, y, 22.0, 22.0))
    }

    /// Two short slanted lines, as the original draws them.
    pub(super) fn paint_grip(&self, p: &Painter, height: f32, c: Color) {
        let Some(g) = self.grip(height) else {
            return;
        };
        // the 17 × 17 picture in the middle of the 22 × 22 grip, turned upside down for a grip at the bottom
        let (ox, oy) = (g.x + 2.5, g.y + 2.5);
        let flip = self.grip_down();
        let at = |x: f32, y: f32| (ox + x, if flip { oy + 17.0 - y } else { oy + y });
        p.line(at(2.0, 9.0), at(9.0, 2.0), 1.4, c);
        p.line(at(2.0, 15.0), at(15.0, 2.0), 1.4, c);
    }

    /// Over the grip: the cursor of sizing.
    pub(super) fn grip_cursor(&self, x: f32, y: f32, height: f32) {
        let over = self.grip(height).is_some_and(|g| g.contains(x, y));
        let cursor = match (over || self.sizing.get().is_some(), self.grip_down()) {
            (false, _) => Cursor::Arrow,
            (true, false) => Cursor::SizeNwse,
            (true, true) => Cursor::SizeNesw,
        };
        self.window.set_cursor(cursor);
    }

    /// A left press on the grip starts sizing.
    pub(super) fn press_grip(&self, x: f32, y: f32) -> bool {
        let f = self.frame();
        if !self.grip(f.height).is_some_and(|g| g.contains(x, y)) {
            return false;
        }
        let (work, scale) = ui::monitor_work_area(Some(self.at.get()));
        let r = self.window.bounds();
        let factor = if r.right >= work.right - (12.0 * scale).round() as i32 {
            1.0
        } else {
            2.0
        };
        self.sizing.set(Some(Sizing {
            from: cursor(),
            width: f64::from(f.width),
            height: f64::from(f.notes.card.h),
            factor,
        }));
        self.window.capture();
        true
    }

    /// The size follows the mouse: the width from the grip's side, the notifications away from the dock.
    pub(super) fn move_grip(&self) -> Result<bool> {
        let Some(z) = self.sizing.get() else {
            return Ok(false);
        };
        let c = cursor();
        let s = f64::from(self.window.scale());
        let (dx, dy) = (f64::from(c.x - z.from.x) / s, f64::from(c.y - z.from.y) / s);
        let w = (z.width - dx * z.factor).clamp(340.0, 760.0).round();
        let dy = if self.grip_down() { dy } else { -dy };
        let h = (z.height + dy)
            .clamp(config::CALENDAR_NOTES_LEAST, 700.0)
            .round();
        {
            let mut set = self.settings.borrow_mut();
            if set.calendar_width == w && set.calendar_notif_height == h {
                return Ok(true);
            }
            set.calendar_width = w;
            set.calendar_notif_height = h;
        }
        // the height kept for the card would hold it up
        self.keep.set(0.0);
        self.place()?;
        Ok(true)
    }

    /// Let go: the size is kept in the settings of the dock.
    pub(super) fn release_grip(&self) -> bool {
        if self.sizing.take().is_none() {
            return false;
        }
        self.window.release_capture();
        let (w, h) = {
            let s = self.settings.borrow();
            (s.calendar_width, s.calendar_notif_height)
        };
        if let Some(change) = &*self.on_change.borrow() {
            change(&|s: &mut config::Settings| {
                s.calendar_width = w;
                s.calendar_notif_height = h;
            });
        }
        true
    }
}
