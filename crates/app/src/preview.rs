//! Live pictures of the windows of an app above its icon.

use crate::apps::Entry;
use shell::programs;
use shell::tasks::TaskWindow;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use ui::*;
use windows::Win32::Foundation::POINT;
use windows::core::Result;

const THUMB: f32 = 128.0;
/// With more windows there is only a list of their names.
const MOST: usize = 6;
const PAD: f32 = 6.0;
const CARD: f32 = 8.0;
const HEADER: f32 = 30.0;
const CLOSE: f32 = 24.0;
const NAME: Style = Style::new(Font::Text, 12.0, Align::Start);

/// Where the windows of the preview are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cards {
    pub width: f32,
    pub height: f32,
    places: Vec<Rect>,
    pictures: bool,
}

impl Cards {
    /// `ratios` of the windows (none = minimized), in a row at most `room` wide.
    pub fn new(ratios: &[Option<f32>], room: f32) -> Cards {
        let pictures = ratios.len() <= MOST;
        let mut c = Cards {
            pictures,
            ..Default::default()
        };
        if pictures {
            let width = |r: &Option<f32>| r.map_or(200.0, |r| (THUMB * r).clamp(110.0, 260.0));
            let widths: Vec<f32> = ratios.iter().map(width).collect();
            let all: f32 = widths.iter().map(|w| w + 2.0 * CARD).sum::<f32>() + 2.0 * PAD;
            let fit = (room / all).clamp(0.5, 1.0);
            let h = THUMB * fit + HEADER + 2.0 * CARD;
            let mut x = PAD;
            for w in widths {
                let w = w * fit + 2.0 * CARD;
                c.places.push(Rect::new(x, PAD, w, h));
                x += w;
            }
            (c.width, c.height) = (x + PAD, h + 2.0 * PAD);
        } else {
            let (w, h) = (320.0 + 2.0 * CARD, HEADER + 2.0 * CARD);
            let row = |i| Rect::new(PAD, PAD + i as f32 * h, w, h);
            c.places = (0..ratios.len()).map(row).collect();
            c.width = w + 2.0 * PAD;
            c.height = ratios.len() as f32 * h + 2.0 * PAD;
        }
        c
    }

    fn picture(&self, i: usize) -> Option<Rect> {
        let r = self.places[i].inset(CARD);
        let picture = Rect::new(r.x, r.y + HEADER, r.w, r.h - HEADER);
        self.pictures.then_some(picture)
    }

    fn close(&self, i: usize) -> Rect {
        let r = self.places[i].inset(CARD);
        Rect::new(r.x + r.w - CLOSE, r.y, CLOSE, CLOSE)
    }

    fn under(&self, x: f32, y: f32) -> Option<(usize, bool)> {
        let i = self.places.iter().position(|r| r.contains(x, y))?;
        Some((i, self.close(i).contains(x, y)))
    }
}

pub fn paint(
    p: &Painter,
    cards: &Cards,
    entry: &Entry,
    icon: Option<&Pixels>,
    hot: Option<(usize, bool)>,
    hover: Hover<usize>,
    c: &Palette,
) {
    for (i, w) in entry.windows.iter().enumerate() {
        let r = cards.places[i];
        hover.fill(p, i, r, ITEM_RADIUS, c.hover);
        let inner = r.inset(CARD);
        if let Some(icon) = icon {
            p.picture(icon, Rect::new(inner.x + 2.0, inner.y + 4.0, 16.0, 16.0));
            if let Some(at) = cards.picture(i) {
                // under the picture of the window, seen when there is none
                let (x, y) = (at.x + at.w / 2.0 - 24.0, at.y + at.h / 2.0 - 24.0);
                p.picture(icon, Rect::new(x, y, 48.0, 48.0));
            }
        }
        let title = if w.title.trim().is_empty() {
            &entry.name
        } else {
            &w.title
        };
        let room = inner.w - 26.0 - CLOSE - 4.0;
        p.text(
            title,
            Rect::new(inner.x + 26.0, inner.y, room, CLOSE),
            NAME,
            c.text,
        );
        let close = cards.close(i);
        let over = hot == Some((i, true));
        if over {
            p.fill(close, CONTROL_RADIUS, Color(0xFFC4_2B1C));
        }
        let color = if over { Color::WHITE } else { c.text };
        p.glyph('\u{E8BB}', close, 10.0, color);
    }
}

