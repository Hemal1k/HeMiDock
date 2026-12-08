//! A short text in a small window in the middle above the dock for a moment, without taking the keyboard (the zone layout
//! switched by its shortcut). One window, shown again for every text.

use crate::*;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::core::Result;

const TEXT: Style = Style::new(Font::Semibold, 15.0, Align::Middle);
const PAD: (f32, f32) = (22.0, 12.0);
const LINE: f32 = 20.0;
const HIDE: usize = 1;
const SHOWN_MS: u32 = 1500;

pub struct Info {
    window: Rc<Window>,
    layer: RefCell<Option<Layer>>,
}

/// The size in points.
fn size(gfx: &Gfx, text: &str) -> (f32, f32) {
    (
        gfx.measure(text, TEXT).ceil() + 2.0 * PAD.0,
        LINE + 2.0 * PAD.1,
    )
}

fn paint(p: &Painter, text: &str, (w, h): (f32, f32), c: &Palette) {
    p.text(text, Rect::new(0.0, 0.0, w, h), TEXT, c.text);
}

impl Info {
    pub fn new(ui: &Rc<Ui>) -> Result<Rc<Info>> {
        let info = Rc::new(Info {
            window: Window::new(ui, "Info", WindowKind::Tip)?,
            layer: RefCell::default(),
        });
        let weak: Weak<Info> = Rc::downgrade(&info);
        info.window.set_handler(weak);
        Ok(info)
    }

    /// In the middle of the monitor of the mouse, 24 points above the bottom of its work area.
    pub fn show(&self, text: &str) -> Result<()> {
        let mut at = POINT::default();
        // SAFETY: a local struct.
        let mouse = unsafe { GetCursorPos(&mut at) }.ok().map(|_| at);
        let (work, scale) = monitor_work_area(mouse);
        let ui = self.window.ui();
        let (w, h) = size(ui.gfx(), text);
        let (pw, ph) = ((w * scale).ceil() as i32, (h * scale).ceil() as i32);
        let left = (work.left + work.right - pw) / 2;
        let bottom = work.bottom - (24.0 * scale) as i32;
        self.window.place(RECT {
            left,
            top: bottom - ph,
            right: left + pw,
            bottom,
        });
        let layer = Layer::new(ui, w, h, scale)?;
        layer.draw(ui, |p| paint(p, text, (w, h), &ui.palette()))?;
        self.window.clear()?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        self.window.show();
        self.window.stop_timer(HIDE);
        self.window.timer(HIDE, SHOWN_MS);
        Ok(())
    }

    /// For pictures to compare.
    pub fn picture(gfx: &Gfx, text: &str, c: &Palette, back: Color) -> Result<Pixels> {
        let (w, h) = size(gfx, text);
        gfx.off_screen(w, h, 1.5, back, |p| paint(p, text, (w, h), c))
    }
}

impl Handler for Info {
    fn event(&self, e: Event) {
        if let Event::Timer(HIDE) = e {
            self.window.stop_timer(HIDE);
            self.window.hide();
        }
    }
}
