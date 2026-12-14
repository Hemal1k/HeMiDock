//! The icons of the notification area moved by the user: dragged to another place among
//! the icons, into the arrow (hidden), out of the window of the hidden icons back into the dock, or switched with
//! Ctrl + click. The order is kept in `tray.json` (written only into the test copy).

use super::{Dock, Part};
use shell::tray::TrayIcon;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows::core::Result;

/// An icon of the area pressed in the dock: which, where along the dock (and on the screen), and whether it moves
/// already.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TrayDrag {
    pub icon: usize,
    pub from: f32,
    pub at: POINT,
    pub moving: bool,
}

/// Where a dragged icon goes.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    /// Under the arrow: hidden.
    Arrow,
    /// Among the icons of the area: before this one, or at the end.
    Before(Option<TrayIcon>),
}

/// The mouse moves this far along the dock before a tray icon is dragged (more than an app: the dock grows by the arrow,
/// a click that slipped a little must not do that).
pub(super) const TRAY_DRAG_START: f32 = 12.0;
/// The mouse moves this far (points, any way) before an icon of the main dock is dragged.
const TRAY_DRAG_MOVE: f32 = 6.0;
/// An icon held this long on the arrow opens the window of the hidden icons, as in Windows (ms).
pub(super) const ARROW_OPEN_MS: u32 = 400;

pub(crate) fn ctrl() -> bool {
    // SAFETY: a plain call.
    unsafe { GetKeyState(VK_CONTROL.0.into()) < 0 }
}

/// The new list of kept icons: `icon` taken out and put before `before` (or at the end), or only taken out.
pub(crate) fn moved_pins(
    pins: &[String],
    icon: &TrayIcon,
    before: Option<&TrayIcon>,
    keep: bool,
) -> Vec<String> {
    let mut list: Vec<String> = pins.iter().filter(|p| !icon.matches(p)).cloned().collect();
    if keep {
        let at = before
            .and_then(|b| list.iter().position(|p| b.matches(p)))
            .unwrap_or(list.len());
        list.insert(at, icon.identifier());
    }
    list
}

impl Dock {
    /// The arrow is shown: there are hidden icons, or an icon is being dragged (it can be put under it; the dock glides
    /// to its new length).
    pub(super) fn arrow_shown(&self, hidden: bool) -> bool {
        hidden || self.tray_drag.get().is_some_and(|d| d.moving)
    }

    /// The places of the tray icons: one more while an icon from the window of the hidden icons is held over them.
    pub(super) fn tray_count(&self, pinned: usize) -> usize {
        pinned + usize::from(self.tray_incoming.get())
    }

    /// A dragged tray icon let go here goes under the arrow: over the arrow only. Let go away from the dock it goes back
    /// to its place, as on the taskbar of Windows (it was hidden there before: easy to do by mistake).
    pub(super) fn hides_tray_icon(&self, x: f32, y: f32) -> bool {
        self.under(x, y) == Some(Part::Arrow)
    }

    /// Where an icon goes when let go at `along` (points along the dock); `over_arrow` = the mouse is on the arrow.
    fn tray_target(&self, along: f32, over_arrow: bool, dragged: &TrayIcon) -> Option<Target> {
        if over_arrow {
            return Some(Target::Arrow);
        }
        let l = self.layers()?;
        target(&l.places, &self.items(), along, dragged)
    }

    /// A dragged icon let go (on this dock or another one): under the arrow, or kept at its new place.
    pub(super) fn tray_dropped(&self, icon: &TrayIcon, target: Option<Target>) -> Result<()> {
        match target {
            Some(Target::Arrow) => self.keep_tray_icon(icon, None, false),
            Some(Target::Before(before)) => self.keep_tray_icon(icon, before.as_ref(), true),
            None => Ok(()),
        }
    }
}

/// Where an icon dragged along a dock with these places goes, at `along` (not over the arrow).
pub(super) fn target(
    p: &crate::layout::Places,
    items: &crate::tray::Items,
    along: f32,
    dragged: &TrayIcon,
) -> Option<Target> {
    let icons = p.lying(&p.tray);
    // the area with some room around it
    let arrow = p.arrow.map(|a| p.lying(&[a])[0]);
    let first = icons.first().copied().or(arrow)?;
    let last = icons.last().copied().unwrap_or(first);
    if along < first.x - 30.0 || along > last.x + last.w + 30.0 {
        return None;
    }
    let before = items
        .pinned
        .iter()
        .zip(&icons)
        .filter(|(i, _)| i.icon.identifier() != dragged.identifier())
        .find(|(_, r)| r.x + r.w / 2.0 > along)
        .map(|(i, _)| i.icon.clone());
    Some(Target::Before(before))
}

