//! A context menu in the look of Windows 11.

use crate::*;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

/// An item, or a line between groups (no entry).
pub struct MenuItem {
    entry: Option<(char, String, Action)>,
    /// A heading of a group: grey, not chosen.
    enabled: bool,
}

type Action = Rc<dyn Fn()>;

impl MenuItem {
    /// `glyph` of Segoe Fluent Icons, or a space.
    pub fn new(glyph: char, text: impl Into<String>, run: impl Fn() + 'static) -> MenuItem {
        MenuItem {
            entry: Some((glyph, text.into(), Rc::new(run))),
            enabled: true,
        }
    }

    pub fn heading(glyph: char, text: impl Into<String>) -> MenuItem {
        MenuItem {
            entry: Some((glyph, text.into(), Rc::new(|| {}))),
            enabled: false,
        }
    }

    /// Greyed and not chosen when not `on`.
    pub fn enabled(mut self, on: bool) -> MenuItem {
        self.enabled = on;
        self
    }

    pub fn line() -> MenuItem {
        MenuItem {
            entry: None,
            enabled: false,
        }
    }

    fn choosable(&self) -> bool {
        self.entry.is_some() && self.enabled
    }

    fn height(&self) -> f32 {
        if self.entry.is_some() { 34.0 } else { 5.0 }
    }
}

const PAD: f32 = 2.0;
const TEXT: Style = Style::new(Font::Text, 14.0, Align::Start);
const MOST: f32 = 400.0;

pub struct Menu {
    window: Rc<Window>,
    /// The side of its point it opens to (the side of the dock).
    side: std::cell::Cell<crate::anchor::Side>,
    layer: RefCell<Option<Layer>>,
    items: RefCell<Vec<MenuItem>>,
    hot: Cell<Option<usize>>,
    width: Cell<f32>,
}

impl Menu {
    /// The side of its point it opens to: away from the dock.
    pub fn set_side(&self, side: crate::anchor::Side) {
        self.side.set(side);
    }

    /// One menu is enough for an app: it gets new items each time it opens.
    pub fn new(ui: &Rc<Ui>) -> Result<Rc<Menu>> {
        let menu = Rc::new(Menu {
            window: Window::new(ui, "Menu", WindowKind::Popup)?,
            side: Default::default(),
            layer: RefCell::default(),
            items: RefCell::default(),
            hot: Cell::default(),
            width: Cell::default(),
        });
        let weak: Weak<Menu> = Rc::downgrade(&menu);
        menu.window.set_handler(weak);
        Ok(menu)
    }

    pub fn hide(&self) {
        self.window.hide();
    }

    pub fn shown(&self) -> bool {
        self.window.visible()
    }

    /// Above the point of the screen (pixels), in the middle over it (or on the side `set_side` says).
    pub fn open(&self, items: Vec<MenuItem>, at: POINT) -> Result<()> {
        let (work, scale) = monitor_work_area(Some(at));
        let ui = self.window.ui();
        let (w, h) = Self::size(ui.gfx(), &items);
        self.width.set(w);
        *self.items.borrow_mut() = items;
        self.hot.set(None);
        let (pw, ph) = ((w * scale) as i32, (h * scale) as i32);
        self.window.place(self.side.get().rect(at, pw, ph, work, 0));
        let layer = Layer::new(ui, w, h, scale)?;
        self.window.clear()?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        self.redraw();
        let from = self.side.get().come_from(14.0 * scale);
        let content = self.window.content().cast()?;
        motion::come_in(&content, from, Vector2::default(), 190.0 * ui.speed())?;
        self.window.show();
        Ok(())
    }

    pub fn size(gfx: &Gfx, items: &[MenuItem]) -> (f32, f32) {
        let texts = items.iter().filter_map(|i| i.entry.as_ref());
        // a long name of a file is cut off
        let widest = texts.map(|(_, t, _)| gfx.measure(t, TEXT).min(MOST));
        let height = items.iter().map(MenuItem::height).sum::<f32>();
        let width = widest.fold(0.0, f32::max) + 64.0;
        (width.max(160.0), height + 2.0 * PAD)
    }

    fn redraw(&self) {
        if let Some(l) = &*self.layer.borrow() {
            let ui = self.window.ui();
            let (items, hot) = (self.items.borrow(), self.hot.get());
            let _ = l.draw(ui, |p| {
                Self::paint(p, &items, hot, self.width.get(), &ui.palette())
            });
        }
    }

    /// Also without a window, for pictures to compare.
    pub fn paint(p: &Painter, items: &[MenuItem], hot: Option<usize>, width: f32, c: &Palette) {
        let mut y = PAD;
        for (i, item) in items.iter().enumerate() {
            let row = Rect::new(PAD, y, width - 2.0 * PAD, item.height());
            y += row.h;
            let Some((glyph, text, _)) = &item.entry else {
                p.fill(Rect::new(0.0, row.y + 2.0, width, 1.0), 0.0, c.divider);
                continue;
            };
            if hot == Some(i) {
                p.fill(row.inset(2.0), 4.0, c.hover);
            }
            let ink = if item.enabled { c.text } else { c.text3 };
            p.glyph(
                *glyph,
                Rect::new(row.x + 10.0, row.y, 18.0, row.h),
                16.0,
                ink,
            );
            let text_at = Rect::new(row.x + 40.0, row.y, row.w - 48.0, row.h);
            p.text(text, text_at, TEXT, ink);
        }
    }

    fn under(&self, y: f32) -> Option<usize> {
        let mut top = PAD;
        self.items.borrow().iter().position(|i| {
            let here = i.choosable() && y >= top && y < top + i.height();
            top += i.height();
            here
        })
    }

    fn set_hot(&self, hot: Option<usize>) {
        if self.hot.replace(hot) != hot {
            self.redraw();
        }
    }

    /// The next item up or down, over the lines and around the ends.
    fn step(&self, down: bool) {
        let next = {
            let items = self.items.borrow();
            let n = items.len();
            let mut i = self.hot.get().unwrap_or(if down { n - 1 } else { 0 });
            loop {
                i = (i + if down { 1 } else { n - 1 }) % n;
                if items[i].choosable() || !items.iter().any(MenuItem::choosable) {
                    break i;
                }
            }
        };
        self.set_hot(Some(next));
    }

    fn choose(&self, i: usize) {
        let items = self.items.borrow();
        let run = items[i].entry.as_ref().map(|e| e.2.clone());
        drop(items);
        self.window.hide();
        if let Some(run) = run {
            run();
        }
    }
}

impl Handler for Menu {
    fn event(&self, e: Event) {
        match e {
            Event::Move(_, y) => self.set_hot(self.under(y)),
            Event::Leave => self.set_hot(None),
            Event::Up(_, _, y) => {
                if let Some(i) = self.under(y) {
                    self.choose(i);
                }
            }
            Event::Key(VK_DOWN, _) => self.step(true),
            Event::Key(VK_UP, _) => self.step(false),
            Event::Key(VK_RETURN, _) => {
                if let Some(i) = self.hot.get() {
                    self.choose(i);
                }
            }
            Event::Key(VK_ESCAPE, _) | Event::Active(false) => self.window.hide(),
            Event::Theme => self.redraw(),
            _ => {}
        }
    }
}
