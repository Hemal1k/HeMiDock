//! A context menu in the look of Windows 11.

use crate::*;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::Result;

/// An item, or a line between groups (no entry).
#[derive(Clone)]
pub struct MenuItem {
    entry: Option<(char, String, Action)>,
    /// A heading of a group: grey, not chosen.
    enabled: bool,
    /// The items of a submenu, opened at the side of the item (as `MenuFlyoutSubItem`).
    sub: Option<Rc<Vec<MenuItem>>>,
}

type Action = Rc<dyn Fn()>;

impl MenuItem {
    /// `glyph` of Segoe Fluent Icons, or a space.
    pub fn new(glyph: char, text: impl Into<String>, run: impl Fn() + 'static) -> MenuItem {
        MenuItem {
            entry: Some((glyph, text.into(), Rc::new(run))),
            enabled: true,
            sub: None,
        }
    }

    /// An item that opens a submenu with `items` at its side.
    pub fn sub(glyph: char, text: impl Into<String>, items: Vec<MenuItem>) -> MenuItem {
        MenuItem {
            entry: Some((glyph, text.into(), Rc::new(|| {}))),
            enabled: !items.is_empty(),
            sub: Some(Rc::new(items)),
        }
    }

    pub fn heading(glyph: char, text: impl Into<String>) -> MenuItem {
        MenuItem {
            entry: Some((glyph, text.into(), Rc::new(|| {}))),
            enabled: false,
            sub: None,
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
            sub: None,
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
    /// Shown by `suggest`: the keyboard stays in the field, which hands over the keys of the menu with `key`.
    quiet: Cell<bool>,
    /// The submenu of an item (made the first time one opens) and the menu this one is the submenu of.
    child: RefCell<Option<Rc<Menu>>>,
    parent: RefCell<Weak<Menu>>,
    me: RefCell<Weak<Menu>>,
    /// The item whose submenu is open.
    opened: Cell<Option<usize>>,
    /// When it closed because another window was clicked: a press on the button that opens it closed it.
    lost_at: Cell<Option<std::time::Instant>>,
}

impl Menu {
    /// The side of its point it opens to: away from the dock.
    pub fn set_side(&self, side: crate::anchor::Side) {
        self.side.set(side);
    }

    /// One menu is enough for an app: it gets new items each time it opens.
    pub fn new(ui: &Rc<Ui>) -> Result<Rc<Menu>> {
        let menu = Rc::new(Menu {
            window: Window::new(ui, "Menu", WindowKind::Menu)?,
            side: Default::default(),
            layer: RefCell::default(),
            items: RefCell::default(),
            hot: Cell::default(),
            width: Cell::default(),
            quiet: Cell::default(),
            child: RefCell::default(),
            parent: RefCell::default(),
            me: RefCell::default(),
            opened: Cell::default(),
            lost_at: Cell::default(),
        });
        let weak: Weak<Menu> = Rc::downgrade(&menu);
        *menu.me.borrow_mut() = weak.clone();
        menu.window.set_handler(weak);
        Ok(menu)
    }

    pub fn hide(&self) {
        self.close_sub();
        self.window.hide();
    }

    fn close_sub(&self) {
        self.opened.set(None);
        if let Some(child) = &*self.child.borrow() {
            child.hide();
        }
    }

    /// The whole menu goes: this one and the one it is the submenu of.
    fn hide_all(&self) {
        self.hide();
        if let Some(parent) = self.parent.borrow().upgrade() {
            parent.hide_all();
        }
    }

    /// The mouse is on the open submenu (a click on it takes the keyboard from this menu, which must stay).
    fn over_sub(&self) -> bool {
        let child = self.child.borrow();
        let Some(child) = child.as_ref().filter(|c| c.shown()) else {
            return false;
        };
        let mut at = POINT::default();
        // SAFETY: a plain call.
        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) }.is_err() {
            return false;
        }
        let r = child.window.bounds();
        (r.left..r.right).contains(&at.x) && (r.top..r.bottom).contains(&at.y)
    }

    /// Opens the submenu of the item `i` at its side (right, or left where the screen ends).
    fn open_sub(&self, i: usize) {
        if self.opened.get() == Some(i) {
            return;
        }
        let items = match self.items.borrow().get(i).and_then(|item| item.sub.clone()) {
            Some(items) => items,
            None => return self.close_sub(),
        };
        if self.child.borrow().is_none() {
            let Ok(child) = Menu::new(self.window.ui()) else {
                return;
            };
            *child.parent.borrow_mut() = self.me.borrow().clone();
            *self.child.borrow_mut() = Some(child);
        }
        let child = self.child.borrow().clone();
        let Some(child) = child else { return };
        let r = self.window.bounds();
        let scale = self.window.scale();
        let top = PAD
            + self.items.borrow()[..i]
                .iter()
                .map(MenuItem::height)
                .sum::<f32>();
        let at = POINT {
            x: r.right - (4.0 * scale) as i32,
            y: r.top + ((top - PAD) * scale) as i32,
        };
        self.opened.set(Some(i));
        if let Err(err) = child.show_beside(items.as_ref().clone(), at, r.left) {
            eprintln!("submenu: {err}");
        }
    }

