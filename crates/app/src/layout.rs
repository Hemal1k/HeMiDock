//! Where the parts of the dock are, and how big an icon under the mouse is. No windows here.

use config::Settings;
use ui::Rect;

/// Sizes in points.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    pub icon: f32,
    pub system_icon: f32,
    pub tray_icon: f32,
    /// The square place of an icon.
    pub slot: f32,
    spacing: f32,
    pad: f32,
    /// How many times bigger the icon under the mouse is.
    pub magnification: f32,
    spread: f32,
}

impl Sizes {
    pub fn new(s: &Settings) -> Sizes {
        let icon = (s.icon_size.clamp(24.0, 96.0) * s.icon_scale / 100.0).round() as f32;
        let slot = icon.max(s.icon_size as f32) + 10.0;
        // a full dock has only the highlight
        let wanted = if s.hover_effect == 1 || (s.dock_full != 0 && !vertical(s)) {
            1.0
        } else if s.magnify_inside {
            // "Magnify only inside the dock": up to the room around the icon
            (s.magnification as f32).min(((s.icon_size as f32 + 4.0) / icon).max(1.0))
        } else {
            s.magnification as f32
        };
        Sizes {
            icon,
            system_icon: (s.icon_size * s.sys_icon_scale / 100.0).round() as f32,
            tray_icon: s.tray_icon_size.clamp(12.0, 32.0) as f32,
            slot,
            spacing: s.icon_spacing as f32,
            pad: s.end_padding as f32,
            magnification: wanted.min((slot - 4.0) / icon).max(1.0),
            spread: s.magnification_spread.max(1.5) as f32 * slot / 2.0,
        }
    }

    /// Across the dock: its height, the width of a side dock without wider parts.
    pub fn height(&self) -> f32 {
        self.slot + 6.0
    }

    /// The scale of an icon whose middle is `distance` from the mouse.
    pub fn magnified(&self, distance: f32) -> f32 {
        let d = distance.abs() / self.spread;
        if d >= 1.0 {
            return 1.0;
        }
        let near = ((d * std::f32::consts::PI).cos() + 1.0) / 2.0;
        1.0 + (self.magnification - 1.0) * near
    }
}

/// At the left or the right edge: the parts one under another.
pub fn vertical(s: &Settings) -> bool {
    matches!(s.dock_position, 1 | 2)
}

/// The rect with its two axes swapped: along a side dock as along a dock at the bottom.
pub fn flip(r: Rect) -> Rect {
    Rect::new(r.y, r.x, r.h, r.w)
}

/// The buttons after Start, in the default order of HeMiDock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    Search,
    TaskView,
    Bin,
    Downloads,
}