impl Dock {
    /// The pressed icon goes with the mouse (the picture of the window of the hidden icons, as the drag image of
    /// Windows), the other icons glide aside where it goes; over the arrow, off the dock or over the window of the
    /// hidden icons they close up (it goes under the arrow). Held on the arrow it opens that window.
    pub(super) fn tray_drag_to(&self, x: f32, y: f32) -> Result<bool> {
        let Some(mut d) = self.tray_drag.get() else {
            return Ok(false);
        };
        let at = crate::tray::cursor();
        if !d.moving {
            // a click that moves a little stays a click
            let moved = (at.x - d.at.x).abs().max((at.y - d.at.y).abs()) as f32;
            if moved / self.window.scale() < TRAY_DRAG_MOVE {
                return Ok(true);
            }
            d.moving = true;
            self.tray_drag.set(Some(d));
            // the arrow may come right under the mouse: it opens the window only when the mouse comes onto it
            self.tray_arrow_left.set(false);
            self.tip.hide();
            self.tray_shift.borrow_mut().clear();
            // the arrow comes (the dock glides longer), the icon leaves its place
            self.build()?;
        }
        let (Some(t), Some((icon, _))) = (self.tray(), self.tray_icon(d.icon)) else {
            return Ok(true);
        };
        let Some(l) = self.layers() else {
            return Ok(true);
        };
        let on_arrow = self.under(x, y) == Some(Part::Arrow);
        if !on_arrow {
            self.tray_arrow_left.set(true);
        }
        if on_arrow && self.tray_arrow_left.get() && !t.overflow.receiving() {
            if !self.tray_arrow_wait.replace(true) {
                self.window.timer(super::TRAY_ARROW, ARROW_OPEN_MS);
            }
        } else if self.tray_arrow_wait.replace(false) {
            self.window.stop_timer(super::TRAY_ARROW);
        }
        let in_window = t.overflow.incoming_at(at)?;
        let hides = in_window || self.hides_tray_icon(x, y);
        let items = self.items();
        if let Some(picture) = items.pinned.get(d.icon).and_then(|i| i.picture()) {
            t.overflow
                .ghost()
                .show(&picture, self.look().sizes.tray_icon, at)?;
        }
        let others: Vec<String> = (items.pinned.iter().enumerate())
            .filter(|(i, _)| *i != d.icon)
            .map(|(_, i)| i.icon.identifier())
            .collect();
        let slot = match self.tray_target(self.along(x, y), hides, &icon) {
            Some(Target::Before(Some(b))) => others
                .iter()
                .position(|o| *o == b.identifier())
                .unwrap_or(others.len()),
            Some(Target::Before(None) | Target::Arrow) => others.len(),
            // away from the area: back to its place
            None => d.icon,
        };
        let lying = l.places.lying(&l.places.tray);
        let goals: Vec<f32> = (0..lying.len())
            .map(|i| crate::apps::drag_shift(&lying, d.icon, slot, i))
            .collect();
        let arrow_changed = self.tray_on_arrow.replace(hides) != hides;
        let gliding = self.tray_shift.borrow().iter().any(|s| s.0 != s.1);
        self.glide_tray_to(goals)?;
        if arrow_changed && !gliding {
            self.draw_tray()?;
        }
        Ok(true)
    }

    /// The icon dragged in the dock was held on the arrow: the window of the hidden icons opens with a free cell for
    /// it.
    pub(super) fn tray_arrow_held(&self) -> Result<()> {
        self.window.stop_timer(super::TRAY_ARROW);
        self.tray_arrow_wait.set(false);
        let Some(d) = self.tray_drag.get().filter(|d| d.moving) else {
            return Ok(());
        };
        let (Some(t), Some(l)) = (self.tray(), self.layers()) else {
            return Ok(());
        };
        let Some(r) = l.places.arrow else {
            return Ok(());
        };
        // still on the arrow
        let on_arrow = self
            .near_dock(crate::tray::cursor(), 0.0)
            .is_some_and(|(x, y)| self.under(x, y) == Some(Part::Arrow));
        let items = self.items();
        let Some(item) = items.pinned.get(d.icon).cloned() else {
            return Ok(());
        };
        if !on_arrow {
            return Ok(());
        }
        let at = self.above(self.mid(r));
        t.overflow
            .open_for(items.hidden.clone(), item, self.look().sizes.tray_icon, at)
    }