pub struct Preview {
    window: Rc<Window>,
    /// The side of its point it opens to (the side of the dock).
    side: std::cell::Cell<ui::anchor::Side>,
    entry: RefCell<Option<(Entry, Option<Rc<Pixels>>)>>,
    cards: RefCell<Cards>,
    thumbs: RefCell<Vec<Option<Thumbnail>>>,
    layer: RefCell<Option<Layer>>,
    hot: Cell<Option<(usize, bool)>>,
    /// The highlight of the card under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<usize>,
    hovered: Cell<bool>,
    /// The card under the mouse whose window Aero Peek shows after a moment, and whether it shows now.
    peek: Cell<Option<usize>>,
    peeking: Cell<bool>,
}

/// The mouse rests on a card this long before its window is shown alone.
const PEEK: usize = 1;
/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 2;
const PEEK_MS: u32 = 700;

impl Preview {
    /// The side of its point it opens to: away from the dock.
    pub fn set_side(&self, side: ui::anchor::Side) {
        self.side.set(side);
    }

    pub fn new(ui: &Rc<Ui>) -> Result<Rc<Preview>> {
        let preview = Rc::new(Preview {
            window: Window::new(ui, "Preview", WindowKind::Tip)?,
            side: Default::default(),
            entry: RefCell::default(),
            cards: RefCell::default(),
            thumbs: RefCell::default(),
            layer: RefCell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            hovered: Cell::default(),
            peek: Cell::default(),
            peeking: Cell::default(),
        });
        let weak: Weak<Preview> = Rc::downgrade(&preview);
        preview.window.set_handler(weak);
        Ok(preview)
    }

    /// The mouse is in it.
    pub fn hovered(&self) -> bool {
        self.hovered.get()
    }

    /// The app it shows now.
    pub fn shown(&self) -> Option<String> {
        let entry = self.entry.borrow();
        entry.as_ref().map(|(e, _)| e.key().to_string())
    }

    /// Above the point of the screen.
    pub fn show(&self, entry: &Entry, icon: Option<Rc<Pixels>>, at: POINT) -> Result<()> {
        if entry.windows.is_empty() {
            self.hide();
            return Ok(());
        }
        let (work, scale) = monitor_work_area(Some(at));
        let many = entry.windows.len() > MOST;
        let thumb = |w: &TaskWindow| {
            let live = !many && !w.minimized();
            live.then(|| Thumbnail::new(&self.window, w.hwnd()).ok())
                .flatten()
        };
        let thumbs: Vec<Option<Thumbnail>> = entry.windows.iter().map(thumb).collect();
        let ratio = |t: &Option<Thumbnail>| t.as_ref().and_then(Thumbnail::ratio);
        let ratios: Vec<Option<f32>> = thumbs.iter().map(ratio).collect();
        let edge = (8.0 * scale) as i32;
        let cards = Cards::new(&ratios, (work.right - work.left) as f32 / scale - 40.0);
        let (w, h) = (
            (cards.width * scale).ceil() as i32,
            (cards.height * scale).ceil() as i32,
        );
        self.window
            .place(self.side.get().rect(at, w, h, work, edge));
        let layer = Layer::new(self.window.ui(), cards.width, cards.height, scale)?;
        self.window.clear()?;
        self.window.add(&layer.visual()?)?;
        for (i, t) in thumbs.iter().enumerate() {
            if let (Some(t), Some(r)) = (t, cards.picture(i)) {
                t.show(&self.window, r)?;
            }
        }
        *self.layer.borrow_mut() = Some(layer);
        *self.cards.borrow_mut() = cards;
        *self.thumbs.borrow_mut() = thumbs;
        *self.entry.borrow_mut() = Some((entry.clone(), icon));
        self.hot.set(None);
        self.redraw()?;
        self.window.show();
        Ok(())
    }

    pub fn hide(&self) {
        self.stop_peek();
        self.window.hide();
        self.hovered.set(false);
        self.thumbs.take();
        self.entry.take();
    }