/// The buttons the settings show; none while the top bar has the system icons.
pub fn extras(s: &Settings) -> Vec<Extra> {
    let bar = s.top_bar && s.dock_position != 3 && s.sys_icons_on_bar;
    let all = [
        (Extra::Search, s.show_search_buttons),
        (Extra::TaskView, s.show_task_view_button),
        (Extra::Bin, s.show_recycle_bin),
        (Extra::Downloads, s.show_downloads),
    ];
    all.into_iter()
        .filter(|(_, on)| *on && !bar)
        .map(|(e, _)| e)
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    pub start: Option<Rect>,
    pub buttons: Vec<(Extra, Rect)>,
    /// The line between the buttons and the apps (`ShowSeparators`).
    pub start_line: Option<Rect>,
    pub apps: Vec<Rect>,
    pub tray: Vec<Rect>,
    /// Opens the hidden tray icons.
    pub arrow: Option<Rect>,
    pub status: Option<Rect>,
    /// The keyboard language.
    pub lang: Option<Rect>,
    /// The removable drives.
    pub usb: Option<Rect>,
    pub clock: Option<Rect>,
    pub monitor: Option<Rect>,
    pub keys: Option<Rect>,
    /// The buttons of the virtual desktops and the one adding a desktop.
    pub desks: Vec<Rect>,
    /// Show desktop: the thin strip at the very end, like the taskbar of Windows.
    pub desktop: Option<Rect>,
    pub width: f32,
    /// The parts shown, in their order, with the place each takes (for moving them in edit mode).
    pub parts: Vec<(&'static str, Rect)>,
    /// The parts one under another (a side dock): `width` is then its length.
    pub vertical: bool,
    /// Across the dock, with its edges: its height, or the width of a side dock.
    pub thickness: f32,
    /// The free room after the apps of a dock made longer by hand (`DockMinLength`).
    pub fill: f32,
}

impl Places {
    /// The size of the window in points: along and across, or across and along for a side dock.
    pub fn size(&self) -> (f32, f32) {
        if self.vertical {
            (self.thickness, self.width)
        } else {
            (self.width, self.thickness)
        }
    }

    /// Where `r` is along the dock: its middle.
    pub fn middle(&self, r: Rect) -> f32 {
        if self.vertical {
            r.y + r.h / 2.0
        } else {
            r.x + r.w / 2.0
        }
    }

    /// The rects as along a dock at the bottom (for the moving of pins and parts).
    pub fn lying(&self, rects: &[Rect]) -> Vec<Rect> {
        rects
            .iter()
            .map(|r| if self.vertical { flip(*r) } else { *r })
            .collect()
    }
}

/// What is in the dock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Content<'a> {
    /// The widths of the icons and gaps.
    pub apps: &'a [f32],
    pub tray: usize,
    pub arrow: bool,
    /// The length of the status icons along the dock (their width, their height one under another in a side dock),
    /// 0 without any.
    pub status: f32,
    /// The width of the status icons one under another (a side dock).
    pub status_thick: f32,
    /// The width of the keyboard language, 0 without it.
    pub lang: f32,
    /// The width of the button of the removable drives, 0 without any.
    pub usb: f32,
    /// The width of the clock.
    pub clock: f32,
    /// The width of the system monitor and of Caps / Num Lock, 0 without them (across a side dock: the widest line).
    pub monitor: f32,
    pub keys: f32,
    /// Their length one line under another in a side dock.
    pub monitor_along: f32,
    pub keys_along: f32,
    /// The number of virtual desktops, 0 when they are not shown.
    pub desks: usize,
    /// The width of the monitor, for a full-width dock (`DockFull`); 0 = as long as its content.
    pub screen: f32,
}

/// The width of a button of a virtual desktop.
pub const DESK: f32 = 32.0;

/// The parts of the dock in their default order (`Parts` of the original); their ids are stored in `DockOrder`.
pub const PARTS: [&str; 18] = [
    "start",
    "search",
    "taskview",
    "bin",
    "downloads",
    "line1",
    "apps",
    "line2",
    "desks",
    "monitor",
    "keys",
    "overflow",
    "tray",
    "usb",
    "status",
    "lang",
    "clock",
    "desktop",
];

/// The parts in the stored order; parts missing in it go after their default neighbour.
pub fn order(stored: &str) -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = vec![];
    for id in stored.split('|') {
        if let Some(known) = PARTS.iter().find(|p| **p == id)
            && !ids.contains(known)
        {
            ids.push(known);
        }
    }
    for (i, id) in PARTS.iter().enumerate() {
        if !ids.contains(id) {
            let at = if i == 0 {
                0
            } else {
                ids.iter()
                    .position(|p| *p == PARTS[i - 1])
                    .map_or(0, |k| k + 1)
            };
            ids.insert(at, id);
        }
    }
    ids
}

/// `part` moved before the part `before` (None: to the end): the new `DockOrder`.
pub fn moved(stored: &str, part: &str, before: Option<&str>) -> String {
    let mut ids = order(stored);
    ids.retain(|p| *p != part);
    if let Some(known) = PARTS.iter().find(|p| **p == part) {
        let at = before.and_then(|b| ids.iter().position(|p| *p == b));
        ids.insert(at.unwrap_or(ids.len()), known);
    }
    ids.join("|")
}