    /// The tray icons glide to these shifts along the dock.
    fn glide_tray_to(&self, goals: Vec<f32>) -> Result<()> {
        {
            let mut shift = self.tray_shift.borrow_mut();
            if shift.len() != goals.len() {
                *shift = goals.iter().map(|_| (0.0, 0.0, 0.0)).collect();
            }
            if shift.iter().map(|s| s.1).eq(goals.iter().copied()) {
                return Ok(());
            }
            for (s, g) in shift.iter_mut().zip(goals) {
                s.1 = g;
            }
        }
        if self.window.ui().speed() <= 0.0 {
            for s in self.tray_shift.borrow_mut().iter_mut() {
                s.0 = s.1;
                s.2 = 0.0;
            }
            return self.draw_tray();
        }
        self.window.timer(super::TRAY_GLIDE, ui::fade::FRAME_MS);
        self.tray_glide()
    }

    /// A frame of the glide: each icon pulled to its goal by a spring without bounce, so it starts and stops softly and
    /// a new goal on the way bends its path without a jerk (about `TRAY_GLIDE_MS` in all).
    pub(super) fn tray_glide(&self) -> Result<()> {
        let length = super::TRAY_GLIDE_MS * self.window.ui().speed();
        // a critically damped spring settles in about 4.5 / w
        let w = 4.5 / (length.max(1.0) / 1000.0);
        let dt = ui::fade::FRAME_MS as f32 / 1000.0;
        let done = {
            let mut shift = self.tray_shift.borrow_mut();
            for s in shift.iter_mut() {
                // two half steps keep the spring steady when it is fast
                for _ in 0..2 {
                    let pull = w * w * (s.1 - s.0) - 2.0 * w * s.2;
                    s.2 += pull * dt / 2.0;
                    s.0 += s.2 * dt / 2.0;
                }
                if (s.1 - s.0).abs() < 0.3 && s.2.abs() < 8.0 {
                    s.0 = s.1;
                    s.2 = 0.0;
                }
            }
            shift.iter().all(|s| s.0 == s.1)
        };
        if done {
            self.window.stop_timer(super::TRAY_GLIDE);
        }
        self.draw_tray()
    }

    /// An icon dragged in the window of the hidden icons, now at `at` on the screen (none: let go or given up): over the
    /// tray icons of the dock it gets a place of its own (the dock grows by it) and the others make room where it goes,
    /// as when an icon of the dock is dragged (its picture with the mouse is the one of that window).
    pub(super) fn hidden_icon_over(&self, icon: &TrayIcon, at: Option<POINT>) -> Result<()> {
        let target = at.and_then(|at| self.hidden_target(icon, at));
        let Some((before, _)) = target else {
            if self.tray_incoming.replace(false) {
                self.tray_shift.borrow_mut().clear();
                self.build()?;
            }
            return Ok(());
        };
        if !self.tray_incoming.replace(true) {
            self.tray_shift.borrow_mut().clear();
            self.build()?;
        }
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let items = self.items();
        // its own place is the last one
        let lying = l.places.lying(&l.places.tray);
        let own = items.pinned.len();
        let slot = before
            .and_then(|b| {
                items
                    .pinned
                    .iter()
                    .position(|i| i.icon.identifier() == b.identifier())
            })
            .unwrap_or(own);
        let goals: Vec<f32> = (0..lying.len())
            .map(|i| crate::apps::drag_shift(&lying, own, slot, i))
            .collect();
        self.glide_tray_to(goals)
    }

    /// Where an icon from the window of the hidden icons goes when let go at `at` (a point of the screen): before which
    /// icon (none: at the end), and the mouse along the dock; none away from the tray icons.
    fn hidden_target(&self, icon: &TrayIcon, at: POINT) -> Option<(Option<TrayIcon>, f32)> {
        // once it has its place in the dock it keeps one until the mouse leaves the dock: the dock grows by that place
        // (and moves when centred), so the edge of the area moves under the mouse; without this the place came and
        // went at that edge and the icons jumped (the user, 2026-12-09)
        let held = self.tray_incoming.get();
        let (x, y) = self.near_dock(at, if held { 60.0 } else { 30.0 })?;
        let along = self.along(x, y);
        // over the arrow it goes before the first icon (it is hidden already)
        let first = || self.items().pinned.first().map(|i| i.icon.clone());
        if self.under(x, y) == Some(Part::Arrow) {
            return Some((first(), along));
        }
        match self.tray_target(along, false, icon) {
            Some(Target::Before(before)) => Some((before, along)),
            Some(Target::Arrow) => None,
            // anywhere on the dock: at the nearest end of the area (a drop a little beside it still counts)
            None => {
                // beside the area: the nearest end of it
                let l = self.layers()?;
                let lying = l.places.lying(&l.places.tray);
                let start = lying.first().map_or(0.0, |r| r.x);
                Some((if along < start { first() } else { None }, along))
            }
        }
    }

