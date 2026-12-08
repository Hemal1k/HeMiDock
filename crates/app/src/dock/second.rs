//! The docks of the other monitors (`DockAllMonitors`, as `ArrangeDocks` of the original): the same apps as the dock of
//! the main monitor, Start and the buttons, and the clock when there is no top bar; the notification area and the
//! status icons only with `StatusMonitor` 1 (else they stay on the main dock). Everything they do goes through the main
//! dock (its apps, Start, menus, control center and calendar), only placed at this monitor.

use super::tray_drag::{self, Target, TrayDrag};
use super::{Dock, Part, place_of};
use crate::layout::{Extra, Places};
use shell::{AppBar, Edge};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use ui::anchor::Side;
use ui::*;
use windows::Win32::Foundation::{POINT, RECT};
use windows::core::Result;

/// A dragged icon: its entry, its pin (none: a running app), where it was pressed (along the dock), moved yet.
type PinDrag = (usize, Option<usize>, f32, bool);

pub struct SecondDock {
    window: Rc<Window>,
    bar: AppBar,
    dock: Weak<Dock>,
    /// A point in the middle of its monitor.
    pub at: POINT,
    layer: RefCell<Option<Layer>>,
    places: RefCell<Option<Places>>,
    hot: Cell<Option<Part>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<Part>,
    pressed: Cell<Option<Part>>,
    /// An app is full screen on this monitor: the dock is away.
    full_screen: RefCell<shell::fullscreen::FullScreen>,
    away_full: Cell<bool>,
    /// Auto-hide: away, and how long the mouse has been away from it (ms).
    away_hidden: Cell<bool>,
    mouse_away: Cell<u32>,
    /// The mouse over the dock (points), and whether the icons grow under it: from an icon until it leaves the dock.
    mouse: Cell<Option<(f32, f32)>>,
    magnifying: Cell<bool>,
    /// The icons read again at the size of this monitor, when its scale is bigger than that of the main one.
    icons: RefCell<super::IconsAt>,
    icons_px: Cell<u32>,
    /// An icon pressed and maybe dragged (as on the main dock).
    drag: Cell<Option<PinDrag>>,
    /// An icon of the notification area pressed and maybe dragged (with `StatusMonitor` 1).
    tray_drag: Cell<Option<TrayDrag>>,
}

/// After a while over an app with windows: its previews (as on the main dock).
const PREVIEW: usize = 1;
/// The mouse went away from the app: the previews go unless the mouse is in them.
const HIDE: usize = 2;
/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 3;

impl SecondDock {
    pub fn new(ui: &Rc<Ui>, dock: Weak<Dock>, at: POINT) -> Result<Rc<SecondDock>> {
        let window = Window::new(ui, &logic::brand::named("second dock"), WindowKind::Bar)?;
        let me = Rc::new(SecondDock {
            bar: AppBar::new(window.hwnd()),
            window,
            dock,
            at,
            layer: RefCell::default(),
            places: RefCell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            pressed: Cell::default(),
            full_screen: RefCell::default(),
            away_full: Cell::default(),
            away_hidden: Cell::default(),
            mouse_away: Cell::default(),
            mouse: Cell::default(),
            magnifying: Cell::default(),
            icons: RefCell::default(),
            icons_px: Cell::default(),
            drag: Cell::default(),
            tray_drag: Cell::default(),
        });
        let weak: Weak<dyn Handler> = Rc::downgrade(&me) as Weak<SecondDock>;
        me.window.set_handler(weak);
        me.build()?;
        me.window.show();
        Ok(me)
    }

    /// Explorer started again: it knows nothing about the strip.
    pub fn forget(&self) {
        self.bar.forget();
    }

    /// The icons are read again (a minute after the start).
    pub fn forget_icons(&self) {
        self.icons.borrow_mut().clear();
    }

    /// Away while an app is full screen on its monitor (not while a popup of the dock is open), as the main dock.
    pub fn check_full_screen(&self, popup: bool) -> Result<()> {
        let mut check = self.full_screen.borrow_mut();
        if popup {
            check.forget();
        }
        // SAFETY: a plain call.
        let monitor = unsafe {
            windows::Win32::Graphics::Gdi::MonitorFromWindow(
                self.window.hwnd(),
                windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST,
            )
        };
        let (bounds, _) = monitor_bounds(Some(self.at));
        let full = !popup && check.check(monitor, bounds);
        drop(check);
        self.away_full.set(full);
        self.apply_visible()
    }

