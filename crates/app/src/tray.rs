//! The icons of the notification area in the dock, and the window with the hidden ones.

use config::Settings;
use shell::tray::{MouseButton, MouseEvent, Tray, TrayIcon, follow};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use ui::*;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetDoubleClickTime, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetCursorPos, GetWindowRect, IsWindowVisible,
};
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
            p.fill(r, CONTROL_RADIUS, c.hover.with_alpha(a));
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
/// font, pointing where they open: `edge` is the side of the dock (0 bottom, 1 left,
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
    /// Windows Security now, its own icon is left out; `order` = the order of the hidden icons the user chose (the
    /// others after them).
    pub fn new(
        tray: &Tray,
        s: &Settings,
        security: bool,
        (pins, order): (&[String], &[String]),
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
        hidden.sort_by_key(|i| {
            (order.iter())
                .position(|id| i.icon.matches(id))
                .unwrap_or(usize::MAX)
        });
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

/// The picture of a dragged tray icon going with the mouse over everything, as the drag image of Windows: one picture
/// for the whole drag, from the window of the hidden icons, from the dock and between them. It is lifted when the drag
/// starts (it grows a little) and lands when it is let go: it flies to the place where the icon is shown then and
/// shrinks to its size there, so the icon never jumps from the mouse to its place.
pub struct Ghost {
    window: Rc<Window>,
    /// The layer drawn, its picture, its size in points and the scale it was drawn at.
    layer: RefCell<Option<Drawn>>,
    /// When it was lifted: it grows for `LIFT_MS`.
    lifted: Cell<Option<Instant>>,
    flight: RefCell<Option<Flight>>,
}

/// The layer of the picture with the mouse, the picture, its size in points and the scale.
type Drawn = (Layer, Rc<Pixels>, f32, f32);

/// The picture flying to where the icon lands: from where it was let go to the middle of that place (asked on each
/// frame: the dock may still glide to its new length), then `done` (the icon shows itself there).
struct Flight {
    from: POINT,
    started: Instant,
    length: f32,
    to: Box<dyn Fn() -> Option<POINT>>,
    done: Option<Box<dyn FnOnce()>>,
}

/// A dragged icon is a little bigger, as lifted.
const LIFT: f32 = 1.15;
/// How long it grows when lifted and how long it flies to its place (× the speed of the animations).
const LIFT_MS: f32 = 120.0;
const FLY_MS: f32 = 220.0;
const LIFT_TIMER: usize = 1;
const FLY_TIMER: usize = 2;

impl Ghost {
    fn new(ui: &Rc<Ui>) -> Result<Rc<Ghost>> {
        let window = Window::new(ui, "Dragged icon", WindowKind::Tip)?;
        window.set_clear()?;
        let g = Rc::new(Ghost {
            window,
            layer: RefCell::default(),
            lifted: Cell::default(),
            flight: RefCell::default(),
        });
        let weak: Weak<Ghost> = Rc::downgrade(&g);
        g.window.set_handler(weak);
        Ok(g)
    }

    /// `picture` (an icon of `size` points) with its middle at `at`, a point of the screen.
    pub fn show(&self, picture: &Rc<Pixels>, size: f32, at: POINT) -> Result<()> {
        // a new drag while the last icon still flies: it lands at once
        self.land();
        let (_, scale) = monitor_work_area(Some(at));
        let size = size * LIFT;
        let fresh = self.layer.borrow().as_ref().is_none_or(|(_, p, s, sc)| {
            !Rc::ptr_eq(p, picture) || (s - size).abs() > 0.01 || (sc - scale).abs() > 0.01
        });
        if fresh {
            let ui = self.window.ui();
            let layer = Layer::new(ui, size, size, scale)?;
            layer.draw(ui, |p| {
                p.picture(picture, Rect::new(0.0, 0.0, size, size));
            })?;
            self.window.clear()?;
            self.window.add(&layer.visual()?)?;
            *self.layer.borrow_mut() = Some((layer, picture.clone(), size, scale));
        }
        self.put(at);
        if !self.window.visible() {
            // lifted: it grows from the size of the icon
            self.lifted.set(Some(Instant::now()));
            self.lift_step();
            self.window.show_quiet();
        }
        Ok(())
    }

    /// Its middle at `at`.
    fn put(&self, at: POINT) {
        let side = self
            .layer
            .borrow()
            .as_ref()
            .map_or(1, |(_, _, size, scale)| (size * scale).ceil() as i32);
        self.window.place(RECT {
            left: at.x - side / 2,
            top: at.y - side / 2,
            right: at.x - side / 2 + side,
            bottom: at.y - side / 2 + side,
        });
    }

    fn set_scale(&self, f: f32) {
        if let Some((layer, ..)) = &*self.layer.borrow() {
            let _ = layer.set_scale(f);
        }
    }

    fn lift_step(&self) {
        let Some(at) = self.lifted.get() else {
            return;
        };
        let length = LIFT_MS * self.window.ui().speed();
        let t = if length <= 0.0 {
            1.0
        } else {
            (at.elapsed().as_secs_f32() * 1000.0 / length).min(1.0)
        };
        let e = 1.0 - (1.0 - t).powi(3);
        self.set_scale(1.0 / LIFT + (1.0 - 1.0 / LIFT) * e);
        if t >= 1.0 {
            self.lifted.set(None);
            self.window.stop_timer(LIFT_TIMER);
        } else {
            self.window.timer(LIFT_TIMER, ui::fade::FRAME_MS);
        }
    }

    /// Let go: it flies to `to` (asked on each frame) and shrinks to the size of the icon, then hides and `done` shows
    /// the icon there. Without animations, or when it is not shown, at once.
    pub fn fly(&self, to: impl Fn() -> Option<POINT> + 'static, done: impl FnOnce() + 'static) {
        self.land();
        let length = FLY_MS * self.window.ui().speed();
        if !self.window.visible() || length <= 0.0 {
            self.hide();
            done();
            return;
        }
        let mut r = RECT::default();
        // SAFETY: the own window.
        let _ = unsafe { GetWindowRect(self.window.hwnd(), &mut r) };
        *self.flight.borrow_mut() = Some(Flight {
            from: POINT {
                x: (r.left + r.right) / 2,
                y: (r.top + r.bottom) / 2,
            },
            started: Instant::now(),
            length,
            to: Box::new(to),
            done: Some(Box::new(done)),
        });
        self.lifted.set(None);
        self.window.stop_timer(LIFT_TIMER);
        self.fly_step();
    }

    fn fly_step(&self) {
        let (at, scale, end) = {
            let flight = self.flight.borrow();
            let Some(f) = flight.as_ref() else {
                return;
            };
            let t = (f.started.elapsed().as_secs_f32() * 1000.0 / f.length).min(1.0);
            // fast at first, softly at the end
            let e = 1.0 - (1.0 - t).powi(3);
            let to = (f.to)().unwrap_or(f.from);
            let at = POINT {
                x: f.from.x + ((to.x - f.from.x) as f32 * e).round() as i32,
                y: f.from.y + ((to.y - f.from.y) as f32 * e).round() as i32,
            };
            (at, 1.0 + (1.0 / LIFT - 1.0) * e, t >= 1.0)
        };
        self.put(at);
        self.set_scale(scale);
        if end {
            self.land();
        } else {
            self.window.timer(FLY_TIMER, ui::fade::FRAME_MS);
        }
    }

    /// The flight ends: hidden, and the icon shows at its place.
    fn land(&self) {
        let flight = self.flight.borrow_mut().take();
        let Some(mut f) = flight else {
            return;
        };
        self.window.stop_timer(FLY_TIMER);
        self.window.hide();
        self.set_scale(1.0);
        if let Some(done) = f.done.take() {
            done();
        }
    }

    pub fn hide(&self) {
        self.land();
        self.lifted.set(None);
        self.window.stop_timer(LIFT_TIMER);
        if self.window.visible() {
            self.window.hide();
        }
    }

    /// Shown with the mouse, not flying to its place.
    pub fn held(&self) -> bool {
        self.window.visible() && self.flight.borrow().is_none()
    }
}

impl Handler for Ghost {
    fn event(&self, e: Event) {
        match e {
            Event::Timer(LIFT_TIMER) => self.lift_step(),
            Event::Timer(FLY_TIMER) => self.fly_step(),
            _ => {}
        }
    }
}

/// The window with the hidden icons. As in Windows it stays open while an icon is dragged: its icons can be put in
/// another order, dragged out onto the dock, and an icon of the dock dragged onto the arrow opens it and can be put
/// among them. The others glide aside where the dragged icon would land.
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
    /// The cells of the window: one per icon, one more when it was opened for an icon of the dock.
    cells: Cell<usize>,
    hot: Cell<Option<usize>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<usize>,
    /// The menu of an app is open: the window stays until it goes.
    hold_until: Cell<Option<Instant>>,
    /// A left press on an icon: which, where, and whether it is dragged already.
    press: Cell<Option<(usize, f32, f32, bool)>>,
    /// An icon of the dock dragged over the window (it was opened for it).
    incoming: RefCell<Option<Item>>,
    /// The cell under the mouse while an icon is dragged over the window: there it would land.
    slot: Cell<Option<usize>>,
    /// Where each icon is drawn now (x, y in points) and how fast it goes: the icons glide to their cells.
    glide: RefCell<Vec<[f32; 4]>>,
    /// An icon dragged out of the window (the point of the screen it was let go at), or Ctrl + clicked (none).
    on_out: RefCell<Option<OnOut>>,
    /// An icon being dragged out of the window: where the mouse is on the screen (none: over the window, let go or
    /// given up).
    on_drag: RefCell<Option<OnDrag>>,
    /// The icons of the window put in a new order.
    on_order: RefCell<Option<OnOrder>>,
    ghost: Rc<Ghost>,
    /// An icon flying to its cell (`land`): drawn when it arrived.
    landing: RefCell<Option<String>>,
    /// The point of the screen it opens at.
    anchor: Cell<POINT>,
    me: RefCell<Weak<Overflow>>,
}

