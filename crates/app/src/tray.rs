//! The icons of the notification area in the dock, and the window with the hidden ones.

use config::Settings;
use shell::tray::{MouseButton, MouseEvent, Tray, TrayIcon, follow};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use ui::*;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetCursorPos, IsWindowVisible};
use windows::core::{Result, w};

/// An icon ready to be drawn.
#[derive(Clone)]
pub struct Item {
    pub icon: TrayIcon,
    picture: Option<Rc<Pixels>>,
}

impl Item {
    /// `hot`: how much of the highlight under the mouse the icon has now (0 – 1).
    pub fn paint(&self, p: &Painter, r: Rect, size: f32, hot: f32, c: &Palette) {
        if hot > 0.0 {
            let a = (c.hover.argb()[0] as f32 * hot).round() as u8;
            p.fill(r, 4.0, c.hover.with_alpha(a));
        }
        if let Some(picture) = &self.picture {
            let (x, y) = (r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0);
            p.picture(picture, Rect::new(x, y, size, size));
        }
    }

    pub fn picture(&self) -> Option<Rc<Pixels>> {
        self.picture.clone()
    }
}

/// The arrow to the hidden icons on the dock: a chevron drawn with a line of 1.7 points, thicker than the glyph of the
/// font (`OverflowGlyph` of the original), pointing where they open: `edge` is the side of the dock (0 bottom, 1 left,
/// 2 right, 3 top).
pub fn paint_arrow(p: &Painter, r: Rect, edge: i32, c: Color) {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (a, b) = (4.5, 2.25);
    let points = match edge {
        1 => [(cx - b, cy - a), (cx + b, cy), (cx - b, cy + a)],
        2 => [(cx + b, cy - a), (cx - b, cy), (cx + b, cy + a)],
        3 => [(cx - a, cy - b), (cx, cy + b), (cx + a, cy - b)],
        _ => [(cx - a, cy + b), (cx, cy - b), (cx + a, cy + b)],
    };
    p.polyline(&points, 1.7, c);
}

#[derive(Clone, Default)]
pub struct Items {
    /// In the dock, in the order of the user.
    pub pinned: Vec<Item>,
    /// Under the arrow.
    pub hidden: Vec<Item>,
}

impl Items {
    /// The same pictures in the same places (a picture is used again while its icon stays the same).
    pub fn same_pictures(&self, o: &Items) -> bool {
        let same = |a: &[Item], b: &[Item]| {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(a, b)| match (&a.picture, &b.picture) {
                        (Some(x), Some(y)) => Rc::ptr_eq(x, y),
                        (None, None) => true,
                        _ => false,
                    })
        };
        same(&self.pinned, &o.pinned) && same(&self.hidden, &o.hidden)
    }

    /// `old` = the icons drawn until now: their pictures are used again; `security` = the shield of the dock shows
    /// Windows Security now, its own icon is left out.
    pub fn new(
        tray: &Tray,
        s: &Settings,
        security: bool,
        pins: &[String],
        px: u32,
        old: &Items,
    ) -> Items {
        if !s.show_tray_area {
            return Items::default();
        }
        let never: Vec<String> = s.tray_hidden.split('|').map(str::to_lowercase).collect();
        let mut pinned = vec![];
        let mut hidden = vec![];
        for icon in tray.icons() {
            let path = icon.path.to_lowercase();
            if !icon.shown(s.show_status_signs, security)
                || (!path.is_empty() && never.contains(&path))
            {
                continue;
            }
            let mut known = old.pinned.iter().chain(&old.hidden);
            let picture = match known.find(|i| i.icon.icon == icon.icon) {
                Some(Item {
                    picture: Some(p), ..
                }) if p.w == px => Some(p.clone()),
                _ => icon
                    .icon
                    .as_ref()
                    .and_then(|h| icon_pixels(h.get(), px).ok())
                    .map(Rc::new),
            };
            match pins.iter().position(|id| icon.matches(id)) {
                Some(order) => pinned.push((order, Item { icon, picture })),
                None => hidden.push(Item { icon, picture }),
            }
        }
        pinned.sort_by_key(|(order, _)| *order);
        Items {
            pinned: pinned.into_iter().map(|(_, i)| i).collect(),
            hidden,
        }
    }
}

