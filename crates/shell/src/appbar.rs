//! Reserves a strip along an edge of a monitor like the taskbar, so maximized windows stay out of it.

use std::cell::Cell;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Bottom,
    Left,
    Right,
    Top,
}

impl Edge {
    /// As in the settings.
    pub fn from_setting(n: i32) -> Edge {
        match n {
            1 => Edge::Left,
            2 => Edge::Right,
            3 => Edge::Top,
            _ => Edge::Bottom,
        }
    }

    /// The part of `r` at this edge, `size` pixels thick.
    fn strip(self, mut r: RECT, size: i32) -> RECT {
        match self {
            Edge::Left => r.right = r.left + size,
            Edge::Right => r.left = r.right - size,
            Edge::Top => r.bottom = r.top + size,
            Edge::Bottom => r.top = r.bottom - size,
        }
        r
    }
}

/// Where the dock is, for the apps that ask where the taskbar is (`ABM_GETTASKBARPOS`).
static SHOWN: std::sync::Mutex<Option<(Edge, RECT)>> = std::sync::Mutex::new(None);

/// The dock tells where it is: the strip along `edge` of the monitor, `size` pixels thick.
pub fn tell_apps(edge: Edge, screen: RECT, size: i32) {
    *SHOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some((edge, edge.strip(screen, size)));
}

/// What the dock told: its edge (`ABE_*`) and strip.
pub(crate) fn shown() -> Option<(u32, RECT)> {
    let shown = *SHOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    shown.map(|(edge, r)| (abe(edge), r))
}

fn abe(edge: Edge) -> u32 {
    match edge {
        Edge::Left => ABE_LEFT,
        Edge::Right => ABE_RIGHT,
        Edge::Top => ABE_TOP,
        Edge::Bottom => ABE_BOTTOM,
    }
}

pub struct AppBar {
    window: HWND,
    on: Cell<bool>,
    /// What was asked for last and what Windows gave. The same again sends nothing: each change makes Windows tell every
    /// window about it, which slowed the whole PC down.
    last: Cell<Option<(i32, Edge, RECT, RECT)>>,
}

impl AppBar {
    pub fn new(window: HWND) -> AppBar {
        AppBar {
            window,
            on: Cell::default(),
            last: Cell::default(),
        }
    }

    fn send(&self, message: u32, edge: Edge, rc: RECT) -> RECT {
        let mut data = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: self.window,
            uEdge: abe(edge),
            rc,
            ..Default::default()
        };
        // SAFETY: a local struct with its size.
        unsafe { SHAppBarMessage(message, &mut data) };
        data.rc
    }

    /// Reserves `size` pixels along the edge of the monitor; returns the strip Windows gave.
    pub fn reserve(&self, size: i32, edge: Edge, screen: RECT) -> RECT {
        if let Some((s, e, r, given)) = self.last.get()
            && (s, e, r) == (size, edge, screen)
        {
            return given;
        }
        // set before Windows answers: it tells this window about the change too, and the window asks again
        if !self.on.replace(true) {
            self.send(ABM_NEW, edge, RECT::default());
        }
        let free = self.send(ABM_QUERYPOS, edge, edge.strip(screen, size));
        // Windows may move the strip inwards (another bar): the size stays
        let wanted = edge.strip(free, size);
        self.last.set(Some((size, edge, screen, wanted)));
        let given = self.send(ABM_SETPOS, edge, wanted);
        self.last.set(Some((size, edge, screen, given)));
        given
    }

    /// The strip is given back (auto-hide).
    pub fn release(&self) {
        if self.on.replace(false) {
            self.send(ABM_REMOVE, Edge::Bottom, RECT::default());
        }
        self.last.set(None);
    }

    /// The monitors changed: Windows may have moved the strips (also of the taskbar), so the next `reserve` asks again
    /// (the user, 2026-12-10: after a change of the monitor the dock stood off the edge until it was started again).
    pub fn ask_again(&self) {
        self.last.set(None);
    }

    /// Explorer started again: it knows nothing about the strip.
    pub fn forget(&self) {
        self.on.set(false);
        self.last.set(None);
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        if self.on.get() {
            self.send(ABM_REMOVE, Edge::Bottom, RECT::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        // a monitor left of the main one
        let screen = rect(-1920, 0, 0, 1080);
        let strip = |n| Edge::from_setting(n).strip(screen, 50);
        assert_eq!(strip(0), rect(-1920, 1030, 0, 1080));
        assert_eq!(strip(1), rect(-1920, 0, -1870, 1080));
        assert_eq!(strip(2), rect(-50, 0, 0, 1080));
        assert_eq!(strip(3), rect(-1920, 0, 0, 50));
    }
}