/// True: the dock took the icon (it is kept there now).
type OnOut = Box<dyn Fn(TrayIcon, Option<POINT>) -> bool>;
type OnDrag = Box<dyn Fn(TrayIcon, Option<POINT>)>;
type OnOrder = Box<dyn Fn(Vec<TrayIcon>)>;

const PAD: f32 = 6.0;
const HOLD: usize = 1;
/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 2;
/// A frame of the icons gliding to their cells.
const GLIDE_TIMER: usize = 3;
/// How long they glide (× the speed of the animations), as the icons of the dock.
const GLIDE_MS: f32 = 200.0;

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
            cells: Cell::new(1),
            hot: Cell::default(),
            fade: Fade::default(),
            hold_until: Cell::default(),
            press: Cell::default(),
            incoming: RefCell::default(),
            slot: Cell::default(),
            glide: RefCell::default(),
            on_out: RefCell::default(),
            on_drag: RefCell::default(),
            on_order: RefCell::default(),
            ghost: Ghost::new(ui)?,
            landing: RefCell::default(),
            anchor: Cell::default(),
            me: RefCell::default(),
        });
        let weak: Weak<Overflow> = Rc::downgrade(&o);
        *o.me.borrow_mut() = weak.clone();
        o.window.set_handler(weak);
        Ok(o)
    }

    pub fn set_on_out(&self, out: impl Fn(TrayIcon, Option<POINT>) -> bool + 'static) {
        *self.on_out.borrow_mut() = Some(Box::new(out));
    }

    pub fn set_on_drag(&self, drag: impl Fn(TrayIcon, Option<POINT>) + 'static) {
        *self.on_drag.borrow_mut() = Some(Box::new(drag));
    }

    pub fn set_on_order(&self, order: impl Fn(Vec<TrayIcon>) + 'static) {
        *self.on_order.borrow_mut() = Some(Box::new(order));
    }

    /// The picture going with the mouse while a tray icon is dragged.
    pub fn ghost(&self) -> &Rc<Ghost> {
        &self.ghost
    }

    /// The middle of the cell of an icon on the screen.
    fn center_of(&self, id: &str) -> Option<POINT> {
        if !self.window.visible() {
            return None;
        }
        let i = (self.items.borrow().iter()).position(|i| i.icon.identifier() == id)?;
        let r = self.on_screen(i);
        Some(POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        })
    }

    /// The picture with the mouse flies into the cell of the icon, which shows when it arrived.
    pub fn land(&self, icon: &TrayIcon) {
        let id = icon.identifier();
        *self.landing.borrow_mut() = Some(id.clone());
        let _ = self.redraw();
        let (to, done) = (self.me.borrow().clone(), self.me.borrow().clone());
        self.ghost.fly(
            move || to.upgrade()?.center_of(&id),
            move || {
                if let Some(o) = done.upgrade() {
                    o.landing.take();
                    let _ = o.redraw();
                }
            },
        );
    }

    /// The dock is told where an icon of this window is dragged (none: over this window, or not any more).
    fn tell_dock(&self, i: usize, at: Option<POINT>) {
        if let (Some(icon), Some(drag)) = (self.icon(i), &*self.on_drag.borrow()) {
            drag(icon, at);
        }
    }

    /// Icon `i` of the window dragged with the mouse: over the window the others make room where it would land, outside
    /// it keeps its own cell and the dock shows where it would go there.
    fn drag_own(&self, i: usize) -> Result<()> {
        let at = cursor();
        let inside = self.inside(at);
        self.slot.set(inside.map(|(x, y)| self.cell_at(x, y)));
        self.tell_dock(i, if inside.is_some() { None } else { Some(at) });
        let picture = self.items.borrow().get(i).and_then(Item::picture);
        if let Some(picture) = picture {
            self.ghost.show(&picture, self.size.get(), at)?;
        }
        self.arrange()
    }

    /// The point of the screen in this window, in its points.
    fn inside(&self, at: POINT) -> Option<(f32, f32)> {
        if !self.window.visible() {
            return None;
        }
        let mut r = RECT::default();
        // SAFETY: the own window.
        unsafe { GetWindowRect(self.window.hwnd(), &mut r).ok()? };
        let inside = at.x >= r.left && at.x < r.right && at.y >= r.top && at.y < r.bottom;
        let scale = self.window.scale();
        inside.then(|| {
            (
                (at.x - r.left) as f32 / scale,
                (at.y - r.top) as f32 / scale,
            )
        })
    }

    /// The size of a cell in points.
    fn cell_size(&self) -> (f32, f32) {
        (self.size.get() + 12.0, self.size.get() + 14.0)
    }

    /// Cell `i` of the window: in rows of five.
    fn place(&self, i: usize) -> Rect {
        let columns = self.cells.get().clamp(1, 5);
        let (w, h) = self.cell_size();
        let (x, y) = ((i % columns) as f32, (i / columns) as f32);
        Rect::new(PAD + x * w, PAD + y * h, w, h)
    }

    /// The cell nearest to a point of the window.
    fn cell_at(&self, x: f32, y: f32) -> usize {
        let cells = self.cells.get().max(1);
        let columns = cells.clamp(1, 5);
        let rows = cells.div_ceil(columns);
        let (w, h) = self.cell_size();
        let column = ((x - PAD) / w).floor().clamp(0.0, (columns - 1) as f32) as usize;
        let row = ((y - PAD) / h).floor().clamp(0.0, (rows - 1) as f32) as usize;
        (row * columns + column).min(cells - 1)
    }

    /// The icon of the window being dragged.
    fn lifted(&self) -> Option<usize> {
        self.press.get().filter(|p| p.3).map(|p| p.0)
    }

    /// The cells the icons go to (none: the dragged one): the cell where a dragged icon would land stays free.
    fn goals(&self) -> Vec<Option<Rect>> {
        let n = self.items.borrow().len();
        let lifted = self.lifted();
        // outside the window an icon of the window keeps its own cell, one of the dock none
        let gap = self.slot.get().or(lifted);
        let mut k = 0;
        (0..n)
            .map(|i| {
                if Some(i) == lifted {
                    return None;
                }
                let cell = if gap.is_some_and(|g| k >= g) {
                    k + 1
                } else {
                    k
                };
                k += 1;
                Some(self.place(cell))
            })
            .collect()
    }

    /// The icons go to their cells: gliding, as the icons of the dock (at once without animations).
    fn arrange(&self) -> Result<()> {
        let goals = self.goals();
        {
            let mut glide = self.glide.borrow_mut();
            if glide.len() != goals.len() {
                *glide = (goals.iter())
                    .map(|r| r.map_or([0.0; 4], |r| [r.x, r.y, 0.0, 0.0]))
                    .collect();
            }
            if self.window.ui().speed() <= 0.0 {
                for (s, r) in glide.iter_mut().zip(&goals) {
                    if let Some(r) = r {
                        *s = [r.x, r.y, 0.0, 0.0];
                    }
                }
            }
        }
        self.glide_step()
    }

    /// A frame of the glide: each icon pulled to its cell by a spring without bounce, so a new cell on the way bends
    /// its path without a jerk.
    fn glide_step(&self) -> Result<()> {
        let goals = self.goals();
        let length = GLIDE_MS * self.window.ui().speed();
        // a critically damped spring settles in about 4.5 / w
        let w = 4.5 / (length.max(1.0) / 1000.0);
        let dt = ui::fade::FRAME_MS as f32 / 1000.0;
        let done = {
            let mut glide = self.glide.borrow_mut();
            for (s, goal) in glide.iter_mut().zip(&goals) {
                let Some(goal) = goal else {
                    continue;
                };
                for (axis, to) in [(0, goal.x), (1, goal.y)] {
                    // two half steps keep the spring steady when it is fast
                    for _ in 0..2 {
                        let pull = w * w * (to - s[axis]) - 2.0 * w * s[axis + 2];
                        s[axis + 2] += pull * dt / 2.0;
                        s[axis] += s[axis + 2] * dt / 2.0;
                    }
                    if (to - s[axis]).abs() < 0.3 && s[axis + 2].abs() < 8.0 {
                        s[axis] = to;
                        s[axis + 2] = 0.0;
                    }
                }
            }
            glide
                .iter()
                .zip(&goals)
                .all(|(s, g)| g.is_none_or(|g| s[0] == g.x && s[1] == g.y))
        };
        if done {
            self.window.stop_timer(GLIDE_TIMER);
        } else {
            self.window.timer(GLIDE_TIMER, ui::fade::FRAME_MS);
        }
        self.redraw()
    }

    /// An icon dragged out (let go at `at`) or Ctrl + clicked (none). Dragged onto the dock it lands there and this
    /// window stays open, as in Windows; let go elsewhere it flies back to its cell.
    fn out(&self, icon: TrayIcon, at: Option<POINT>) {
        if at.is_none() {
            self.close();
        }
        let taken = match &*self.on_out.borrow() {
            Some(out) => out(icon.clone(), at),
            None => false,
        };
        if at.is_some() && !taken {
            self.land(&icon);
        }
    }

    /// Opens with these icons above the point of the screen; `extra`: with a free cell for an icon of the dock.
    fn open(&self, items: Vec<Item>, size: f32, at: POINT, extra: bool) -> Result<()> {
        self.size.set(size);
        self.anchor.set(at);
        let cells = (items.len() + usize::from(extra)).max(1);
        self.cells.set(cells);
        let (last, widest) = (self.place(cells - 1), self.place(cells.min(5) - 1));
        let (w, h) = (widest.x + widest.w + PAD, last.y + last.h + PAD);
        *self.items.borrow_mut() = items;
        self.hot.set(None);
        self.slot.set(None);
        self.glide.borrow_mut().clear();
        self.window.stop_timer(GLIDE_TIMER);
        self.fade.set_speed(self.window.ui().speed());
        self.fade.reset(None);
        let (work, scale) = monitor_work_area(Some(at));
        let (pw, ph) = ((w * scale).round() as i32, (h * scale).round() as i32);
        self.window.place(self.side.get().rect(at, pw, ph, work, 0));
        let layer = Layer::new(self.window.ui(), w, h, scale)?;
        self.window.clear()?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        self.redraw()
    }

    /// Above the point of the screen.
    pub fn toggle(&self, items: Vec<Item>, size: f32, at: POINT) -> Result<()> {
        if self.window.visible() || items.is_empty() {
            self.close();
            return Ok(());
        }
        self.open(items, size, at, false)?;
        self.show_coming(false);
        Ok(())
    }

    /// Shown as the flyouts of Windows 11 come: from the dock, fading in.
    fn show_coming(&self, quiet: bool) {
        let ui = self.window.ui();
        let from = self.side.get().come_from(16.0 * self.window.scale());
        self.window
            .show_coming((from.X, from.Y), 180.0 * ui.speed(), quiet);
    }

    /// The icons changed while the window is open: it takes their number, the icons that stay glide to their new
    /// cells from where they were.
    fn relayout(&self, items: &[Item]) -> Result<()> {
        let window_rect = || {
            let mut r = RECT::default();
            // SAFETY: the own window.
            let _ = unsafe { GetWindowRect(self.window.hwnd(), &mut r) };
            r
        };
        let old_rect = window_rect();
        let old_items = self.items.borrow().clone();
        let old_glide = self.glide.borrow().clone();
        self.open(items.to_vec(), self.size.get(), self.anchor.get(), false)?;
        let new_rect = window_rect();
        let scale = self.window.scale();
        let (dx, dy) = (
            (old_rect.left - new_rect.left) as f32 / scale,
            (old_rect.top - new_rect.top) as f32 / scale,
        );
        let goals = self.goals();
        let glide: Vec<[f32; 4]> = (items.iter().zip(&goals))
            .map(|(item, goal)| {
                let id = item.icon.identifier();
                let was = (old_items.iter())
                    .position(|o| o.icon.identifier() == id)
                    .filter(|_| old_glide.len() == old_items.len())
                    .and_then(|k| old_glide.get(k));
                match (was, goal) {
                    (Some(s), _) => [s[0] + dx, s[1] + dy, 0.0, 0.0],
                    (None, Some(r)) => [r.x, r.y, 0.0, 0.0],
                    (None, None) => [0.0; 4],
                }
            })
            .collect();
        *self.glide.borrow_mut() = glide;
        self.arrange()
    }

    /// Opened for an icon of the dock held on the arrow, as in Windows: with a free cell for it, without taking the
    /// keyboard (the dock holds the mouse).
    pub fn open_for(&self, items: Vec<Item>, incoming: Item, size: f32, at: POINT) -> Result<()> {
        if self.window.visible() {
            self.close();
        }
        self.open(items, size, at, true)?;
        *self.incoming.borrow_mut() = Some(incoming);
        self.show_coming(true);
        Ok(())
    }

    /// Opened for an icon of the dock (`open_for`) that is still dragged.
    pub fn receiving(&self) -> bool {
        self.incoming.borrow().is_some() && self.window.visible()
    }

    /// The icon of the dock dragged to `at`, a point of the screen: over this window the others make room where it
    /// would land. True when it is over the window.
    pub fn incoming_at(&self, at: POINT) -> Result<bool> {
        if !self.receiving() {
            return Ok(false);
        }
        let slot = self.inside(at).map(|(x, y)| self.cell_at(x, y));
        if self.slot.replace(slot) != slot {
            self.arrange()?;
        }
        Ok(slot.is_some())
    }

    /// The icon of the dock let go at `at`: over this window, before which of its icons it goes (none: the last); the
    /// window stays open and the icon lands in it (`land`, once it is among the hidden ones). Let go elsewhere the
    /// window closes.
    pub fn incoming_drop(&self, at: POINT) -> Option<Option<TrayIcon>> {
        self.incoming.borrow().as_ref()?;
        let before = self.inside(at).map(|(x, y)| {
            let cell = self.cell_at(x, y);
            self.items.borrow().get(cell).map(|i| i.icon.clone())
        });
        if before.is_none() {
            self.close();
        } else {
            self.incoming.take();
        }
        before
    }

    /// The icons changed while the window is open.
    pub fn update(&self, items: &[Item]) {
        if !self.window.visible() {
            return;
        }
        if items.len() != self.items.borrow().len() {
            // not while an icon of the dock is held over it: that one is in the area still
            if self.receiving() {
                return;
            }
            if items.is_empty() {
                return self.close();
            }
            if let Err(e) = self.relayout(items) {
                crate::diag::error("tray", &e.to_string());
            }
            return;
        }
        // an icon dragged keeps its place in the list until it is let go
        if self.press.get().is_some() {
            return;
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
        // a drag given up (Esc, another window in front): the dock forgets it
        if let Some((i, ..)) = self.press.take() {
            self.window.release_capture();
            self.tell_dock(i, None);
        }
        let incoming = self.incoming.take().is_some();
        // the picture with the mouse stays while an icon of the dock is still dragged, and flies on to its place
        if !incoming && self.ghost.held() {
            self.ghost.hide();
        }
        self.landing.take();
        self.slot.set(None);
        self.glide.borrow_mut().clear();
        self.window.stop_timer(GLIDE_TIMER);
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
        let goals = self.goals();
        let glide = self.glide.borrow();
        let (w, h) = self.cell_size();
        let landing = self.landing.borrow().clone();
        l.draw(ui, |p| {
            for (i, item) in items.iter().enumerate() {
                // a dragged icon is lifted out of the window: its picture goes with the mouse (also while it flies
                // to its cell)
                let Some(goal) = goals.get(i).copied().flatten() else {
                    continue;
                };
                if landing.as_ref() == Some(&item.icon.identifier()) {
                    continue;
                }
                let r = match glide.get(i) {
                    Some(s) if glide.len() == goals.len() => Rect::new(s[0], s[1], w, h),
                    _ => goal,
                };
                item.paint(p, r.inset(1.0), self.size.get(), hover.level(i), &colors);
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
        (0..n).find(|&i| self.place(i).contains(x, y))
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
        self.window.to_screen(self.place(i))
    }

    /// Icon `i` let go over this window at `x`, `y`: it goes to the cell there and glides into it from the mouse.
    fn reorder(&self, i: usize, x: f32, y: f32) -> Result<()> {
        let cell = self.cell_at(x, y);
        let order = {
            let mut items = self.items.borrow_mut();
            if i >= items.len() {
                return Ok(());
            }
            let item = items.remove(i);
            let to = cell.min(items.len());
            items.insert(to, item);
            let mut glide = self.glide.borrow_mut();
            if glide.len() == items.len() {
                glide.remove(i);
                let (w, h) = self.cell_size();
                glide.insert(to, [x - w / 2.0, y - h / 2.0, 0.0, 0.0]);
            }
            items.iter().map(|i| i.icon.clone()).collect::<Vec<_>>()
        };
        self.slot.set(None);
        if let Some(on_order) = &*self.on_order.borrow() {
            on_order(order);
        }
        self.arrange()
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
                    if !moving {
                        // the threshold of a drag (a click that slipped a little stays a click)
                        if (x - fx).abs().max((y - fy).abs()) < 4.0 {
                            return;
                        }
                        self.press.set(Some((i, fx, fy, true)));
                        self.tip.hide();
                        self.point(None);
                    }
                    if let Err(e) = self.drag_own(i) {
                        crate::diag::error("tray", &e.to_string());
                    }
                    return;
                }
                if self.incoming.borrow().is_none() {
                    self.point(self.under(x, y));
                }
            }
            Event::Leave => self.point(None),
            Event::Down(b, x, y) => {
                // a left press may become a drag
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
                let Some((i, ..)) = self.press.take() else {
                    return;
                };
                self.window.release_capture();
                let at = cursor();
                match self.inside(at) {
                    // let go over the window: another order of the hidden icons
                    Some((x, y)) => {
                        self.tell_dock(i, None);
                        let icon = self.icon(i);
                        if let Err(e) = self.reorder(i, x, y) {
                            crate::diag::error("tray", &e.to_string());
                        }
                        if let Some(icon) = icon {
                            self.land(&icon);
                        }
                    }
                    None => {
                        if let Some(icon) = self.icon(i) {
                            self.out(icon, Some(at));
                        } else {
                            self.ghost.hide();
                        }
                    }
                }
            }
            Event::Up(Button::Left, x, y) if crate::dock::ctrl_down() => {
                if let Some(icon) = self.under(x, y).and_then(|i| self.icon(i)) {
                    self.out(icon, None);
                }
            }
            Event::Up(b, x, y) => {
                if b == Button::Left && self.press.take().is_some() {
                    self.window.release_capture();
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
            Event::Timer(GLIDE_TIMER) => {
                if let Err(e) = self.glide_step() {
                    crate::diag::error("tray", &e.to_string());
                }
            }
            Event::Active(false)
                if self.hold_until.get().is_none() && self.incoming.borrow().is_none() =>
            {
                self.close()
            }
            Event::Key(VK_ESCAPE, _) | Event::Close => self.close(),
            Event::Theme => {
                let _ = self.redraw();
            }
            _ => {}
        }
    }
}