    /// A point of the screen in the dock or `room` points around it, in points of the dock.
    fn near_dock(&self, at: POINT, room: f32) -> Option<(f32, f32)> {
        let mut r = RECT::default();
        // SAFETY: the window of the dock.
        unsafe { GetWindowRect(self.window.hwnd(), &mut r).ok()? };
        let room = (room * self.window.scale()) as i32;
        let near = at.x >= r.left - room
            && at.x < r.right + room
            && at.y >= r.top - room
            && at.y < r.bottom + room;
        let scale = self.window.scale();
        near.then(|| {
            (
                (at.x - r.left) as f32 / scale,
                (at.y - r.top) as f32 / scale,
            )
        })
    }

    /// True when a drag of an icon of the area ended here: no click then. Let go over the window of the hidden icons
    /// it goes among them at that place.
    pub(super) fn tray_drop(&self, x: f32, y: f32) -> Result<bool> {
        let Some(d) = self.tray_drag.take() else {
            return Ok(false);
        };
        self.window.release_capture();
        self.window.stop_timer(super::TRAY_GLIDE);
        self.window.stop_timer(super::TRAY_ARROW);
        self.tray_arrow_wait.set(false);
        self.tray_shift.borrow_mut().clear();
        self.tray_on_arrow.set(false);
        if let Some(l) = self.layers() {
            l.line.visual()?.SetOpacity(0.0)?;
        }
        let t = self.tray();
        // over the window of the hidden icons opened for it: before which of them it goes
        let into_window = t
            .as_ref()
            .and_then(|t| t.overflow.incoming_drop(crate::tray::cursor()));
        if !d.moving {
            if let Some(t) = &t {
                t.overflow.ghost().hide();
            }
            return Ok(false);
        }
        self.pressed.set(None);
        if let Some((icon, _)) = self.tray_icon(d.icon) {
            match into_window {
                Some(before) => {
                    self.hide_tray_icon(&icon, before.as_ref())?;
                    if let Some(t) = &t {
                        t.overflow.land(&icon);
                    }
                }
                None => {
                    let target =
                        self.tray_target(self.along(x, y), self.hides_tray_icon(x, y), &icon);
                    let hidden = target == Some(Target::Arrow);
                    // kept at its new place, or back at its old one: the picture lands there (the place is asked on
                    // each frame, the dock glides to its new length meanwhile)
                    if hidden {
                        self.land_in_arrow();
                    } else {
                        self.land_tray_icon(&icon);
                    }
                    self.tray_dropped(&icon, target)?;
                }
            }
        } else if let Some(t) = &t {
            t.overflow.ghost().hide();
        }
        // the arrow goes again when nothing is hidden
        self.build()?;
        Ok(true)
    }

    /// An icon put under the arrow before `before` of the hidden icons (none: the last).
    fn hide_tray_icon(&self, icon: &TrayIcon, before: Option<&TrayIcon>) -> Result<()> {
        let mut order: Vec<String> = (self.items().hidden.iter())
            .map(|i| i.icon.identifier())
            .filter(|id| !icon.matches(id))
            .collect();
        let at = before
            .and_then(|b| order.iter().position(|id| b.matches(id)))
            .unwrap_or(order.len());
        order.insert(at, icon.identifier());
        self.set_hidden_order(order);
        self.keep_tray_icon(icon, None, false)
    }

    /// The hidden icons put in another order in their window.
    pub(super) fn order_hidden(&self, icons: &[TrayIcon]) {
        self.set_hidden_order(icons.iter().map(TrayIcon::identifier).collect());
        if let Err(e) = self.update_tray() {
            crate::diag::error("tray", &e.to_string());
        }
    }

    fn set_hidden_order(&self, order: Vec<String>) {
        let Some(t) = self.tray() else {
            return;
        };
        if *t.hidden.borrow() == order {
            return;
        }
        self.save_tray_list("tray-hidden.json", &order);
        *t.hidden.borrow_mut() = order;
    }

    fn save_tray_list(&self, file: &str, list: &[String]) {
        if let Some(folder) = &self.save
            && let Err(e) = std::fs::write(folder.join(file), config::tray::write(list))
        {
            crate::diag::error(file, &e.to_string());
        }
    }

