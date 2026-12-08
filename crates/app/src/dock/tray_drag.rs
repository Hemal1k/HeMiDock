//! The icons of the notification area moved by the user (`TrayView` of the original): dragged to another place among
//! the icons, into the arrow (hidden), out of the window of the hidden icons back into the dock, or switched with
//! Ctrl + click. The order is kept in `tray.json` (written only into the test copy).

use super::{Dock, Part};
use shell::tray::TrayIcon;
use ui::Rect;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows::core::Result;

/// An icon of the area pressed in the dock: which, where along the dock, and whether it moves already.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TrayDrag {
    pub icon: usize,
    pub from: f32,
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
    /// The arrow is shown: there are hidden icons, or an icon is being dragged (it can be dropped there).
    pub(super) fn arrow_shown(&self, hidden: bool) -> bool {
        hidden || self.tray_drag.get().is_some_and(|d| d.moving)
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
    /// The pressed icon follows the mouse (lifted a little), the other icons glide aside where it goes; over the arrow
    /// they close up (it goes under the arrow).
    pub(super) fn tray_drag_to(&self, along: f32, over_arrow: bool) -> Result<bool> {
        let Some(mut d) = self.tray_drag.get() else {
            return Ok(false);
        };
        if !d.moving {
            if (along - d.from).abs() < super::DRAG_START {
                return Ok(true);
            }
            d.moving = true;
            self.tray_drag.set(Some(d));
            self.tip.hide();
            self.tray_shift.borrow_mut().clear();
            // the arrow comes, the places move
            self.build()?;
        }
        let Some((icon, _)) = self.tray_icon(d.icon) else {
            return Ok(true);
        };
        let Some(l) = self.layers() else {
            return Ok(true);
        };
        if let Some(item) = self.items().pinned.get(d.icon) {
            self.show_ghost(&l, item, l.places.tray.get(d.icon).copied(), along, 1.0)?;
        }
        let items = self.items();
        let others: Vec<String> = (items.pinned.iter().enumerate())
            .filter(|(i, _)| *i != d.icon)
            .map(|(_, i)| i.icon.identifier())
            .collect();
        let slot = match self.tray_target(along, over_arrow, &icon) {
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
        let arrow_changed = self.tray_on_arrow.replace(over_arrow) != over_arrow;
        let gliding = self.tray_shift.borrow().iter().any(|s| s.0 != s.1);
        self.glide_tray_to(goals)?;
        if arrow_changed && !gliding {
            self.draw_tray()?;
        }
        Ok(true)
    }

    /// The tray icons glide to these shifts along the dock.
    fn glide_tray_to(&self, goals: Vec<f32>) -> Result<()> {
        {
            let mut shift = self.tray_shift.borrow_mut();
            if shift.len() != goals.len() {
                *shift = goals.iter().map(|_| (0.0, 0.0)).collect();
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
            }
            return self.draw_tray();
        }
        self.window.timer(super::TRAY_GLIDE, ui::fade::FRAME_MS);
        self.tray_glide()
    }

    /// A frame of the glide: each icon a part of its way (eased, about `TRAY_GLIDE_MS` in all).
    pub(super) fn tray_glide(&self) -> Result<()> {
        let length = super::TRAY_GLIDE_MS * self.window.ui().speed();
        // the part of the rest gone in one frame: the rest falls under 2 % in the length of the glide
        let part = 1.0 - (0.02f32).powf(ui::fade::FRAME_MS as f32 / length.max(1.0));
        let done = {
            let mut shift = self.tray_shift.borrow_mut();
            for s in shift.iter_mut() {
                s.0 += (s.1 - s.0) * part;
                if (s.1 - s.0).abs() < 0.3 {
                    s.0 = s.1;
                }
            }
            shift.iter().all(|s| s.0 == s.1)
        };
        if done {
            self.window.stop_timer(super::TRAY_GLIDE);
        }
        self.draw_tray()
    }

    /// The picture of a dragged icon at the mouse along the dock, lifted a little; `cell` is its place across the dock
    /// (else the middle of the tray icons).
    fn show_ghost(
        &self,
        l: &super::Layers,
        item: &crate::tray::Item,
        cell: Option<Rect>,
        along: f32,
        opacity: f32,
    ) -> Result<()> {
        let Some(cell) = cell
            .or_else(|| l.places.tray.first().copied())
            .or(l.places.arrow)
        else {
            return Ok(());
        };
        let size = self.look().sizes.tray_icon;
        let side = size + 10.0;
        let ui = self.window.ui();
        let c = ui.palette();
        l.ghost.draw(ui, |p| {
            item.paint(p, Rect::new(0.0, 0.0, side, side), size, 0.0, &c)
        })?;
        let (x, y) = if l.places.vertical {
            (cell.x + (cell.w - side) / 2.0, along - side / 2.0)
        } else {
            (along - side / 2.0, cell.y + (cell.h - side) / 2.0)
        };
        l.ghost.place(x, y)?;
        l.ghost.set_scale(1.1)?;
        l.ghost.visual()?.SetOpacity(opacity)
    }

    /// An icon dragged in the window of the hidden icons, now at `at` on the screen (none: let go or given up): over the
    /// dock its picture goes with the mouse and a mark shows where among the tray icons it lands.
    pub(super) fn hidden_icon_over(&self, icon: &TrayIcon, at: Option<POINT>) -> Result<()> {
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let hide = || -> Result<()> {
            l.ghost.visual()?.SetOpacity(0.0)?;
            l.tray_mark.visual()?.SetOpacity(0.0)
        };
        let Some((x, y)) = at.and_then(|at| self.near_dock(at)) else {
            return hide();
        };
        let target = if self.under(x, y) == Some(Part::Arrow) {
            Some(Target::Before(
                self.items().pinned.first().map(|i| i.icon.clone()),
            ))
        } else {
            self.tray_target(self.along(x, y), false, icon)
        };
        let Some(Target::Before(before)) = target else {
            return hide();
        };
        let items = self.items();
        let Some(item) = items
            .hidden
            .iter()
            .find(|i| i.icon.identifier() == icon.identifier())
        else {
            return hide();
        };
        let p = &l.places;
        let icons = p.lying(&p.tray);
        // between two icons: in the middle of the gap before `before`, or after the last one
        let mark = match before {
            Some(b) => (items.pinned.iter().zip(&icons))
                .find(|(i, _)| i.icon.identifier() == b.identifier())
                .map(|(_, r)| (r.x - 1.5, *r)),
            None => icons.last().map(|r| (r.x + r.w + 0.5, *r)),
        };
        let mark = mark.or_else(|| p.arrow.map(|a| p.lying(&[a])[0]).map(|r| (r.x - 2.0, r)));
        let Some((along, cell)) = mark else {
            return hide();
        };
        let side = self.look().sizes.tray_icon + 10.0;
        let across = cell.y + (cell.h - side) / 2.0;
        let v = l.tray_mark.visual()?;
        // it comes where it is first shown, it glides from there
        if v.Opacity()? == 0.0 {
            v.SetImplicitAnimations(None)?;
        }
        if p.vertical {
            l.tray_mark.place(across, along)?;
        } else {
            l.tray_mark.place(along, across)?;
        }
        if v.Opacity()? == 0.0 {
            ui::motion::soften_offset(&v, super::TRAY_GLIDE_MS * self.window.ui().speed())?;
        }
        v.SetOpacity(1.0)?;
        // see-through: the mark under it stays visible
        self.show_ghost(&l, item, None, self.along(x, y), 0.7)
    }

    /// A point of the screen in the dock or a little around it, in points of the dock.
    fn near_dock(&self, at: POINT) -> Option<(f32, f32)> {
        let mut r = RECT::default();
        // SAFETY: the window of the dock.
        unsafe { GetWindowRect(self.window.hwnd(), &mut r).ok()? };
        // a little room around the dock
        let room = (30.0 * self.window.scale()) as i32;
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

    /// True when a drag of an icon of the area ended here: no click then.
    pub(super) fn tray_drop(&self, along: f32, over_arrow: bool) -> Result<bool> {
        let Some(d) = self.tray_drag.take() else {
            return Ok(false);
        };
        self.window.release_capture();
        self.window.stop_timer(super::TRAY_GLIDE);
        self.tray_shift.borrow_mut().clear();
        self.tray_on_arrow.set(false);
        if let Some(l) = self.layers() {
            l.line.visual()?.SetOpacity(0.0)?;
            l.ghost.visual()?.SetOpacity(0.0)?;
            l.ghost.set_scale(1.0)?;
        }
        if !d.moving {
            return Ok(false);
        }
        self.pressed.set(None);
        if let Some((icon, _)) = self.tray_icon(d.icon) {
            let target = self.tray_target(along, over_arrow, &icon);
            self.tray_dropped(&icon, target)?;
        }
        // the arrow goes again when nothing is hidden
        self.build()?;
        Ok(true)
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
        if let Some(folder) = &self.save
            && let Err(e) = std::fs::write(folder.join("tray.json"), config::tray::write(&new))
        {
            crate::diag::error("tray.json", &e.to_string());
        }
        *t.pins.borrow_mut() = new;
        self.update_tray()?;
        self.build()
    }

    /// From the window of the hidden icons: Ctrl + click (`at` none) keeps it at the end of the area, a drag let go at a
    /// point of the screen over the dock puts it there.
    pub(super) fn hidden_icon_out(&self, icon: &TrayIcon, at: Option<POINT>) -> Result<()> {
        self.hidden_icon_over(icon, None)?;
        let Some(at) = at else {
            return self.keep_tray_icon(icon, None, true);
        };
        // the icons of the area may be on the top bar
        let bar = self.top_bar.borrow().clone();
        if let Some(bar) = bar
            && bar.take_hidden_icon(self, icon, at)?
        {
            return Ok(());
        }
        let Some((x, y)) = self.near_dock(at) else {
            return Ok(());
        };
        // over the arrow it goes before the first icon (it is hidden already)
        let target = if self.under(x, y) == Some(Part::Arrow) {
            Some(Target::Before(
                self.items().pinned.first().map(|i| i.icon.clone()),
            ))
        } else {
            self.tray_target(self.along(x, y), false, icon)
        };
        if let Some(Target::Before(before)) = target {
            self.keep_tray_icon(icon, before.as_ref(), true)?;
        }
        Ok(())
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
