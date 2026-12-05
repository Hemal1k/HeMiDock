//! A short text over what the mouse points at.

use crate::*;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;
use windows::Win32::Foundation::POINT;
use windows::core::Result;

const TEXT: Style = Style::new(Font::Text, 12.0, Align::Start);
const PAD: (f32, f32) = (9.0, 6.0);
const LINE: f32 = 16.0;
const SHOW: usize = 1;
const DELAY: Duration = Duration::from_millis(500);

/// One is enough for a window.
pub struct Tooltip {
    window: Rc<Window>,
    /// The side of its point it opens to (the side of the dock).
    side: std::cell::Cell<crate::anchor::Side>,
    next: RefCell<Option<(String, POINT)>>,
    layer: RefCell<Option<Layer>>,
}

/// The size in points.
fn size(gfx: &Gfx, text: &str) -> (f32, f32) {
    let widest = text
        .lines()
        .map(|l| gfx.measure(l, TEXT))
        .fold(0.0, f32::max);
    let lines = text.lines().count() as f32;
    (widest.min(400.0) + 2.0 * PAD.0, lines * LINE + 2.0 * PAD.1)
}

fn paint(p: &Painter, text: &str, width: f32, c: &Palette) {
    for (i, line) in text.lines().enumerate() {
        let top = PAD.1 + i as f32 * LINE;
        let r = Rect::new(PAD.0, top, width - 2.0 * PAD.0 + 1.0, LINE);
        p.text(line, r, TEXT, c.text);
    }
}

impl Tooltip {
    /// The side of its point it opens to: away from the dock.
    pub fn set_side(&self, side: crate::anchor::Side) {
        self.side.set(side);
    }

    pub fn new(ui: &Rc<Ui>) -> Result<Rc<Tooltip>> {
        let tip = Rc::new(Tooltip {
            window: Window::new(ui, "Tooltip", WindowKind::Tip)?,
            side: Default::default(),
            next: RefCell::default(),
            layer: RefCell::default(),
        });
        let weak: Weak<Tooltip> = Rc::downgrade(&tip);
        tip.window.set_handler(weak);
        Ok(tip)
    }

    /// After a moment, above the point of the screen and in the middle over it.
    pub fn show(&self, text: &str, at: POINT) {
        self.hide();
        let text = text.trim();
        if !text.is_empty() {
            *self.next.borrow_mut() = Some((text.replace("\r\n", "\n"), at));
            self.window.timer(SHOW, DELAY.as_millis() as u32);
        }
    }

    pub fn hide(&self) {
        self.next.take();
        self.window.stop_timer(SHOW);
        self.window.hide();
    }

    fn open(&self, text: &str, at: POINT) -> Result<()> {
        let (work, scale) = monitor_work_area(Some(at));
        let ui = self.window.ui();
        let (w, h) = size(ui.gfx(), text);
        let (pw, ph) = ((w * scale).ceil() as i32, (h * scale).ceil() as i32);
        self.window.place(self.side.get().rect(at, pw, ph, work, 0));
        let layer = Layer::new(ui, w, h, scale)?;
        layer.draw(ui, |p| paint(p, text, w, &ui.palette()))?;
        self.window.clear()?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        self.window.show();
        Ok(())
    }
}

impl Handler for Tooltip {
    fn event(&self, e: Event) {
        if let Event::Timer(SHOW) = e {
            self.window.stop_timer(SHOW);
            let next = self.next.take();
            if let Some((text, at)) = next {
                let _ = self.open(&text, at);
            }
        }
    }
}
