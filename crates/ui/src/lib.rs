//! The interface of the dock: windows without a frame on the compositor of Windows, drawn with Direct2D and DirectWrite.

mod acrylic;
pub mod anchor;
/// The corners of the whole app, after the window of the calendar (the user, 2026-12-17: the same everywhere): a
/// card (a group on a flyout, a tile of the control center, a card of the settings), an item in one or a window of its
/// own (a notification, a day, a flyout), and a control (a button, a field, a list to choose from, a highlight under the
/// mouse; the user, 2026-12-17: as round as the rest, not the 4 of Windows).
pub const CARD_RADIUS: f32 = 10.0;
pub const ITEM_RADIUS: f32 = 8.0;
pub const CONTROL_RADIUS: f32 = 8.0;

/// The fill of a card (CardBackgroundFillColorDefault), the same on every part of the app.
pub fn card_fill(c: &Palette) -> Color {
    if c.light {
        Color(0xB3FF_FFFF)
    } else {
        Color(0x0DFF_FFFF)
    }
}

/// The line around a card (CardStrokeColorDefault).
pub fn card_stroke(c: &Palette) -> Color {
    if c.light {
        Color(0x0F00_0000)
    } else {
        Color(0x1900_0000)
    }
}

/// The line of the accent along the bottom of a text field (the user, 2026-12-17: back, in the color of the theme and
/// part of the field): the bottom two points of the field's own round shape, as in Windows, so it runs nearly the whole
/// width and thins out along the round corners.
pub fn field_line(p: &Painter, r: Rect, c: &Palette) {
    p.clip(Rect::new(r.x, r.y + r.h - 2.0, r.w, 2.0), |p| {
        p.fill(r, CONTROL_RADIUS, c.accent);
    });
}
mod drop;
pub mod fade;
mod gfx;
mod icons;
mod info;
mod layer;
mod menu;
pub mod motion;
mod parts;
mod text_field;
pub mod theme;
mod thumbnail;
mod tooltip;
mod window;

pub use drop::{DropEffect, DropHandler, Dropped, web_address};
pub use fade::{Fade, Hover};
pub use gfx::{Align, Font, Gfx, Painter, Pixels, Style};
pub use icons::{icon_pixels, own_icon, shell_icon, shell_photo};
pub use info::Info;
pub use layer::Layer;
pub use menu::{Menu, MenuItem};
pub use parts::{Group, Plate};
pub use text_field::{TextField, clipboard_number, clipboard_text, copy as copy_text};
pub use theme::{Color, Palette};
pub use thumbnail::Thumbnail;
pub use tooltip::Tooltip;
pub use window::{
    Button, Cursor, Event, Handler, Mods, Ui, Waker, Window, WindowKind, ask_window, close_window,
    key_name, monitor_bounds, monitor_points, monitor_sizes, monitor_work_area, on_slow_message,
    panel_room, quit, quit_after, run,
};

/// A place or a size in points (1/96 inch).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// Smaller by `d` on every side.
    pub fn inset(&self, d: f32) -> Self {
        Rect::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
}