    /// A submenu: its top left corner at `at`, or its right edge at `left` when the screen ends on the right.
    fn show_beside(&self, items: Vec<MenuItem>, at: POINT, left: i32) -> Result<()> {
        self.quiet.set(false);
        let (work, scale) = monitor_work_area(Some(at));
        let ui = self.window.ui();
        let (w, h) = Self::size(ui.gfx(), &items);
        self.width.set(w);
        *self.items.borrow_mut() = items;
        self.hot.set(None);
        let (pw, ph) = ((w * scale) as i32, (h * scale) as i32);
        let x = if at.x + pw <= work.right {
            at.x
        } else {
            (left - pw + (4.0 * scale) as i32).max(work.left)
        };
        let y = at.y.min(work.bottom - ph).max(work.top);
        self.window.place(windows::Win32::Foundation::RECT {
            left: x,
            top: y,
            right: x + pw,
            bottom: y + ph,
        });
        let layer = Layer::new(ui, w, h, scale)?;
        self.window.clear()?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        self.redraw();
        // the keyboard stays in the main menu: a click here takes it, the main menu stays then (`over_sub`)
        self.window.show_quiet();
        Ok(())
    }

    /// It closed a moment ago because another window was pressed: the press on the button of a menu that was open
    /// only closes it (a toggle), it does not open it again.
    pub fn closed_just_now(&self) -> bool {
        self.lost_at
            .take()
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(400))
    }

    pub fn shown(&self) -> bool {
        self.window.visible()
    }

    /// Above the point of the screen (pixels), in the middle over it (or on the side `set_side` says).
    pub fn open(&self, items: Vec<MenuItem>, at: POINT) -> Result<()> {
        self.show_at(items, at, false)
    }

    /// Suggestions for a field (as the list of an `AutoSuggestBox`): the field keeps the keyboard and the typing goes on.
    pub fn suggest(&self, items: Vec<MenuItem>, at: POINT) -> Result<()> {
        self.show_at(items, at, true)
    }

    /// The keys of shown suggestions, from their field: up, down, Enter and Escape. True when the menu took the key.
    pub fn key(&self, key: VIRTUAL_KEY) -> bool {
        if !self.quiet.get() || !self.shown() {
            return false;
        }
        match key {
            VK_DOWN => self.step(true),
            VK_UP => self.step(false),
            VK_ESCAPE => self.window.hide(),
            VK_RETURN => match self.hot.get() {
                Some(i) => self.choose(i),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    /// Suggestions are shown and the mouse is on them: their field loses the keyboard to a click on them.
    pub fn suggestions_clicked(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};
        let (mut at, mut r) = (
            POINT::default(),
            windows::Win32::Foundation::RECT::default(),
        );
        // SAFETY: plain calls on the own window.
        let read = unsafe {
            GetCursorPos(&mut at).is_ok() && GetWindowRect(self.window.hwnd(), &mut r).is_ok()
        };
        self.quiet.get()
            && self.shown()
            && read
            && (r.left..r.right).contains(&at.x)
            && (r.top..r.bottom).contains(&at.y)
    }

    /// The field was left: its suggestions go.
    pub fn drop_suggestions(&self) {
        if self.quiet.get() && self.shown() {
            self.window.hide();
        }
    }

    fn show_at(&self, items: Vec<MenuItem>, at: POINT, quiet: bool) -> Result<()> {
        self.close_sub();
        self.quiet.set(quiet);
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
        // the whole menu with its shadow
        self.window
            .show_coming((from.X, from.Y), 190.0 * ui.speed(), quiet);
        Ok(())
    }

    pub fn size(gfx: &Gfx, items: &[MenuItem]) -> (f32, f32) {
        let texts = items.iter().filter_map(|i| i.entry.as_ref());
        // a long name of a file is cut off
        let widest = texts.map(|(_, t, _)| gfx.measure(t, TEXT).min(MOST));
        let height = items.iter().map(MenuItem::height).sum::<f32>();
        let arrow = if items.iter().any(|i| i.sub.is_some()) {
            24.0
        } else {
            0.0
        };
        let width = widest.fold(0.0, f32::max) + 64.0 + arrow;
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
                // inside the corners of the menu (`ITEM_RADIUS`, 2 in)
                p.fill(row.inset(2.0), crate::ITEM_RADIUS - 2.0, c.hover);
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
            if item.sub.is_some() {
                let arrow = Rect::new(row.x + row.w - 26.0, row.y, 14.0, row.h);
                p.glyph('\u{E76C}', arrow, 10.0, ink);
            }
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
            // the submenu of the item under the mouse opens, any other closes
            if let Some(i) = hot {
                self.open_sub(i);
            }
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
        if items[i].sub.is_some() {
            drop(items);
            self.opened.set(None);
            return self.open_sub(i);
        }
        let run = items[i].entry.as_ref().map(|e| e.2.clone());
        drop(items);
        self.hide_all();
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
            // the right arrow opens the submenu of the chosen item, the left one goes back from a submenu
            Event::Key(VK_RIGHT, _) => {
                if let Some(i) = self.hot.get() {
                    self.open_sub(i);
                }
            }
            Event::Key(VK_LEFT | VK_ESCAPE, _) if self.parent.borrow().upgrade().is_some() => {
                self.hide()
            }
            Event::Key(VK_ESCAPE, _) => self.hide(),
            // a click on the submenu takes the keyboard: the main menu stays; a click anywhere else closes all
            Event::Active(false) if self.over_sub() => {}
            Event::Active(false) => {
                self.lost_at.set(Some(std::time::Instant::now()));
                self.hide_all()
            }
            Event::Theme => self.redraw(),
            _ => {}
        }
    }
}