pub fn cursor() -> POINT {
    let mut p = POINT::default();
    // SAFETY: a local struct.
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

/// Gives the mouse to the apps of the icons, as Explorer does.
#[derive(Default)]
pub struct Clicks {
    last: RefCell<Option<(String, Instant)>>,
}

impl Clicks {
    /// The left button waits for its release (the icon could be dragged), the others are told at once.
    pub fn down(&self, icon: &TrayIcon, button: Button) {
        if button != Button::Left {
            icon.mouse(MouseEvent::Down(kind(button)), cursor());
        }
    }

    /// `place` = the icon on the screen.
    pub fn up(&self, tray: &Tray, icon: &TrayIcon, button: Button, place: RECT) {
        let at = cursor();
        tray.set_place(icon, place);
        if button != Button::Middle {
            let (work, _) = monitor_work_area(Some(at));
            follow(icon, place, work);
        }
        if button == Button::Left {
            let id = icon.identifier();
            // SAFETY: a plain call.
            let time = Duration::from_millis(unsafe { GetDoubleClickTime() }.into());
            let last = self.last.replace(Some((id.clone(), Instant::now())));
            let double = last.is_some_and(|(i, t)| i == id && t.elapsed() <= time);
            icon.mouse(
                if double {
                    MouseEvent::DoubleClick(MouseButton::Left)
                } else {
                    MouseEvent::Down(MouseButton::Left)
                },
                at,
            );
        }
        icon.mouse(MouseEvent::Up(kind(button)), at);
    }
}

fn kind(b: Button) -> MouseButton {
    match b {
        Button::Left => MouseButton::Left,
        Button::Right => MouseButton::Right,
        Button::Middle => MouseButton::Middle,
    }
}

/// The window with the hidden icons.
pub struct Overflow {
    window: Rc<Window>,
    /// The side of its point it opens to (the side of the dock).
    side: std::cell::Cell<ui::anchor::Side>,
    tip: Rc<Tooltip>,
    tray: Rc<Tray>,
    clicks: Clicks,
    items: RefCell<Vec<Item>>,
    layer: RefCell<Option<Layer>>,
    size: Cell<f32>,
    hot: Cell<Option<usize>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<usize>,
    /// The menu of an app is open: the window stays until it goes.
    hold_until: Cell<Option<Instant>>,
    /// A left press on an icon: which, where, and whether it is dragged already.
    press: Cell<Option<(usize, f32, f32, bool)>>,
    /// An icon dragged out of the window (the point of the screen it was let go at), or Ctrl + clicked (none).
    on_out: RefCell<Option<OnOut>>,
    /// An icon being dragged out of the window: where the mouse is on the screen (none: let go or given up).
    on_drag: RefCell<Option<OnDrag>>,
    /// The picture of the dragged icon going with the mouse until the dock shows where it would land.
    ghost: Rc<Window>,
    ghost_layer: RefCell<Option<(Layer, f32)>>,
}

type OnOut = Box<dyn Fn(TrayIcon, Option<POINT>)>;
/// True: the dock shows the icon itself (its place in the dock).
type OnDrag = Box<dyn Fn(TrayIcon, Option<POINT>) -> bool>;

const PAD: f32 = 6.0;
const HOLD: usize = 1;
/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 2;

impl Overflow {
    /// The side of its point it opens to: away from the dock.
    pub fn set_side(&self, side: ui::anchor::Side) {
        self.side.set(side);
    }

    pub fn new(ui: &Rc<Ui>, tray: Rc<Tray>) -> Result<Rc<Overflow>> {
        let o = Rc::new(Overflow {
            window: Window::new(ui, "Hidden icons", WindowKind::Popup)?,
            side: Default::default(),
            tip: Tooltip::new(ui)?,
            tray,
            clicks: Clicks::default(),
            items: RefCell::default(),
            layer: RefCell::default(),
            size: Cell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            hold_until: Cell::default(),
            press: Cell::default(),
            on_out: RefCell::default(),
            on_drag: RefCell::default(),
            ghost: Window::new(ui, "Dragged icon", WindowKind::Tip)?,
            ghost_layer: RefCell::default(),
        });
        o.ghost.set_clear()?;
        let weak: Weak<Overflow> = Rc::downgrade(&o);
        o.window.set_handler(weak);
        Ok(o)
    }

    pub fn set_on_out(&self, out: impl Fn(TrayIcon, Option<POINT>) + 'static) {
        *self.on_out.borrow_mut() = Some(Box::new(out));
    }

    pub fn set_on_drag(&self, drag: impl Fn(TrayIcon, Option<POINT>) -> bool + 'static) {
        *self.on_drag.borrow_mut() = Some(Box::new(drag));
    }

    fn dragged(&self, i: usize, at: Option<POINT>) {
        let shown = match (self.icon(i), &*self.on_drag.borrow()) {
            (Some(icon), Some(drag)) => drag(icon, at),
            _ => false,
        };
        match at {
            Some(at) if !shown => {
                if let Err(e) = self.show_ghost(i, at) {
                    crate::diag::error("tray", &e.to_string());
                }
            }
            _ => {
                self.ghost.hide();
            }
        }
    }

    /// The picture of icon `i` under the mouse (`at`, a point of the screen), a little bigger, as lifted.
    fn show_ghost(&self, i: usize, at: POINT) -> Result<()> {
        let (_, scale) = monitor_work_area(Some(at));
        let size = self.size.get() * 1.15;
        let side = (size * scale).ceil() as i32;
        let fresh = self
            .ghost_layer
            .borrow()
            .as_ref()
            .is_none_or(|l| !self.ghost.visible() || (l.1 - scale).abs() > 0.01);
        if fresh {
            let picture = self.items.borrow().get(i).and_then(Item::picture);
            let ui = self.ghost.ui();
            let layer = Layer::new(ui, size, size, scale)?;
            layer.draw(ui, |p| {
                if let Some(picture) = &picture {
                    p.picture(picture, Rect::new(0.0, 0.0, size, size));
                }
            })?;
            self.ghost.clear()?;
            self.ghost.add(&layer.visual()?)?;
            *self.ghost_layer.borrow_mut() = Some((layer, scale));
        }
        self.ghost.place(RECT {
            left: at.x - side / 2,
            top: at.y - side / 2,
            right: at.x - side / 2 + side,
            bottom: at.y - side / 2 + side,
        });
        if !self.ghost.visible() {
            self.ghost.show_quiet();
        }
        Ok(())
    }

    fn out(&self, icon: TrayIcon, at: Option<POINT>) {
        self.close();
        if let Some(out) = &*self.on_out.borrow() {
            out(icon, at);
        }
    }

    fn place(&self, i: usize, count: usize) -> Rect {
        let columns = count.clamp(1, 5);
        let (w, h) = (self.size.get() + 12.0, self.size.get() + 14.0);
        let (x, y) = ((i % columns) as f32, (i / columns) as f32);
        Rect::new(PAD + x * w, PAD + y * h, w, h)
    }

    /// Above the point of the screen.
    pub fn toggle(&self, items: Vec<Item>, size: f32, at: POINT) -> Result<()> {
        if self.window.visible() || items.is_empty() {
            self.close();
            return Ok(());
        }
        self.size.set(size);
        let n = items.len();
        let (last, widest) = (self.place(n - 1, n), self.place(n.min(5) - 1, n));
        let (w, h) = (widest.x + widest.w + PAD, last.y + last.h + PAD);
        *self.items.borrow_mut() = items;
        self.hot.set(None);
        self.fade.set_speed(self.window.ui().speed());
        self.fade.reset(None);
        let (work, scale) = monitor_work_area(Some(at));
        let (pw, ph) = ((w * scale).round() as i32, (h * scale).round() as i32);
        self.window.place(self.side.get().rect(at, pw, ph, work, 0));
        let layer = Layer::new(self.window.ui(), w, h, scale)?;
        self.window.clear()?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        self.redraw()?;
        self.window.show();
        Ok(())
    }

    /// The icons changed while the window is open.
    pub fn update(&self, items: &[Item]) {
        if !self.window.visible() {
            return;
        }
        if items.len() != self.items.borrow().len() {
            return self.close();
        }
        *self.items.borrow_mut() = items.to_vec();
        let _ = self.redraw();
    }

    pub fn shown(&self) -> bool {
        self.window.visible()
    }

    /// Closed from outside: a press on the dock (the dock never takes the keyboard, so the window does not lose it).
    pub fn close_now(&self) {
        if self.window.visible() {
            self.close();
        }
    }

    fn close(&self) {
        // a drag given up (Esc, another window in front): its picture over the dock goes
        if let Some((i, ..)) = self.press.take() {
            self.window.release_capture();
            self.dragged(i, None);
        }
        self.ghost.hide();
        self.tip.hide();
        self.hold_until.set(None);
        self.window.stop_timer(HOLD);
        self.window.hide();
    }

    fn redraw(&self) -> Result<()> {
        let layer = self.layer.borrow();
        let Some(l) = layer.as_ref() else {
            return Ok(());
        };
        let (ui, items) = (self.window.ui(), self.items.borrow());
        let colors = ui.palette();
        self.fade.follow(self.hot.get());
        let hover = self.fade.hover();
        // a dragged icon is lifted out of the window: its picture goes with the mouse over the dock
        let lifted = self.press.get().filter(|p| p.3).map(|p| p.0);
        l.draw(ui, |p| {
            for (i, item) in items.iter().enumerate() {
                if Some(i) == lifted {
                    continue;
                }
                let r = self.place(i, items.len()).inset(1.0);
                item.paint(p, r, self.size.get(), hover.level(i), &colors);
            }
        })?;
        // the highlight still changing: drawn again in a moment
        if self.fade.running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        Ok(())
    }

    fn under(&self, x: f32, y: f32) -> Option<usize> {
        let n = self.items.borrow().len();
        (0..n).find(|&i| self.place(i, n).contains(x, y))
    }

    fn icon(&self, i: usize) -> Option<TrayIcon> {
        self.items.borrow().get(i).map(|i| i.icon.clone())
    }

    fn point(&self, hot: Option<usize>) {
        let old = self.hot.replace(hot);
        if old == hot {
            return;
        }
        self.tip.hide();
        if let Some(icon) = old.and_then(|i| self.icon(i)) {
            icon.mouse(MouseEvent::Leave, cursor());
        }
        if let Some((i, icon)) = hot.and_then(|i| Some((i, self.icon(i)?))) {
            icon.mouse(MouseEvent::Enter, cursor());
            let r = self.on_screen(i);
            let at = POINT {
                x: (r.left + r.right) / 2,
                y: r.top - 8,
            };
            self.tip.show(&icon.title, at);
        }
        let _ = self.redraw();
    }

    fn on_screen(&self, i: usize) -> RECT {
        self.window
            .to_screen(self.place(i, self.items.borrow().len()))
    }

    /// Closes when the menu of the app went and something else is in front.
    fn check_hold(&self) {
        // SAFETY: the class of the menus of Windows; plain calls.
        let menu =
            unsafe { FindWindowW(w!("#32768"), None).is_ok_and(|m| IsWindowVisible(m).as_bool()) };
        let waits = self.hold_until.get().is_some_and(|t| Instant::now() < t);
        if menu || waits {
            return;
        }
        self.hold_until.set(None);
        self.window.stop_timer(HOLD);
        if !self.window.active() {
            self.close();
        }
    }
}

impl Handler for Overflow {
    fn event(&self, e: Event) {
        match e {
            Event::Move(x, y) => {
                if let Some((i, fx, fy, moving)) = self.press.get() {
                    if !moving && (x - fx).abs() + (y - fy).abs() >= 6.0 {
                        self.press.set(Some((i, fx, fy, true)));
                        self.tip.hide();
                        let _ = self.redraw();
                    }
                    // the dock shows where it would land
                    if self.press.get().is_some_and(|p| p.3) {
                        self.dragged(i, Some(cursor()));
                    }
                    return;
                }
                self.point(self.under(x, y));
            }
            Event::Leave => self.point(None),
            Event::Down(b, x, y) => {
                // a left press may become a drag out of the window
                if b == Button::Left
                    && !crate::dock::ctrl_down()
                    && let Some(i) = self.under(x, y)
                {
                    self.press.set(Some((i, x, y, false)));
                    self.window.capture();
                }
                if let Some(icon) = self.under(x, y).and_then(|i| self.icon(i)) {
                    self.clicks.down(&icon, b);
                }
            }
            Event::Up(Button::Left, _, _)
                if self.press.get().is_some_and(|(_, _, _, moving)| moving) =>
            {
                let pressed = self.press.take();
                self.window.release_capture();
                if let Some(icon) = pressed.and_then(|(i, ..)| self.icon(i)) {
                    self.out(icon, Some(cursor()));
                }
            }
            Event::Up(Button::Left, x, y) if crate::dock::ctrl_down() => {
                if let Some(icon) = self.under(x, y).and_then(|i| self.icon(i)) {
                    self.out(icon, None);
                }
            }
            Event::Up(b, x, y) => {
                if b == Button::Left
                    && let Some((i, ..)) = self.press.take()
                {
                    self.window.release_capture();
                    self.dragged(i, None);
                }
                let Some((i, icon)) = self.under(x, y).and_then(|i| Some((i, self.icon(i)?)))
                else {
                    return;
                };
                self.tip.hide();
                if b == Button::Right {
                    // the menu comes a moment after the click
                    let until = Instant::now() + Duration::from_millis(900);
                    self.hold_until.set(Some(until));
                    self.window.timer(HOLD, 150);
                }
                self.clicks.up(&self.tray, &icon, b, self.on_screen(i));
            }
            Event::Timer(HOLD) => self.check_hold(),
            Event::Timer(FADE_TIMER) => {
                let _ = self.redraw();
            }
            Event::Active(false) if self.hold_until.get().is_none() => self.close(),
            Event::Key(VK_ESCAPE, _) | Event::Close => self.close(),
            Event::Theme => {
                let _ = self.redraw();
            }
            _ => {}
        }
    }
}