    fn redraw(&self) -> Result<()> {
        let (layer, entry) = (self.layer.borrow(), self.entry.borrow());
        let (Some(l), Some((e, icon))) = (layer.as_ref(), entry.as_ref()) else {
            return Ok(());
        };
        let (ui, cards) = (self.window.ui(), self.cards.borrow());
        let icon = icon.as_deref();
        self.fade.set_speed(ui.speed());
        self.fade.follow(self.hot.get().map(|h| h.0));
        let hover = self.fade.hover();
        l.draw(ui, |p| {
            paint(p, &cards, e, icon, self.hot.get(), hover, &ui.palette())
        })?;
        // the highlight still changing: drawn again in a moment
        if self.fade.running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        Ok(())
    }

    fn point(&self, hot: Option<(usize, bool)>) {
        if self.hot.replace(hot) != hot {
            let _ = self.redraw();
        }
        // another card: its window comes after a moment
        let card = hot.map(|(i, _)| i);
        if self.peek.get() != card {
            self.stop_peek();
            self.peek.set(card);
            if card.is_some() {
                self.window.timer(PEEK, PEEK_MS);
            }
        }
    }

    fn start_peek(&self) {
        self.window.stop_timer(PEEK);
        if let Some(w) = self.peek.get().and_then(|i| self.window_at(i)) {
            self.peeking
                .set(shell::peek::start(w.hwnd(), self.window.hwnd()));
        }
    }

    fn stop_peek(&self) {
        self.window.stop_timer(PEEK);
        self.peek.set(None);
        if self.peeking.replace(false) {
            shell::peek::stop(self.window.hwnd());
        }
    }

    fn window_at(&self, i: usize) -> Option<TaskWindow> {
        let entry = self.entry.borrow();
        entry.as_ref()?.0.windows.get(i).cloned()
    }
}

/// The next window of an app, for the wheel of the mouse.
pub fn next(entry: &Entry, wheel: f32) -> Option<&TaskWindow> {
    let n = entry.windows.len();
    let at = entry.windows.iter().position(|w| w.active).unwrap_or(0);
    let step = if wheel < 0.0 { 1 } else { n.checked_sub(1)? };
    entry.windows.get((at + step) % n.max(1))
}

impl Handler for Preview {
    fn event(&self, e: Event) {
        let under = |x, y| self.cards.borrow().under(x, y);
        match e {
            Event::Move(x, y) => {
                self.hovered.set(true);
                self.point(under(x, y));
            }
            Event::Leave => {
                self.hovered.set(false);
                self.point(None);
            }
            Event::Up(button, x, y) => {
                let Some((i, close)) = under(x, y) else {
                    return;
                };
                let Some(w) = self.window_at(i) else {
                    return;
                };
                match button {
                    Button::Middle => w.close(),
                    Button::Left if close => w.close(),
                    Button::Left => {
                        self.hide();
                        programs::bring_forward(w.hwnd());
                    }
                    Button::Right => {}
                }
            }
            Event::Wheel(wheel) => {
                let entry = self.entry.borrow().clone();
                let found = entry.as_ref().and_then(|(e, _)| next(e, wheel));
                if let Some(w) = found {
                    programs::bring_forward(w.hwnd());
                }
            }
            Event::Timer(PEEK) => self.start_peek(),
            Event::Timer(FADE_TIMER) => {
                let _ = self.redraw();
            }
            Event::Theme => {
                let _ = self.redraw();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_fit_on_the_screen() {
        let c = Cards::new(&[Some(1.5), None], 1000.0);
        assert_eq!((c.places[0].w, c.places[1].w), (208.0, 216.0));
        assert_eq!(c.under(10.0, 60.0), Some((0, false)));
        assert_eq!(c.under(c.width - 20.0, 20.0), Some((1, true)));
        let small = Cards::new(&[Some(2.0); 6], 1000.0);
        assert!(small.width < 1100.0 && small.height < c.height);
        assert_eq!(Cards::new(&[None; 7], 1000.0).picture(0), None);
    }

    #[test]
    fn wheel_goes_through_the_windows() {
        let window = |handle, active| TaskWindow {
            handle,
            active,
            ..Default::default()
        };
        let e = Entry {
            windows: vec![window(1, false), window(2, false), window(3, true)],
            ..Default::default()
        };
        assert_eq!(next(&e, -1.0).map(|w| w.handle), Some(1));
        assert_eq!(next(&e, 1.0).map(|w| w.handle), Some(2));
        assert_eq!(next(&Entry::default(), 1.0), None);
        assert_eq!(next(&Entry::default(), -1.0), None);
    }
}