    /// Shown unless an app is full screen or auto-hide took it away.
    fn apply_visible(&self) -> Result<()> {
        let show = !self.away_full.get() && !self.away_hidden.get();
        if show == self.window.visible() {
            return Ok(());
        }
        if show {
            self.window.show();
            self.redraw()
        } else {
            self.hot.set(None);
            self.window.hide();
            Ok(())
        }
    }

    /// Auto-hide, as the main dock: away after the delay without the mouse (with dodge only while a window covers
    /// it), back when the mouse is at the edge of its monitor; `busy`: a popup of the dock is open. Every 150 ms.
    pub fn auto_hide(&self, busy: bool, step: u32) -> Result<()> {
        let Some(d) = self.dock() else {
            return Ok(());
        };
        let s = d.look().settings.clone();
        let mut c = POINT::default();
        // SAFETY: a local struct.
        if !s.auto_hide
            || unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut c) }.is_err()
        {
            return Ok(());
        }
        let (screen, _) = monitor_bounds(Some(self.at));
        let b = self.window.bounds();
        let at_edge = match s.dock_position {
            1 => c.x <= screen.left + 1 && c.y >= b.top && c.y < b.bottom,
            2 => c.x >= screen.right - 2 && c.y >= b.top && c.y < b.bottom,
            3 => c.y <= screen.top + 1 && c.x >= b.left && c.x < b.right,
            _ => c.y >= screen.bottom - 2 && c.x >= b.left && c.x < b.right,
        };
        let stays = busy || s.auto_hide_dodge && !self.covered();
        if self.away_hidden.get() {
            if at_edge || stays {
                self.away_hidden.set(false);
                self.mouse_away.set(0);
                return self.apply_visible();
            }
            return Ok(());
        }
        let over = c.x >= b.left && c.x < b.right && c.y >= b.top && c.y < b.bottom;
        if over || stays {
            self.mouse_away.set(0);
            return Ok(());
        }
        let away = self.mouse_away.get() + step;
        self.mouse_away.set(away);
        if (away as f64) < s.auto_hide_delay * 1000.0 {
            return Ok(());
        }
        self.away_hidden.set(true);
        self.apply_visible()
    }

    /// The window in front lies over this dock.
    fn covered(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowRect, IsIconic,
        };
        // SAFETY: plain calls on a window that may be gone: they fail then.
        unsafe {
            let front = GetForegroundWindow();
            let mut r = RECT::default();
            if front.is_invalid()
                || shell::fullscreen::is_shell_or_own(front)
                || IsIconic(front).as_bool()
                || GetWindowRect(front, &mut r).is_err()
            {
                return false;
            }
            let b = self.window.bounds();
            r.left < b.right && r.right > b.left && r.top < b.bottom && r.bottom > b.top
        }
    }

    fn dock(&self) -> Option<Rc<Dock>> {
        self.dock.upgrade()
    }

    /// Placed at the edge of its monitor as the main dock is at its own, and drawn again.
    pub fn build(&self) -> Result<()> {
        let Some(d) = self.dock() else {
            return Ok(());
        };
        let look = d.look();
        let s = &look.settings;
        let (screen, scale) = monitor_bounds(Some(self.at));
        let ui = self.window.ui();
        // the notification area, the status icons, the language, the texts and the desktops only with "Status icons
        // and clock" on every dock (`StatusMonitor` 1); else they stay on the main dock
        let width = (screen.right - screen.left) as f32 / scale;
        let places = if s.status_monitor == 1 {
            let items = d.items();
            look.places(
                ui.gfx(),
                items.pinned.len(),
                d.arrow_shown(!items.hidden.is_empty())
                    || self.tray_drag.get().is_some_and(|t| t.moving),
                &d.signs.borrow(),
                d.texts_width(),
                d.desks_shown(),
                width,
            )
        } else {
            look.places(ui.gfx(), 0, false, &Default::default(), [0.0; 6], 0, width)
        };
        let px = |points: f32| (points * scale).round() as i32;
        let (pw, ph) = places.size();
        let (w, h) = (px(pw), px(ph));
        let side = places.vertical;
        let full = s.dock_full != 0 && !side;
        let gap = if full { 0 } else { px(s.bottom_margin as f32) };
        // the corners as set (points) and the outline, drawn by the dock; the shadow ("Shadow"; never drawn by the
        // original) is the small one of Windows, and none when switched off
        let radius = if full { 0.0 } else { s.rounding as f32 };
        let _ = self
            .window
            .set_shape(radius, s.dock_shadow > 0.0, s.dock_outline);
        let position = s.dock_position;
        let edge = Edge::from_setting(position);
        // auto-hide: the strip is not kept
        let area = if s.auto_hide {
            self.bar.release();
            screen
        } else {
            self.bar
                .reserve(if side { w } else { h } + gap, edge, screen)
        };
        let h = if side {
            h.min(area.bottom - area.top)
        } else {
            h
        };
        let middle = area.top + (area.bottom - area.top - h) / 2;
        let (left, y) = match (full, position == 3) {
            _ if position == 1 => (area.left + gap, middle),
            _ if position == 2 => (area.right - gap - w, middle),
            (true, false) => (screen.left, screen.bottom - h),
            (true, true) => (screen.left, screen.top),
            (false, false) => (
                area.left + (area.right - area.left - w) / 2,
                area.bottom - gap - h,
            ),
            (false, true) => (area.left + (area.right - area.left - w) / 2, area.top + gap),
        };
        self.window.place(RECT {
            left,
            top: y,
            right: left + w,
            bottom: y + h,
        });
        if !s.auto_hide && self.away_hidden.replace(false) {
            self.apply_visible()?;
        }
        self.window.clear()?;
        let layer = Layer::new(ui, pw, ph, scale)?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        *self.places.borrow_mut() = Some(places);
        self.redraw()
    }

    /// Drawn again with the apps and the clock of now (the places stay).
    pub fn redraw(&self) -> Result<()> {
        let Some(d) = self.dock() else {
            return Ok(());
        };
        let look = d.look();
        // other apps: the places change
        let count = self.places.borrow().as_ref().map(|p| p.apps.len());
        if count.is_some_and(|n| n != look.entries.len()) {
            return self.build();
        }
        let places = self.places.borrow();
        let Some(places) = places.as_ref() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let c = ui.palette();
        let bin = d.bin.borrow().1.clone();
        let starting: HashMap<_, _> = d.starting.borrow().clone();
        let layer = self.layer.borrow();
        let Some(layer) = layer.as_ref() else {
            return Ok(());
        };
        // sharp on a monitor with a bigger scale: its own icons
        let (_, scale) = monitor_bounds(Some(self.at));
        let px = (look.sizes.icon * look.sizes.magnification * scale).round() as u32;
        let own = (px > look.icon_px).then(|| {
            if self.icons_px.replace(px) != px {
                self.icons.borrow_mut().clear();
            }
            look.icons_at(px, &mut self.icons.borrow_mut())
        });
        self.fade.set_speed(ui.speed());
        self.fade.follow(self.hot.get());
        layer.draw(ui, |p| {
            let hover = self.fade.hover();
            for (h, _) in hover.parts() {
                if let Some(r) = place_of(places, h) {
                    hover.fill(p, h, r, 6.0, c.hover);
                }
            }
            if let Some(r) = places.start {
                p.at(r.x, r.y, |p| look.start(p, &c));
            }
            for (extra, r) in &places.buttons {
                look.extra(p, *extra, *r, bin.as_deref(), &c);
            }
            if let Some(r) = places.start_line {
                p.fill(r, 0.0, c.divider);
            }
            if let Some(r) = places.desktop {
                look.desktop(p, r, &c);
            }
            look.attention(p, places);
            // the icons grow under the mouse, as on the main dock
            let along = self
                .mouse
                .get()
                .filter(|_| self.magnifying.get())
                .map(|(x, y)| if places.vertical { y } else { x });
            let zoom =
                |r: &Rect| along.map_or(1.0, |a| look.sizes.magnified(a - places.middle(*r)));
            let dragged = self.drag.get().filter(|d| d.3);
            for (i, r) in places.apps.iter().enumerate() {
                // the dragged pin follows the mouse, a line shows where it goes
                if let (Some((entry, pin, _, _)), Some((mx, my))) = (dragged, self.mouse.get())
                    && entry == i
                {
                    let along = if places.vertical { my } else { mx };
                    let lying = places.lying(&places.apps);
                    let l = lying[i];
                    let at = (along - l.w / 2.0).clamp(0.0, places.width - l.w);
                    let moved = if places.vertical {
                        Rect::new(r.x, at, r.w, r.h)
                    } else {
                        Rect::new(at, r.y, r.w, r.h)
                    };
                    p.at(moved.x, moved.y, |p| match &own {
                        Some(icons) => look.app_with(p, i, r.w, r.h, &c, icons[i].as_ref()),
                        None => look.app(p, i, r.w, r.h, &c),
                    });
                    let target = match pin {
                        Some(pin) => crate::apps::drop_place(&look.entries, &lying, pin, along),
                        None => crate::apps::running_place(&look.entries, &lying, along),
                    };
                    if let Some((_, line)) = target {
                        let mark = if places.vertical {
                            Rect::new(l.y, line - 1.0, look.sizes.slot, 2.0)
                        } else {
                            Rect::new(line - 1.0, l.y, 2.0, look.sizes.slot)
                        };
                        p.fill(mark, 1.0, c.accent);
                    }
                    continue;
                }
                p.zoomed(zoom(r), r.x + r.w / 2.0, r.y + r.h / 2.0, |p| {
                    p.at(r.x, r.y, |p| match &own {
                        Some(icons) => look.app_with(p, i, r.w, r.h, &c, icons[i].as_ref()),
                        None => look.app(p, i, r.w, r.h, &c),
                    });
                });
            }
            look.marks(p, places, &starting, &c);
            if let Some(r) = places.clock {
                look.clock(p, r, &c);
            }
            self.paint_status(p, &d, places, &c);
        })?;
        // the highlight still changing: drawn again in a moment
        if self.fade.running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        Ok(())
    }

    /// The notification area, the status icons, the language, the removable drives, the texts and the desktops (only
    /// with `StatusMonitor` 1: else they have no places here), drawn as on the main dock.
    fn paint_status(&self, p: &Painter, d: &Dock, places: &Places, c: &Palette) {
        let hot = self.fade.hover();
        let look = d.look();
        if !places.tray.is_empty() || places.arrow.is_some() {
            let items = d.items();
            let size = look.sizes.tray_icon;
            let dragged = self.tray_drag.get().filter(|t| t.moving);
            for (i, (r, item)) in places.tray.iter().zip(&items.pinned).enumerate() {
                if dragged.is_some_and(|t| t.icon == i) {
                    continue;
                }
                item.paint(p, *r, size, hot.level(Part::Tray(i)), c);
            }
            // the dragged icon at the mouse, a line where it goes
            if let (Some(t), Some((mx, my))) = (dragged, self.mouse.get())
                && let (Some(item), Some(cell)) =
                    (items.pinned.get(t.icon), places.tray.get(t.icon))
            {
                let along = if places.vertical { my } else { mx };
                let side = size + 10.0;
                let ghost = if places.vertical {
                    Rect::new(
                        cell.x + (cell.w - side) / 2.0,
                        along - side / 2.0,
                        side,
                        side,
                    )
                } else {
                    Rect::new(
                        along - side / 2.0,
                        cell.y + (cell.h - side) / 2.0,
                        side,
                        side,
                    )
                };
                p.at(ghost.x, ghost.y, |p| {
                    item.paint(p, Rect::new(0.0, 0.0, side, side), size, 0.0, c);
                });
                let icons = places.lying(&places.tray);
                let line = match tray_drag::target(places, &items, along, &item.icon) {
                    Some(Target::Before(Some(b))) => items
                        .pinned
                        .iter()
                        .zip(&icons)
                        .find(|(i, _)| i.icon.identifier() == b.identifier())
                        .map(|(_, r)| (r.x - 1.0, r.y, r.h)),
                    Some(Target::Before(None)) => icons.last().map(|r| (r.x + r.w, r.y, r.h)),
                    _ => None,
                };
                if let Some((x, y, h)) = line {
                    let mark = if places.vertical {
                        Rect::new(y, x, h, 2.0)
                    } else {
                        Rect::new(x, y, 2.0, h)
                    };
                    p.fill(mark, 1.0, c.accent);
                }
            }
            if let Some(r) = places.arrow {
                crate::tray::paint_arrow(p, r, look.settings.dock_position, c.text);
            }
        }
        if let Some(r) = places.status {
            p.at(r.x, r.y, |p| {
                d.signs
                    .borrow()
                    .paint(p, p.gfx, Rect::new(0.0, 0.0, r.w, r.h), c);
            });
        }
        if let (Some(r), Some(lang)) = (places.lang, &*d.language.borrow()) {
            p.at(r.x, r.y, |p| {
                lang.paint(p, &look.settings, Rect::new(0.0, 0.0, r.w, r.h), c);
            });
        }
        if let Some(r) = places.usb {
            p.glyph(super::usb::GLYPH, r, 15.0, c.text);
        }
        for (r, text) in [
            (places.monitor, d.monitor_text.borrow().clone()),
            (places.keys, d.keys_text.borrow().clone()),
        ] {
            if let Some(r) = r {
                p.text(&text, r, super::SMALL_TEXT, c.text);
            }
        }
        if !places.desks.is_empty() {
            let desk = hot.map(|h| match h {
                Part::Desk(i) => Some(i),
                _ => None,
            });
            crate::status::paint_desks(p, &places.desks, &d.desks.borrow(), desk, c);
        }
    }

    /// A point of the window along the dock (down in a side dock).
    fn along(&self, x: f32, y: f32) -> f32 {
        let vertical = self.places.borrow().as_ref().is_some_and(|p| p.vertical);
        if vertical { y } else { x }
    }

    fn under(&self, x: f32, y: f32) -> Option<Part> {
        let places = self.places.borrow();
        let p = places.as_ref()?;
        let parts = p
            .start
            .map(|r| (Part::Start, r))
            .into_iter()
            .chain(p.buttons.iter().map(|(e, r)| (Part::Extra(*e), *r)))
            .chain(p.apps.iter().enumerate().map(|(i, r)| (Part::App(i), *r)))
            .chain(p.clock.map(|r| (Part::Clock, r)))
            .chain(p.desktop.map(|r| (Part::Desktop, r)))
            // with the status icons on every dock
            .chain(p.tray.iter().enumerate().map(|(i, r)| (Part::Tray(i), *r)))
            .chain(p.arrow.map(|r| (Part::Arrow, r)))
            .chain(p.status.map(|r| (Part::Status, r)))
            .chain(p.lang.map(|r| (Part::Lang, r)))
            .chain(p.usb.map(|r| (Part::Usb, r)))
            .chain(p.desks.iter().enumerate().map(|(i, r)| (Part::Desk(i), *r)));
        parts
            .into_iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(part, _)| part)
    }

    /// The point a popup opens from, at the middle of `r` on the inner side of this dock.
    fn above(&self, d: &Dock, r: Rect) -> POINT {
        // the popups learn the side from the main dock (the same edge)
        let _ = d.above(0.0);
        let places = self.places.borrow();
        let x = places.as_ref().map_or(r.x + r.w / 2.0, |p| p.middle(r));
        let (b, scale) = (self.window.bounds(), self.window.scale());
        let (away, along) = ((8.0 * scale) as i32, (x * scale) as i32);
        match Side::of_edge(d.look().settings.dock_position) {
            Side::Above => POINT {
                x: b.left + along,
                y: b.top - away,
            },
            Side::Below => POINT {
                x: b.left + along,
                y: b.bottom + away,
            },
            Side::Right => POINT {
                x: b.right + away,
                y: b.top + along,
            },
            Side::Left => POINT {
                x: b.left - away,
                y: b.top + along,
            },
        }
    }

    /// The name of the app under the mouse (with the number of its windows), or after a while its previews, as on the
    /// main dock.
    fn tip(&self, hot: Option<Part>) {
        let Some(d) = self.dock() else {
            return;
        };
        d.tip.hide();
        self.window.stop_timer(PREVIEW);
        let shown = d.preview.shown().is_some();
        if shown {
            self.window.timer(HIDE, 250);
        }
        // the notification area and the status icons (`StatusMonitor` 1): the same tips as on the main dock
        let place = hot.and_then(|h| self.places.borrow().as_ref().and_then(|p| place_of(p, h)));
        let text = match (hot, place) {
            (Some(Part::Tray(i)), Some(_)) => d.items().pinned.get(i).map(|p| p.icon.title.clone()),
            (Some(Part::Status), Some(_)) => Some(crate::status::explain(&d.watch.last())),
            (Some(Part::Lang), Some(_)) => d.language.borrow().as_ref().map(|l| l.name.clone()),
            (Some(Part::Desk(i)), Some(_)) => Some(crate::status::desk_tip(&d.desks.borrow(), i)),
            _ => None,
        };
        if let (Some(text), Some(r)) = (text, place) {
            d.tip.show(&text, self.above(&d, r));
            return;
        }
        let Some(Part::App(i)) = hot else {
            return;
        };
        let look = d.look();
        let r = self
            .places
            .borrow()
            .as_ref()
            .and_then(|p| p.apps.get(i).copied());
        if let Some(e) = look.entries.get(i)
            && look.settings.show_previews
            && !e.windows.is_empty()
        {
            // from one preview to the next at once
            self.window.timer(PREVIEW, if shown { 120 } else { 600 });
            return;
        }
        if let (Some(e), Some(r), true) = (look.entries.get(i), r, look.settings.show_app_names) {
            let text = match e.windows.len() {
                0 | 1 => e.name.clone(),
                n => format!("{} ({n})", e.name),
            };
            d.tip.show(&text, self.above(&d, r));
        }
    }

    fn click(&self, d: &Dock, button: Button, part: Part) -> Result<()> {
        let Some(r) = self
            .places
            .borrow()
            .as_ref()
            .and_then(|p| place_of(p, part))
        else {
            return Ok(());
        };
        let at = self.above(d, r);
        let look = d.look();
        match (button, part) {
            (Button::Middle, Part::App(i)) => d.start_app(i, true),
            (Button::Right, Part::App(i)) => d.menu.open(d.app_menu(i), at),
            // as on the main dock: the status icons open the control center, the language its menu, the clock the
            // menu of the clock of Windows
            (Button::Right, Part::Status) => d.control.toggle(at, &look.settings),
            (Button::Right, Part::Lang) => d.menu.open(d.language_menu(), at),
            (Button::Right, Part::Clock) => d.menu.open(crate::dock::clock_menu(), at),
            (Button::Right, _) => d.menu.open(d.edit_items(), at),
            (Button::Left, Part::Start) => d.start.toggle(at, &look.settings),
            (Button::Left, Part::Extra(Extra::Search)) => d.start.toggle(at, &look.settings),
            // the notification area and the status icons of every dock (`StatusMonitor` 1): what the main dock does,
            // opened at this one
            (_, Part::Tray(i)) => {
                let icon = d.items().pinned.get(i).map(|p| p.icon.clone());
                // Ctrl + click: under the arrow, as on the main dock
                if button == Button::Left
                    && tray_drag::ctrl()
                    && let Some(icon) = &icon
                {
                    return d.keep_tray_icon(icon, None, false);
                }
                if let (Some(t), Some(icon)) = (d.tray(), icon) {
                    let place = self.window.to_screen(r);
                    self.window.activate();
                    t.clicks.down(&icon, button);
                    t.clicks.up(&t.tray, &icon, button, place);
                }
                Ok(())
            }
            (Button::Left, Part::Arrow) => d.tray().map_or(Ok(()), |t| {
                t.overflow
                    .toggle(d.items().hidden.clone(), look.sizes.tray_icon, at)
            }),
            (Button::Left, Part::Status) => d.control.toggle(at, &look.settings),
            (Button::Left, Part::Lang | Part::Usb) if d.menu_was_closed() => Ok(()),
            (Button::Left, Part::Lang) => d.menu.open(d.language_menu(), at),
            (Button::Left, Part::Usb) => d.menu.open(d.drives_menu(), at),
            (Button::Left, Part::Desk(i)) => {
                crate::status::desk_click(&d.desks.borrow(), i, false);
                Ok(())
            }
            (Button::Left, Part::Clock) => {
                d.calendar.toggle(at, &look.settings)?;
                if d.calendar.shown() {
                    d.mark_seen()?;
                }
                Ok(())
            }
            (Button::Left, Part::App(i)) => match look.entries[i].windows.as_slice() {
                [] => d.start_app(i, false),
                [one] => {
                    one.activate();
                    Ok(())
                }
                // the previews open at the main dock: here the list of windows
                all => {
                    let items = all.iter().map(|w| super::window_item(&look.entries[i], w));
                    d.menu.open(items.collect(), at)
                }
            },
            // the others do the same anywhere (Show desktop, Task view, the Recycle Bin, Downloads)
            (Button::Left, part) => d.click(part),
            _ => Ok(()),
        }
    }

    /// The previews of an app, at this dock.
    fn show_preview(&self, d: &Dock, i: usize) -> Result<()> {
        let r = self
            .places
            .borrow()
            .as_ref()
            .and_then(|p| p.apps.get(i).copied());
        let look = d.look();
        let (Some(r), Some(e)) = (r, look.entries.get(i)) else {
            return Ok(());
        };
        d.tip.hide();
        self.window.stop_timer(HIDE);
        d.preview.show(e, look.icons[i].clone(), self.above(d, r))
    }

    fn handle(&self, e: Event) -> Result<()> {
        match e {
            Event::Move(x, y) if self.drag.get().is_some() => {
                self.mouse.set(Some((x, y)));
                if let Some((entry, pin, from, moving)) = self.drag.get() {
                    let along = self.along(x, y);
                    if !moving && (along - from).abs() >= super::DRAG_START {
                        self.drag.set(Some((entry, pin, from, true)));
                        self.tip(None);
                        self.magnifying.set(false);
                        if let Some(d) = self.dock() {
                            d.preview.hide();
                        }
                    }
                    if self.drag.get().is_some_and(|d| d.3) {
                        self.redraw()?;
                    }
                }
            }
            Event::Move(x, y) if self.tray_drag.get().is_some() => {
                self.mouse.set(Some((x, y)));
                if let Some(mut t) = self.tray_drag.get() {
                    if !t.moving && (self.along(x, y) - t.from).abs() >= super::DRAG_START {
                        t.moving = true;
                        self.tray_drag.set(Some(t));
                        self.tip(None);
                        // the arrow comes, the places move
                        self.build()?;
                    }
                    if t.moving {
                        self.redraw()?;
                    }
                }
            }
            Event::Leave if self.drag.get().is_some() || self.tray_drag.get().is_some() => {}
            Event::Move(x, y) => {
                let hot = self.under(x, y);
                self.mouse.set(Some((x, y)));
                let icon = matches!(hot, Some(Part::App(_) | Part::Start | Part::Extra(_)));
                let was = self.magnifying.replace(icon || self.magnifying.get());
                let changed = self.hot.replace(hot) != hot;
                if changed {
                    self.tip(hot);
                }
                if changed || was || self.magnifying.get() {
                    self.redraw()?;
                }
            }
            Event::Leave => {
                self.pressed.set(None);
                self.mouse.set(None);
                self.magnifying.set(false);
                if self.hot.take().is_some() {
                    self.tip(None);
                }
                self.redraw()?;
            }
            Event::Timer(FADE_TIMER) => self.redraw()?,
            Event::Timer(PREVIEW) => {
                self.window.stop_timer(PREVIEW);
                if let (Some(Part::App(i)), Some(d)) = (self.hot.get(), self.dock()) {
                    self.show_preview(&d, i)?;
                }
            }
            Event::Timer(HIDE) => {
                let Some(d) = self.dock() else {
                    return Ok(());
                };
                let look = d.look();
                let of_icon = match self.hot.get() {
                    Some(Part::App(i)) => look.entries.get(i).map(|e| e.key().to_string()),
                    _ => None,
                };
                if !d.preview.hovered() && (of_icon.is_none() || of_icon != d.preview.shown()) {
                    self.window.stop_timer(HIDE);
                    d.preview.hide();
                }
            }
            Event::Down(b, x, y) => {
                self.tip(None);
                let part = self.under(x, y);
                self.pressed.set(part);
                // the pop-ups close, as on the main dock
                if let Some(d) = self.dock() {
                    d.dismiss_popups(b, part);
                }
                // a pin, or a running app that is not pinned, can be dragged to another place, as on the main dock
                if let (Button::Left, Some(Part::App(i)), Some(d)) = (b, part, self.dock())
                    && let Some(pin) = d.look().entries.get(i).and_then(|e| {
                        let running = e.kind == crate::apps::Kind::App
                            && !e.windows.is_empty()
                            && e.program.is_some();
                        (e.pin.is_some() || running).then_some(e.pin)
                    })
                {
                    self.drag.set(Some((i, pin, self.along(x, y), false)));
                    self.window.capture();
                }
                if let (Button::Left, Some(Part::Tray(i))) = (b, part)
                    && !tray_drag::ctrl()
                {
                    self.tray_drag.set(Some(TrayDrag {
                        icon: i,
                        from: self.along(x, y),
                        moving: false,
                    }));
                    self.window.capture();
                }
            }
            Event::Up(_, x, y) if self.drag.get().is_some_and(|d| d.3) => {
                let Some((entry, pin, _, _)) = self.drag.take() else {
                    return Ok(());
                };
                self.window.release_capture();
                self.pressed.set(None);
                let along = self.along(x, y);
                let on_bin = self.under(x, y) == Some(Part::Extra(Extra::Bin));
                if let Some(d) = self.dock() {
                    let look = d.look();
                    let place = self.places.borrow().as_ref().and_then(|p| {
                        let lying = p.lying(&p.apps);
                        match pin {
                            Some(pin) => crate::apps::drop_place(&look.entries, &lying, pin, along),
                            None => crate::apps::running_place(&look.entries, &lying, along),
                        }
                    });
                    match (pin, place) {
                        // onto the Recycle Bin: unpinned
                        (Some(pin), _) if on_bin => {
                            let known = d.pins.borrow().get(pin).cloned();
                            d.change_pins(|pins| {
                                if pins.get(pin) == known.as_ref() {
                                    pins.remove(pin);
                                }
                            })?;
                        }
                        (Some(pin), Some((to, _))) if to != pin => d.change_pins(|pins| {
                            let moved = pins.remove(pin);
                            pins.insert(to.min(pins.len()), moved);
                        })?,
                        // among the running apps that are not pinned, for this run
                        (None, Some((to, _))) => {
                            let shown: Vec<String> = look
                                .entries
                                .iter()
                                .filter(|e| e.pin.is_none() && e.kind == crate::apps::Kind::App)
                                .filter_map(|e| e.program.clone())
                                .collect();
                            if let Some(program) =
                                look.entries.get(entry).and_then(|e| e.program.clone())
                            {
                                *d.running_order.borrow_mut() =
                                    crate::apps::moved_running(&shown, &program, to);
                                d.update_apps()?;
                            }
                        }
                        _ => {}
                    }
                    drop(look);
                    // all docks drawn again with the new order (or the pin back in its place)
                    d.build()?;
                }
                self.build()?;
            }
            Event::Up(_, x, y) if self.tray_drag.get().is_some_and(|t| t.moving) => {
                let Some(t) = self.tray_drag.take() else {
                    return Ok(());
                };
                self.window.release_capture();
                self.pressed.set(None);
                let along = self.along(x, y);
                let over_arrow = self.under(x, y) == Some(Part::Arrow);
                if let Some(d) = self.dock() {
                    let items = d.items();
                    if let Some(icon) = items.pinned.get(t.icon).map(|i| i.icon.clone()) {
                        let target = if over_arrow {
                            Some(Target::Arrow)
                        } else {
                            self.places
                                .borrow()
                                .as_ref()
                                .and_then(|p| tray_drag::target(p, &items, along, &icon))
                        };
                        d.tray_dropped(&icon, target)?;
                    }
                }
                // the arrow goes again when nothing is hidden
                self.build()?;
            }
            Event::Up(button, x, y) => {
                if self.drag.take().is_some() | self.tray_drag.take().is_some() {
                    self.window.release_capture();
                }
                let part = self.under(x, y);
                if self.pressed.take() == part
                    && let (Some(part), Some(d)) = (part, self.dock())
                {
                    self.click(&d, button, part)?;
                }
            }
            Event::Scale | Event::Theme => self.build()?,
            _ => {}
        }
        Ok(())
    }
}

impl Handler for SecondDock {
    fn event(&self, e: Event) {
        if let Err(err) = self.handle(e) {
            crate::diag::error("second dock", &err.to_string());
        }
    }
}