    /// An icon kept in the dock at a place (`keep`), or put under the arrow; written into `tray.json`.
    pub(super) fn keep_tray_icon(
        &self,
        icon: &TrayIcon,
        before: Option<&TrayIcon>,
        keep: bool,
    ) -> Result<()> {
        let Some(t) = self.tray() else {
            return Ok(());
        };
        let new = moved_pins(&t.pins.borrow(), icon, before, keep);
        self.save_tray_list("tray.json", &new);
        *t.pins.borrow_mut() = new;
        // a newly hidden icon goes last among the hidden ones, a kept one leaves their order
        let mut order = t.hidden.borrow().clone();
        let known = order.iter().any(|id| icon.matches(id));
        if keep {
            order.retain(|id| !icon.matches(id));
        } else if !known {
            order.push(icon.identifier());
        }
        self.set_hidden_order(order);
        self.update_tray()?;
        self.build()
    }

    /// From the window of the hidden icons: Ctrl + click (`at` none) keeps it at the end of the area, a drag let go at a
    /// point of the screen over the dock puts it there.
    /// True when the dock took it: its picture then flies to its new place.
    pub(super) fn hidden_icon_out(&self, icon: &TrayIcon, at: Option<POINT>) -> Result<bool> {
        // where it goes, while its own place is still there; the building of the kept icon takes that place over
        let target = at.and_then(|at| self.hidden_target(icon, at));
        let incoming = self.tray_incoming.replace(false);
        self.tray_shift.borrow_mut().clear();
        let Some(at) = at else {
            self.keep_tray_icon(icon, None, true)?;
            return Ok(true);
        };
        // the icons of the area may be on the top bar
        let bar = self.top_bar.borrow().clone();
        if let Some(bar) = bar
            && bar.take_hidden_icon(self, icon, at)?
        {
            if let Some(t) = self.tray() {
                t.overflow.ghost().hide();
            }
            return Ok(true);
        }
        match target {
            Some((before, _)) => {
                // flying first: the window of the hidden icons may close when its last icon leaves
                self.land_tray_icon(icon);
                self.keep_tray_icon(icon, before.as_ref(), true)?;
                Ok(true)
            }
            None if incoming => {
                self.build()?;
                Ok(false)
            }
            None => Ok(false),
        }
    }

    /// The middle of a tray icon of the dock on the screen.
    fn tray_center(&self, id: &str) -> Option<POINT> {
        let i = (self.items().pinned.iter()).position(|i| i.icon.identifier() == id)?;
        let (_, r) = self.tray_icon(i)?;
        Some(POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        })
    }

    /// The middle of the arrow on the screen.
    fn arrow_center(&self) -> Option<POINT> {
        let r = self.window.to_screen(self.layers()?.places.arrow?);
        Some(POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        })
    }

    /// The picture with the mouse flies to the place of the icon in the dock, which shows when it arrived (it is not
    /// drawn until then: `tray_landing`).
    fn land_tray_icon(&self, icon: &TrayIcon) {
        let Some(t) = self.tray() else {
            return;
        };
        let id = icon.identifier();
        *self.tray_landing.borrow_mut() = Some(id.clone());
        let _ = self.draw_tray();
        let me = self.me.get().cloned().unwrap_or_default();
        let done = me.clone();
        t.overflow.ghost().fly(
            move || me.upgrade()?.tray_center(&id),
            move || {
                if let Some(d) = done.upgrade() {
                    d.tray_landing.take();
                    let _ = d.draw_tray();
                }
            },
        );
    }

    /// The picture with the mouse flies into the arrow and goes (the icon is hidden).
    fn land_in_arrow(&self) {
        let Some(t) = self.tray() else {
            return;
        };
        let me = self.me.get().cloned().unwrap_or_default();
        t.overflow
            .ghost()
            .fly(move || me.upgrade()?.arrow_center(), || {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(path: &str) -> TrayIcon {
        let mut i = TrayIcon::default();
        i.path = path.into();
        i.title = "t".into();
        i
    }

    #[test]
    fn icons_move_among_the_kept_ones() {
        let (a, b, c) = (icon(r"C:\a.exe"), icon(r"C:\b.exe"), icon(r"C:\c.exe"));
        let pins: Vec<String> = [&a, &b].iter().map(|i| i.identifier()).collect();
        // before the first one
        let moved = moved_pins(&pins, &b, Some(&a), true);
        assert_eq!(moved, [b.identifier(), a.identifier()]);
        // a hidden one kept at the end
        let kept = moved_pins(&pins, &c, None, true);
        assert_eq!(kept.len(), 3);
        assert!(c.matches(&kept[2]));
        // under the arrow
        assert_eq!(moved_pins(&pins, &a, None, false), [b.identifier()]);
    }
}