/// Where a part dragged to `x` goes: before the shown part whose middle is past it (None: at the end), and the x of
/// the line that shows it.
pub fn part_place(
    parts: &[(&'static str, Rect)],
    part: &str,
    x: f32,
) -> (Option<&'static str>, f32) {
    let mut end = 0.0;
    for (id, r) in parts.iter().filter(|(id, _)| *id != part) {
        if r.x + r.w / 2.0 > x {
            return (Some(id), r.x - 1.0);
        }
        end = r.x + r.w + 1.0;
    }
    (None, end)
}

fn extra_id(e: Extra) -> &'static str {
    match e {
        Extra::Search => "search",
        Extra::TaskView => "taskview",
        Extra::Bin => "bin",
        Extra::Downloads => "downloads",
    }
}

/// The parts that go to the far end of a full-width dock.
const RIGHT_PARTS: [&str; 10] = [
    "monitor", "usb", "lang", "keys", "tray", "overflow", "status", "clock", "desks", "desktop",
];

pub fn places(s: &Settings, sizes: &Sizes, content: Content<'_>) -> Places {
    let mut p = along(s, sizes, content);
    p.thickness = sizes.height();
    if vertical(s) {
        stand(&mut p, sizes, content);
    }
    p
}

/// A side dock: the places along it turned to go down, every part in the middle across it; it is as wide as its
/// widest part (the clock).
fn stand(p: &mut Places, sizes: &Sizes, content: Content<'_>) {
    let mut thick = sizes.slot;
    if p.clock.is_some() {
        thick = thick.max(content.clock);
    }
    if p.status.is_some() {
        thick = thick.max(content.status_thick);
    }
    if p.lang.is_some() {
        thick = thick.max(content.lang);
    }
    if p.usb.is_some() {
        thick = thick.max(content.usb);
    }
    if p.monitor.is_some() {
        thick = thick.max(content.monitor);
    }
    if p.keys.is_some() {
        thick = thick.max(content.keys);
    }
    let shift = (thick - sizes.slot) / 2.0;
    let turn = |r: Rect| {
        let f = flip(r);
        Rect {
            x: f.x + shift,
            ..f
        }
    };
    // in the middle across, `w` wide, from `r` along
    let middle = |r: Rect, w: f32, len: f32| Rect::new(3.0 + (thick - w) / 2.0, r.x, w, len);
    p.start = p.start.map(turn);
    for b in &mut p.buttons {
        b.1 = turn(b.1);
    }
    p.start_line = p.start_line.map(turn);
    for r in p.apps.iter_mut().chain(&mut p.tray) {
        *r = turn(*r);
    }
    p.arrow = p.arrow.map(turn);
    p.status = p.status.map(|r| middle(r, content.status_thick, r.w));
    p.lang = p.lang.map(|r| middle(r, content.lang, r.w));
    p.usb = p.usb.map(|r| middle(r, content.usb, r.w));
    p.monitor = p.monitor.map(|r| middle(r, content.monitor, r.w));
    p.keys = p.keys.map(|r| middle(r, content.keys, r.w));
    for r in &mut p.desks {
        *r = turn(*r);
    }
    p.clock = p.clock.map(|r| middle(r, content.clock, r.w));
    p.desktop = p.desktop.map(turn);
    for part in &mut p.parts {
        part.1 = turn(part.1);
    }
    p.vertical = true;
    p.thickness = thick + 6.0;
}

/// The places along a dock at the bottom; for a side dock with the lengths of its parts one under another.
fn along(s: &Settings, sizes: &Sizes, content: Content<'_>) -> Places {
    let full = s.dock_full != 0 && content.screen > 0.0 && !vertical(s);
    let ids = order(&s.dock_order);
    let mut p = Places::default();
    if full {
        // the apps at the start or in the middle, the notification area and the clock at the far end
        let (left, right): (Vec<&'static str>, Vec<&'static str>) =
            ids.iter().partition(|id| !RIGHT_PARTS.contains(id));
        let width =
            |ids: &[&'static str]| lay(s, sizes, content, ids, 0.0, 0.0, &mut Places::default());
        let at = if s.dock_full == 1 {
            sizes.pad
        } else {
            ((content.screen - width(&left)) / 2.0).max(sizes.pad)
        };
        lay(s, sizes, content, &left, at, 0.0, &mut p);
        let end = content.screen - sizes.pad;
        lay(s, sizes, content, &right, end - width(&right), 0.0, &mut p);
        p.width = content.screen;
        return p;
    }
    // a dock made longer by hand: the free room after the apps, like the taskbar of Windows
    // (without the room of 3 points added around the content)
    let natural = lay(
        s,
        sizes,
        content,
        &ids,
        sizes.pad,
        0.0,
        &mut Places::default(),
    ) + sizes.pad;
    let fill = (s.dock_min_length as f32 - natural).round().max(0.0);
    let x = lay(s, sizes, content, &ids, sizes.pad + 1.5, fill, &mut p);
    p.width = x + 1.5 + sizes.pad;
    p.fill = fill;
    p
}

/// The parts `ids` one after another from `x` into `p`, `fill` of free room after the apps; where they end.
fn lay(
    s: &Settings,
    sizes: &Sizes,
    content: Content<'_>,
    ids: &[&'static str],
    mut x: f32,
    fill: f32,
    p: &mut Places,
) -> f32 {
    let Content {
        apps,
        tray,
        arrow,
        status,
        lang,
        usb,
        clock,
        monitor,
        keys,
        desks,
        ..
    } = content;
    // one under another: the clock as long as an icon, the language as a tray icon
    let side = vertical(s);
    let clock = if side { sizes.slot } else { clock };
    let lang = if side && lang > 0.0 {
        sizes.tray_icon + 12.0
    } else {
        lang
    };
    let usb = if side && usb > 0.0 {
        sizes.tray_icon + 12.0
    } else {
        usb
    };
    // between the parts of the row
    const GAP: f32 = 2.0;
    // before the notification area: a line with 28 on each side, the place stays without the line
    const DIVIDER: f32 = 57.0;
    let slot = |x: f32| Rect::new(x, 3.0, sizes.slot, sizes.slot);
    let cell = |x: f32, w: f32| {
        let h = sizes.tray_icon + 12.0;
        Rect::new(x, 3.0 + (sizes.slot - h) / 2.0, w, h)
    };
    let wide = sizes.tray_icon + 10.0;
    let extras = extras(s);
    // a line of 1 with 4 on each side, after Start, search or task view
    let first = extras
        .iter()
        .any(|e| matches!(e, Extra::Search | Extra::TaskView));
    let line1 = s.show_separators && (s.show_start_button || first);
    // full width: the free space itself separates them; with the top bar nothing comes after it
    let bar_right = s.top_bar && s.dock_position != 3;
    let line2 = s.dock_full == 0
        && !bar_right
        && (tray > 0 || arrow || status > 0.0 || lang > 0.0 || usb > 0.0 || s.show_clock);
    // the strip of Show desktop right after the clock: the two closer to each other and to the end of the dock (the
    // user, 2026-12-07: less room between the clock and the end)
    let desktop_shown = s.show_desktop_button && !(s.top_bar && s.dock_position != 3);
    let desktop_after_clock = desktop_shown && ids.windows(2).any(|w| w == ["clock", "desktop"]);
    // the first part has no gap before it
    let mut gap = 0.0;
    for &id in ids {
        if id == "desktop" && desktop_after_clock && p.clock.is_some() {
            gap = 0.0;
        }
        let from = x + gap;
        let width = match id {
            // the top bar has the right side of the dock
            id if RIGHT_PARTS.contains(&id) && bar_right => continue,
            // the system menu of the top bar opens Start
            "start"
                if s.show_start_button
                    && !(s.top_bar
                        && s.dock_position != 3
                        && s.top_bar_system_menu
                        && s.top_bar_system_start) =>
            {
                p.start = Some(slot(from));
                sizes.slot
            }
            "search" | "taskview" | "bin" | "downloads" => {
                let Some(e) = extras.iter().find(|e| extra_id(**e) == id) else {
                    continue;
                };
                p.buttons.push((*e, slot(from)));
                sizes.slot
            }
            "line1" if line1 => {
                p.start_line = Some(Rect::new(from + 4.0, 3.0 + 10.0, 1.0, sizes.slot - 20.0));
                9.0
            }
            "apps" if !apps.is_empty() || fill > 0.0 => {
                let mut ax = from;
                for &w in apps {
                    p.apps.push(Rect::new(ax, 3.0, w, sizes.slot));
                    ax += w + sizes.spacing;
                }
                let used = if apps.is_empty() {
                    0.0
                } else {
                    ax - sizes.spacing - from
                };
                used + fill
            }
            "line2" if line2 => DIVIDER,
            "tray" if tray > 0 => {
                p.tray = (0..tray)
                    .map(|i| cell(from + i as f32 * wide, wide))
                    .collect();
                tray as f32 * wide
            }
            "overflow" if arrow => {
                p.arrow = Some(cell(from, 23.0));
                23.0
            }
            "status" if status > 0.0 => {
                p.status = Some(cell(from, status));
                status
            }
            // one line under another in a side dock
            "monitor" if monitor > 0.0 => {
                let len = if side { content.monitor_along } else { monitor };
                p.monitor = Some(cell(from, len));
                len
            }
            "desks" if desks > 0 => {
                let step = DESK + GAP;
                p.desks = (0..=desks)
                    .map(|i| cell(from + i as f32 * step, DESK))
                    .collect();
                (desks + 1) as f32 * step - GAP
            }
            "keys" if keys > 0.0 => {
                let len = if side { content.keys_along } else { keys };
                p.keys = Some(cell(from, len));
                len
            }
            "usb" if usb > 0.0 => {
                p.usb = Some(cell(from, usb));
                usb
            }
            "lang" if lang > 0.0 => {
                p.lang = Some(cell(from, lang));
                lang
            }
            "clock" if s.show_clock => {
                let clock = if desktop_after_clock {
                    clock - 6.0
                } else {
                    clock
                };
                p.clock = Some(Rect::new(from, 3.0, clock, sizes.slot));
                clock
            }
            // with the status icons of the dock, not with the top bar
            "desktop" if desktop_shown => {
                let w = if desktop_after_clock { 6.0 } else { 8.0 };
                p.desktop = Some(Rect::new(from, 3.0, w, sizes.slot));
                w
            }
            _ => continue,
        };
        p.parts.push((id, Rect::new(from, 3.0, width, sizes.slot)));
        x = from + width;
        gap = GAP;
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_stay_inside_the_dock() {
        for (icon_size, magnification) in [(24.0, 1.8), (34.0, 1.15), (96.0, 1.5)] {
            let s = Settings {
                icon_size,
                magnification,
                hover_effect: 2,
                ..Default::default()
            };
            let z = Sizes::new(&s);
            assert!(z.icon * z.magnified(0.0) <= z.slot - 3.9);
            assert_eq!(z.magnified(1000.0), 1.0);
        }
    }

    #[test]
    fn buttons_after_start() {
        let s = Settings {
            show_recycle_bin: true,
            show_search_buttons: true,
            show_separators: true,
            ..Default::default()
        };
        assert_eq!(extras(&s), [Extra::Search, Extra::Bin]);
        let z = Sizes::new(&s);
        let p = places(&s, &z, Content::default());
        let start = p.start.unwrap();
        assert_eq!(p.buttons[0].1.x, start.x + z.slot + 2.0);
        assert!(p.start_line.unwrap().x > p.buttons[1].1.x + z.slot);
        let bar = Settings { top_bar: true, ..s };
        assert!(extras(&bar).is_empty());
    }

    #[test]
    fn parts_follow_each_other() {
        let s = Settings::default();
        let z = Sizes::new(&s);
        let content = Content {
            apps: &[z.slot; 3],
            tray: 2,
            arrow: true,
            status: 50.0,
            lang: 30.0,
            clock: 60.0,
            ..Default::default()
        };
        let p = places(&s, &z, content);
        let mut all = vec![p.start.unwrap()];
        all.extend(&p.apps);
        all.push(p.arrow.unwrap());
        all.extend(&p.tray);
        all.extend([p.status.unwrap(), p.lang.unwrap(), p.clock.unwrap()]);
        assert!(all.windows(2).all(|w| w[0].x + w[0].w <= w[1].x));
        assert!(all[9].x + all[9].w < p.width);
        assert_eq!(p.apps[1].x - p.apps[0].x, z.slot + z.spacing);
        assert_eq!(places(&s, &z, Content::default()).apps, vec![]);
        // the top bar has the right side; its system menu may open Start
        let bar = Settings {
            top_bar: true,
            top_bar_system_start: true,
            ..s.clone()
        };
        let p = places(&bar, &z, content);
        assert!(p.status.is_none() && p.clock.is_none() && p.tray.is_empty() && p.arrow.is_none());
        assert!(p.start.is_none() && p.apps.len() == 3);
        // no empty room of the divider after the last app
        let last = p.apps[2];
        assert!(p.width - (last.x + last.w) < 10.0);
        let bottom = Settings {
            dock_position: 3,
            ..bar
        };
        assert!(places(&bottom, &z, content).clock.is_some());
        // the system monitor and the keys before the notification area
        let texts = Content {
            monitor: 120.0,
            keys: 30.0,
            monitor_along: 68.0,
            keys_along: 38.0,
            desks: 2,
            ..content
        };
        let p = places(&s, &z, texts);
        let (monitor, keys) = (p.monitor.unwrap(), p.keys.unwrap());
        assert!(monitor.x + monitor.w <= keys.x && keys.x + keys.w <= p.arrow.unwrap().x);
        // two desktops and the button of a new one, before the system monitor
        assert_eq!(p.desks.len(), 3);
        assert!(p.desks[2].x + p.desks[2].w <= monitor.x);
        let side = Settings {
            dock_position: 1,
            ..s
        };
        // one under another at a side edge: lines along, the widest across, the dock as thick as it
        let p = places(&side, &z, texts);
        let (monitor, keys) = (p.monitor.unwrap(), p.keys.unwrap());
        assert_eq!((monitor.w, monitor.h), (120.0, 68.0));
        assert_eq!(keys.h, 38.0);
        assert!(monitor.y + monitor.h <= keys.y);
        assert!(p.thickness >= 126.0);
        assert!(p.desks.windows(2).all(|d| d[0].y + d[0].h <= d[1].y));
    }

    #[test]
    fn stored_order_of_the_parts() {
        assert_eq!(order(""), PARTS);
        // unknown and repeated ids are left out, missing ones go after their default neighbour
        let o = order("clock|x|apps|clock|start");
        assert_eq!(&o[..4], ["clock", "desktop", "apps", "line2"]);
        assert_eq!(o.len(), PARTS.len());
        assert_eq!(&o[o.len() - 2..], ["downloads", "line1"]);
        assert_eq!(
            moved("", "clock", Some("start")).split('|').next(),
            Some("clock")
        );
        assert!(moved("", "start", None).ends_with("|start"));
        let s = Settings {
            dock_order: moved("", "clock", Some("start")),
            ..Default::default()
        };
        let z = Sizes::new(&s);
        let content = Content {
            apps: &[z.slot],
            clock: 60.0,
            ..Default::default()
        };
        let p = places(&s, &z, content);
        assert!(p.clock.unwrap().x < p.start.unwrap().x);
        assert_eq!(p.parts[0].0, "clock");
        assert!(p.start.unwrap().x < p.apps[0].x);
        let start = p.start.unwrap();
        assert_eq!(part_place(&p.parts, "clock", start.x).0, Some("start"));
        assert_eq!(part_place(&p.parts, "clock", p.width).0, None);
        assert_eq!(part_place(&p.parts, "start", 0.0).0, Some("clock"));
    }

    #[test]
    fn full_width_and_longer_by_hand() {
        let s = Settings::default();
        let z = Sizes::new(&s);
        let content = Content {
            apps: &[z.slot; 2],
            tray: 1,
            clock: 60.0,
            screen: 1000.0,
            ..Default::default()
        };
        let auto = places(&s, &z, content);
        assert!(auto.width < 400.0);
        let left = Settings {
            dock_full: 1,
            ..s.clone()
        };
        let p = places(&left, &z, content);
        assert_eq!(p.width, 1000.0);
        assert_eq!(p.start.unwrap().x, z.pad);
        let end = p.desktop.unwrap();
        assert_eq!(end.x + end.w, 1000.0 - z.pad);
        assert!(p.clock.unwrap().x < end.x);
        assert!(p.tray[0].x > 500.0);
        let middle = Settings {
            dock_full: 2,
            ..s.clone()
        };
        let p = places(&middle, &z, content);
        let (a, b) = (p.start.unwrap().x, p.apps[1].x + p.apps[1].w);
        assert!((a + b - 1000.0).abs() < 1.0);
        let longer = Settings {
            dock_min_length: 600.0,
            ..s.clone()
        };
        let p = places(&longer, &z, content);
        assert!((p.width - 3.0 - 600.0).abs() <= 0.5);
        // the free room comes after the apps
        assert!(p.tray[0].x - (p.apps[1].x + p.apps[1].w) > 200.0);
    }

    #[test]
    fn side_dock_one_under_another() {
        let s = Settings {
            dock_position: 1,
            dock_full: 1,
            ..Default::default()
        };
        let z = Sizes::new(&s);
        let content = Content {
            apps: &[z.slot; 2],
            tray: 2,
            status: 80.0,
            status_thick: 40.0,
            clock: 70.0,
            screen: 1000.0,
            ..Default::default()
        };
        let p = places(&s, &z, content);
        assert!(p.vertical);
        // as wide as the clock, not over the whole screen
        assert_eq!(p.thickness, 70.0 + 6.0);
        assert!(p.width < 1000.0);
        let (a, b) = (p.apps[0], p.apps[1]);
        assert_eq!(a.x, b.x);
        assert_eq!(b.y - a.y, z.slot + z.spacing);
        assert_eq!(a.x + a.w / 2.0, 3.0 + 35.0);
        let (st, clock) = (p.status.unwrap(), p.clock.unwrap());
        assert_eq!((st.w, st.h), (40.0, 80.0));
        assert!(st.y > p.tray[1].y && clock.y > st.y);
        assert_eq!(clock.x, 3.0);
        assert!(p.tray[0].y < p.tray[1].y);
    }
}
