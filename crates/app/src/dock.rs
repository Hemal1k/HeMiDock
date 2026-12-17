//! The dock: the Start button, pinned apps and the clock.

use crate::apps::{self, Entry, Kind, Known};
use crate::calendar::Calendar;
use crate::clock;
use crate::control::Control;
use crate::layout::{Content, Extra, Places, Sizes, places};
use crate::preview::{self, Preview};
use crate::spotlight::Spotlight;
use crate::start::Start;
use crate::status::{self, Language, Signs};
use crate::tray::{Clicks, Items, Overflow, cursor};
use crate::updater;
use config::{Pin, Settings};
use logic::text::{t, t1};
use shell::fullscreen::{self, FullScreen};
use shell::keys::{self, Hook, Key};
use shell::programs;
use shell::tasks::{TaskWindow, Tasks};
use shell::tray::{MouseEvent, Tray};
use shell::{AppBar, Edge, HiddenTaskbar};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use system::Watch;
use ui::anchor::Side;
use ui::*;
use windows::UI::Composition::Visual;
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetDC, GetPixel, MONITOR_DEFAULTTONEAREST, MonitorFromWindow, ReleaseDC,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_D, VK_LWIN, VK_R, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow, GetWindowRect, IsIconic,
    WindowFromPoint,
};
use windows::core::Result;
use windows_numerics::Vector2;

/// When the notifications were looked at last: ticks (100 ns since the year 1).
mod drops;
mod second;
mod sizing;
mod tray_drag;
mod usb;

/// Ctrl is held now.
pub fn ctrl_down() -> bool {
    tray_drag::ctrl()
}
pub(crate) mod top_bar;

/// The weather: for which city it was read, where that is, what it was, when; a reading on its way; a new city waiting
/// for the typing to end.
#[derive(Default)]
struct WeatherState {
    city: String,
    place: Option<crate::weather::Place>,
    now: Option<crate::weather::Weather>,
    at: Option<Instant>,
    busy: bool,
    waiting: Option<(String, Instant)>,
}

type GoneCame = std::sync::Arc<std::sync::Mutex<Option<HashSet<String>>>>;

/// The pins are looked at a minute after the start, then every two minutes (`look_for_gone_pins`).
const GONE_FIRST: u32 = 60;
const GONE_EVERY: u32 = 120;

type WeatherCame = std::sync::Arc<
    std::sync::Mutex<
        Option<(
            String,
            Option<crate::weather::Place>,
            crate::weather::Weather,
        )>,
    >,
>;

/// How long Restart and Shut down of the search wait for the second Enter.
const ARMED: Duration = Duration::from_secs(5);

const SEEN_FILE: &str = "notifications-seen.txt";
/// From the year 1 to 1601 in 100 ns.
const YEAR_1_TO_1601: i64 = 504_911_232_000_000_000;

/// The first run: the old notifications are not new.
fn read_seen(file: &Path) -> i64 {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    match text.trim().parse::<i64>() {
        Ok(ticks) => ticks - YEAR_1_TO_1601,
        Err(_) => system::notifications::now(),
    }
}

/// What the mouse can point at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Start,
    /// A button after Start.
    Extra(Extra),
    App(usize),
    Tray(usize),
    Arrow,
    Status,
    Lang,
    /// The removable drives.
    Usb,
    Clock,
    Desktop,
    /// The button of a virtual desktop (after the last one: a new desktop).
    Desk(usize),
}

/// What is drawn, also without any window.
pub struct Look {
    settings: Settings,
    pub sizes: Sizes,
    pub entries: Vec<Entry>,
    icons: Vec<Option<Rc<Pixels>>>,
    /// The size the icons were read at (pixels), for a dock of a monitor with a bigger scale.
    pub icon_px: u32,
    /// The own picture of the Start button (`StartIconLook` 4).
    start_picture: Option<Rc<Pixels>>,
    time: RefCell<(String, String)>,
    /// The number of new notifications beside the clock, when shown.
    badge: Cell<Option<usize>>,
    /// Do not disturb is on: the moon left of the time and date (`moon_at_clock`), as in HeMiDock.
    moon: Cell<bool>,
}

const BADGE: Style = Style::new(Font::Semibold, 11.5, Align::Middle);
/// The system monitor and Caps / Num Lock in the dock.
const SMALL_TEXT: Style = status::SMALL_TEXT;

/// The room after the badge of the clock.
const BADGE_AFTER: f32 = 2.0;

fn badge_text(n: usize) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

/// New mail in Outlook (the envelope on its icon), and that it changed since the dock looked.
static NEW_MAIL: AtomicBool = AtomicBool::new(false);
static MAIL_CHANGED: AtomicBool = AtomicBool::new(false);
/// Settings → Clock: the notifications of read mail go (read by the mail thread).
static REMOVE_READ_MAIL: AtomicBool = AtomicBool::new(false);

/// The app is the classic Outlook.
fn is_mail(e: &Entry) -> bool {
    e.program
        .as_deref()
        .is_some_and(|p| p.to_lowercase().ends_with("outlook.exe"))
}

/// The unread mail, asked every 4 seconds on a thread of its own (Outlook only while it runs, it is never started for
/// that); when some was read, its notifications may go.
fn watch_mail(waker: ui::Waker) {
    std::thread::Builder::new()
        .name("Mail".into())
        .spawn(move || {
            let mut watch = system::outlook::MailWatch::default();
            loop {
                let (changed, fewer) = watch.take(system::outlook::mail_now());
                if changed {
                    NEW_MAIL.store(watch.has_mail(), Ordering::Relaxed);
                    MAIL_CHANGED.store(true, Ordering::Relaxed);
                    waker.wake();
                }
                if fewer && REMOVE_READ_MAIL.load(Ordering::Relaxed) {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64);
                    system::outlook::remove_read_notifications(system::web::utc_to_local(now));
                }
                std::thread::sleep(Duration::from_secs(4));
            }
        })
        .ok();
}

/// Icons read at another size, by the file and the own picture of the pin.
pub type IconsAt = HashMap<(String, Option<String>), Option<Rc<Pixels>>>;

impl Look {
    /// `old` = its icons are used again.
    pub fn new(settings: Settings, entries: Vec<Entry>, scale: f32, old: Option<&Look>) -> Look {
        let sizes = Sizes::new(&settings);
        // sharp also when magnified
        let px = (sizes.icon * sizes.magnification * scale).round() as u32;
        let icon = |e: &Entry| {
            let known = old.and_then(|o| {
                let i = o
                    .entries
                    .iter()
                    .position(|k| k.icon == e.icon && k.own_icon == e.own_icon)?;
                o.icons[i].clone()
            });
            let read = || {
                let own = e.own_icon.as_ref();
                let own = own.and_then(|f| crate::own_picture::load(f, px));
                own.or_else(|| entry_icon(e, px)).map(Rc::new)
            };
            match known.filter(|k| k.w == px) {
                _ if e.kind != Kind::App => None,
                None => read(),
                known => known,
            }
        };
        let start_px = (sizes.system_icon * sizes.magnification * scale).round() as u32;
        let start_picture = (settings.start_icon_look == 4)
            .then(|| crate::own_picture::load(&settings.start_button_image, start_px))
            .flatten()
            .map(Rc::new);
        let look = Look {
            start_picture,
            icons: entries.iter().map(icon).collect(),
            icon_px: px,
            entries,
            settings,
            sizes,
            time: RefCell::default(),
            badge: Cell::default(),
            moon: Cell::default(),
        };
        if let Some(o) = old {
            look.keep_marks(o);
        }
        look.tick();
        look
    }

    /// The badge and the moon of the clock of `old`: a new look (a setting, an app) starts with them, so the dock is
    /// not built first without them and a moment later again, longer.
    pub fn keep_marks(&self, old: &Look) {
        let count = old.badge.get();
        self.badge
            .set(count.filter(|_| self.settings.show_notification_count));
        self.set_moon(old.moon.get());
    }

    /// True when the clock shows something else now.
    fn tick(&self) -> bool {
        let now = clock::now();
        let s = &self.settings;
        let new = (clock::time(s, &now), clock::date(s, &now));
        self.time.replace(new.clone()) != new
    }

    fn clock_styles(&self) -> [Style; 2] {
        let s = &self.settings;
        [
            Style::new(Font::Semibold, s.clock_font_size as f32, Align::Middle),
            Style::new(Font::Text, s.date_font_size as f32, Align::Middle),
        ]
    }

    /// `screen`: the width of the monitor in points, for a full-width dock.
    #[allow(clippy::too_many_arguments)]
    pub fn places(
        &self,
        gfx: &Gfx,
        tray: usize,
        arrow: bool,
        signs: &Signs,
        texts: [f32; 6],
        desks: usize,
        screen: f32,
    ) -> Places {
        let [lang, monitor, keys, usb, monitor_along, keys_along] = texts;
        // one under another at a side edge
        let side = crate::layout::vertical(&self.settings);
        let (status, status_thick) = if side {
            (signs.height(gfx), signs.thick(gfx))
        } else {
            (signs.width(gfx), 0.0)
        };
        let time = self.time.borrow();
        let [a, b] = self.clock_styles();
        let (ta, tb) = (gfx.measure(&time.0, a), gfx.measure(&time.1, b));
        let lines = if self.one_line_clock(&time.1) {
            ta + ONE_LINE_GAP + tb
        } else {
            ta.max(tb)
        };
        let clock = lines + 16.0 + self.moon_width() + self.badge_width(gfx);
        let slot = self.sizes.slot;
        let width = |e: &Entry| match e.kind {
            Kind::App => slot,
            Kind::Space => slot * 0.5,
            Kind::Line => 13.0,
        };
        let apps: Vec<f32> = self.entries.iter().map(width).collect();
        let content = Content {
            apps: &apps,
            tray,
            arrow,
            status,
            lang,
            usb,
            clock,
            screen,
            status_thick,
            monitor,
            keys,
            monitor_along,
            keys_along,
            desks,
        };
        places(&self.settings, &self.sizes, content)
    }

    /// The Start button in the look of the settings.
    fn start(&self, p: &Painter, c: &Palette) {
        let s = &self.settings;
        let mono = crate::own_picture::mono(s.accent_mode, c);
        let own = self.start_picture.as_deref();
        let (slot, size) = (self.sizes.slot, self.sizes.system_icon);
        crate::own_picture::start_icon(p, s.start_icon_look, own, slot, size, mono);
    }

    /// The icons read at `px` (a dock of a monitor with a bigger scale than the main one), kept in `known`.
    pub fn icons_at(&self, px: u32, known: &mut IconsAt) -> Vec<Option<Rc<Pixels>>> {
        self.entries
            .iter()
            .map(|e| {
                if e.kind != Kind::App {
                    return None;
                }
                let key = (e.icon.clone(), e.own_icon.clone());
                known
                    .entry(key)
                    .or_insert_with(|| {
                        let own = e.own_icon.as_ref();
                        let own = own.and_then(|f| crate::own_picture::load(f, px));
                        own.or_else(|| entry_icon(e, px)).map(Rc::new)
                    })
                    .clone()
            })
            .collect()
    }

    /// An icon, or a gap between icons, in a place of this size.
    fn app(&self, p: &Painter, i: usize, width: f32, height: f32, c: &Palette) {
        self.app_with(p, i, width, height, c, self.icons[i].as_ref());
    }

    /// As `app`, with the icon given.
    pub fn app_with(
        &self,
        p: &Painter,
        i: usize,
        width: f32,
        height: f32,
        c: &Palette,
        icon: Option<&Rc<Pixels>>,
    ) {
        let (slot, size) = (self.sizes.slot, self.sizes.icon);
        let place = Rect::new(0.0, 0.0, width, height);
        let e = &self.entries[i];
        if e.kind == Kind::Line {
            let long = slot * 0.6;
            // across the dock: lying in a side dock
            let r = if height < width {
                Rect::new((width - long) / 2.0, (height - 1.0) / 2.0, long, 1.0)
            } else {
                Rect::new((width - 1.0) / 2.0, (height - long) / 2.0, 1.0, long)
            };
            p.fill(r, 0.0, c.divider);
        }
        if e.kind != Kind::App {
            return;
        }
        let at = place.inset((slot - size) / 2.0);
        match icon {
            Some(icon) => p.picture(icon, at),
            None => p.glyph('\u{E737}', place, (size * 0.7).round(), c.text),
        }
        if let Some(icon) = e.windows.iter().find_map(|w| w.overlay.as_ref()) {
            let half = size * 0.5;
            if let Ok(picture) = icon_pixels(icon.get(), (half * 2.0) as u32) {
                let (x, y) = (at.x + half + 3.0, at.y + half + 3.0);
                p.picture(&picture, Rect::new(x, y, half, half));
            }
        } else if NEW_MAIL.load(Ordering::Relaxed) && is_mail(e) {
            // the overlay of Outlook goes to the hidden taskbar of Windows: the own envelope
            let d = size * 0.48;
            let badge = Rect::new(at.x + size - d + 3.0, at.y - 3.0, d, d);
            p.fill(badge, d / 2.0, c.accent);
            p.glyph('\u{E715}', badge, size * 0.26, Color(0xFFFF_FFFF));
        }
    }

    /// Behind the icons of windows that call for attention.
    fn attention(&self, p: &Painter, places: &Places) {
        for (r, e) in places.apps.iter().zip(&self.entries) {
            if e.flashing() {
                p.fill(r.inset(2.0), CONTROL_RADIUS, Color(0xB2F7_8C1E));
            }
        }
    }

    /// Which apps run, and how far they are.
    fn marks(
        &self,
        p: &Painter,
        places: &Places,
        starting: &HashMap<String, Instant>,
        c: &Palette,
    ) {
        for (r, e) in places.apps.iter().zip(&self.entries) {
            self.mark_of(p, *r, e, starting, c);
        }
    }

    /// The mark of an app (running, active, flashing, progress) at its icon `r`.
    fn mark_of(
        &self,
        p: &Painter,
        r: Rect,
        e: &Entry,
        starting: &HashMap<String, Instant>,
        c: &Palette,
    ) {
        // more windows of the app: a small dot beside its mark (the user picked it of 4 variants, 2026-12-17)
        let more = e.windows.len() > 1;
        // marks in a row along the edge, centred on the icon: (length, offset along the edge)
        let put = |w: f32, along: f32, color| {
            let place = match self.settings.dock_position {
                1 => Rect::new(r.x + 1.0, r.y + (r.h - w) / 2.0 + along, 3.0, w),
                2 => Rect::new(r.x + r.w - 4.0, r.y + (r.h - w) / 2.0 + along, 3.0, w),
                3 => Rect::new(r.x + (r.w - w) / 2.0 + along, r.y + 1.0, w, 3.0),
                _ => Rect::new(r.x + (r.w - w) / 2.0 + along, r.y + r.h - 4.0, w, 3.0),
            };
            p.fill(place, 1.5, color);
            place
        };
        let row = |ws: &[f32], color| {
            const GAP: f32 = 3.0;
            let total: f32 = ws.iter().sum::<f32>() + GAP * (ws.len() as f32 - 1.0);
            let mut at = -total / 2.0;
            for w in ws {
                put(*w, at + w / 2.0, color);
                at += w + GAP;
            }
        };
        let mark = |w: f32, color| {
            if more {
                row(&[w, 3.0], color)
            } else {
                row(&[w], color)
            }
        };
        let runs = !e.windows.is_empty() || starting.contains_key(e.key());
        if let Some(progress) = e.progress() {
            let mut done = put(self.sizes.icon, 0.0, c.text3);
            if done.h > done.w {
                done.h *= progress;
            } else {
                done.w *= progress;
            }
            p.fill(done, 1.5, c.accent);
        } else if !self.settings.show_running_indicator || !runs {
        } else if e.flashing() {
            mark(14.0, c.caution);
        } else if e.active() {
            mark(14.0, c.accent);
        } else {
            mark(5.0, c.text2);
        }
    }

    /// Its place stays while it is empty: the dock did not change its length whenever the last notification went.
    fn badge_width(&self, gfx: &Gfx) -> f32 {
        self.badge.get().map_or(0.0, |n| {
            // 8 before it, the tinted box (at least 22 wide), BADGE_AFTER after it (the
            // user, 2026-12-10: less room between the clock and the end of the dock)
            8.0 + BADGE_AFTER + (gfx.measure(&badge_text(n), BADGE) + 12.0).max(22.0)
        })
    }

    /// "One line" of the arrangement of the clock (`ClockLine` 1): with a date, on a dock along the bottom or the top.
    fn one_line_clock(&self, date: &str) -> bool {
        self.settings.clock_line == 1
            && !date.is_empty()
            && !crate::layout::vertical(&self.settings)
    }

    /// True when it changed.
    /// Do not disturb at the clock (only while this dock shows it); true when it changed.
    pub fn set_moon(&self, quiet: bool) -> bool {
        let on = quiet && self.settings.show_status_signs && moon_at_clock(&self.settings);
        self.moon.replace(on) != on
    }

    /// The room of the moon left of the clock: as big as the status icons (at least 12) and 10 before the time.
    fn moon_width(&self) -> f32 {
        if self.moon.get() {
            self.moon_size() + 10.0
        } else {
            0.0
        }
    }

    fn moon_size(&self) -> f32 {
        (self.settings.status_icon_size as f32).max(12.0)
    }

    pub fn set_badge(&self, badge: Option<usize>) -> bool {
        self.badge.replace(badge) != badge
    }

    fn clock(&self, p: &Painter, r: Rect, c: &Palette) {
        let badge = self.badge_width(p.gfx);
        let r = Rect::new(r.x, r.y, r.w - badge, r.h);
        let moon = self.moon_width();
        let r = if moon > 0.0 {
            // the moon left of the time and date, the clock after it (8 = half of the padding of the clock)
            let size = self.moon_size();
            let m = Rect::new(r.x + 8.0, r.y + (r.h - size) / 2.0, size, size);
            p.moon(m, c.text);
            Rect::new(r.x + moon, r.y, r.w - moon, r.h)
        } else {
            r
        };
        if let Some(n) = self.badge.get().filter(|&n| n > 0) {
            // a soft tint of the accent colour with the number in it
            let b = Rect::new(
                r.x + r.w,
                r.y + (r.h - 18.0) / 2.0,
                badge - 8.0 - BADGE_AFTER,
                18.0,
            );
            p.fill(b, CONTROL_RADIUS, c.accent.with_alpha(61));
            p.text(&badge_text(n), b, BADGE, c.accent);
        }
        let time = self.time.borrow();
        let [a, b] = self.clock_styles();
        let (ha, hb) = (a.size * 1.33, b.size * 1.33);
        if self.one_line_clock(&time.1) {
            // the time and the date side by side, the pair in the middle
            let (ta, tb) = (p.gfx.measure(&time.0, a), p.gfx.measure(&time.1, b));
            let x = r.x + (r.w - ta - ONE_LINE_GAP - tb) / 2.0;
            p.text(
                &time.0,
                Rect::new(x, r.y + (r.h - ha) / 2.0, ta, ha),
                a,
                c.text,
            );
            let at = Rect::new(x + ta + ONE_LINE_GAP, r.y + (r.h - hb) / 2.0, tb, hb);
            p.text(&time.1, at, b, c.text);
            return;
        }
        let top = r.y + (r.h - ha - hb) / 2.0;
        p.text(&time.0, Rect::new(r.x, top, r.w, ha), a, c.text);
        p.text(&time.1, Rect::new(r.x, top + ha, r.w, hb), b, c.text);
    }

    /// The strip of Show desktop: a line of 2 × 18 in its middle.
    fn desktop(&self, p: &Painter, r: Rect, c: &Palette) {
        let line = if r.w > r.h {
            Rect::new(r.x + (r.w - 18.0) / 2.0, r.y + (r.h - 2.0) / 2.0, 18.0, 2.0)
        } else {
            Rect::new(r.x + (r.w - 2.0) / 2.0, r.y + (r.h - 18.0) / 2.0, 2.0, 18.0)
        };
        p.fill(line, 0.0, c.divider);
    }

    /// A button after Start: a glyph, the Recycle Bin its icon of Windows.
    fn extra(&self, p: &Painter, extra: Extra, r: Rect, bin: Option<&Pixels>, c: &Palette) {
        let (glyph, size) = match extra {
            Extra::Search => ('\u{E721}', 18.0),
            Extra::TaskView => ('\u{E7C4}', 18.0),
            Extra::Downloads => ('\u{E896}', 20.0),
            Extra::Bin => {
                if let Some(icon) = bin {
                    let size = self.sizes.system_icon;
                    p.picture(icon, r.inset((r.w - size) / 2.0));
                    return;
                }
                ('\u{E74D}', 20.0)
            }
        };
        p.glyph(glyph, r, size, c.text);
    }

    /// The whole dock in one picture.
    #[cfg(test)]
    pub fn paint(
        &self,
        p: &Painter,
        places: &Places,
        hot: Option<Part>,
        signs: &Signs,
        gfx: &Gfx,
        c: &Palette,
    ) {
        if let Some(r) = hot.and_then(|h| place_of(places, h)) {
            p.fill(r, CONTROL_RADIUS, c.hover);
        }
        if let Some(r) = places.start {
            p.at(r.x, r.y, |p| self.start(p, c));
        }
        for (extra, r) in &places.buttons {
            self.extra(p, *extra, *r, None, c);
        }
        if let Some(r) = places.start_line {
            p.fill(r, 0.0, c.divider);
        }
        if let Some(r) = places.desktop {
            self.desktop(p, r, c);
        }
        self.attention(p, places);
        for (i, r) in places.apps.iter().enumerate() {
            p.at(r.x, r.y, |p| self.app(p, i, r.w, r.h, c));
        }
        self.marks(p, places, &HashMap::new(), c);
        if let Some(r) = places.status {
            signs.paint(p, gfx, r, c);
        }
        if let Some(r) = places.clock {
            self.clock(p, r, c);
        }
    }
}

fn place_of(p: &Places, part: Part) -> Option<Rect> {
    match part {
        Part::Start => p.start,
        Part::Extra(e) => p.buttons.iter().find(|b| b.0 == e).map(|b| b.1),
        Part::App(i) => p.apps.get(i).copied(),
        Part::Tray(i) => p.tray.get(i).copied(),
        Part::Arrow => p.arrow,
        Part::Status => p.status,
        Part::Lang => p.lang,
        Part::Usb => p.usb,
        Part::Clock => p.clock,
        Part::Desktop => p.desktop,
        Part::Desk(i) => p.desks.get(i).copied(),
    }
}

/// Which pop-up a press leaves open: the one its part toggles.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keep {
    Nothing,
    Control,
    Calendar,
    Start,
    Overflow,
    /// The menu of the part (the language, the drives, the system menu of the top bar).
    Menu,
}

/// A pinned app pressed with the left button.
#[derive(Clone, Copy)]
struct Drag {
    /// In the entries.
    entry: usize,
    /// None: a running app that is not pinned.
    pin: Option<usize>,
    from: f32,
    /// It moved far enough: a click no more.
    moving: bool,
    /// A part of the dock moved in edit mode instead of a pin.
    part: Option<&'static str>,
    /// The slot the other icons made room at (`apps::drag_place`).
    slot: Option<usize>,
}

/// The mouse moves this far before an icon is dragged.
const DRAG_START: f32 = 6.0;
/// A dragged icon is this much bigger (held above the others).
const DRAG_LIFT: f32 = 1.1;
/// The other icons glide aside, and the one let go to its place, in this many ms (× the speed of the animations).
const DRAG_GLIDE: f32 = 180.0;

/// An item of the menu of the Start button: its text, glyph and what it does.
type Tool = (&'static str, char, Box<dyn Fn()>);

/// The drawn parts of the window.
/// The window going to a new place: from where, to where, since when, and whether it took over a running animation.
#[derive(Clone, Copy)]
struct Moving {
    from: RECT,
    to: RECT,
    since: Instant,
    retarget: bool,
}

struct Layers {
    places: Places,
    highlight: Layer,
    /// As wide as the dock, like the two below.
    attention: Layer,
    /// The attention pulses: only while a window calls (an animation that never ends made Windows compose the screen
    /// on every frame, 2026-12-09).
    pulsing: Cell<bool>,
    start: Option<Layer>,
    /// The buttons after Start and the line after them.
    buttons: Vec<Layer>,
    apps: Vec<Layer>,
    /// The mark under each app (running, active): it moves with its icon.
    app_marks: Vec<Layer>,
    marks: Layer,
    /// Where each part and app was put (pixels in the window), by a name that stays from one building to the next: the
    /// next building glides them from there.
    glide: Vec<(String, Vector2)>,
    /// Where a dragged icon goes.
    line: Layer,
    /// The tray icons and the arrow.
    tray: Layer,
    status: Option<Layer>,
    lang: Option<Layer>,
    usb: Option<Layer>,
    clock: Option<Layer>,
    monitor: Option<Layer>,
    keys: Option<Layer>,
    desks: Option<Layer>,
}

/// The notification area in place of the one of Windows.
/// The own updates: what a check found, what came from its thread, when the next check is due, what the update does
/// now ("Downloading HeMiDock 2.0.1…") and whether the installer runs (the dock ends).
#[derive(Default)]
pub struct OwnUpdate {
    found: RefCell<Option<crate::updater::Release>>,
    came: std::sync::Arc<std::sync::Mutex<Option<Option<crate::updater::Release>>>>,
    due: RefCell<Option<Instant>>,
    busy: std::sync::Arc<std::sync::Mutex<String>>,
    quit: std::sync::Arc<AtomicBool>,
}

pub struct TrayParts {
    pub tray: Rc<Tray>,
    overflow: Rc<Overflow>,
    clicks: Clicks,
    /// Identifiers of the icons outside the arrow.
    pins: RefCell<Vec<String>>,
    /// The order of the icons under the arrow (`tray-hidden.json`).
    hidden: RefCell<Vec<String>>,
}

pub struct Dock {
    me: OnceCell<Weak<Dock>>,
    preview: Rc<Preview>,
    watch: Rc<Watch>,
    control: Rc<Control>,
    recent: shell::recent::Recent,
    /// When the notifications were looked at last (100 ns since 1601); newer ones are counted at the clock.
    seen: Cell<i64>,
    seen_file: PathBuf,
    calendar: Rc<Calendar>,
    signs: RefCell<Signs>,
    language: RefCell<Option<Language>>,
    tray: RefCell<Option<Rc<TrayParts>>>,
    items: RefCell<Rc<Items>>,
    tip: Rc<Tooltip>,
    info: Rc<Info>,
    /// The number of items in the Recycle Bin and its icon.
    bin: RefCell<(i64, Option<Rc<Pixels>>)>,
    /// Seconds of the timer, for what is looked at every few seconds.
    ticks: Cell<u32>,
    /// Start was drawn in advance.
    start_warm: Cell<bool>,
    /// Before the window: it goes first.
    bar: AppBar,
    taskbar: RefCell<Option<Rc<HiddenTaskbar>>>,
    window: Rc<Window>,
    menu: Rc<Menu>,
    /// A press on the language or the drives closed their open menu: the click does not open it again.
    menu_closed: Cell<bool>,
    /// When the dock last got the press of a button itself (the press seen by `outside` is then not needed).
    last_down: Cell<Option<Instant>>,
    start: Rc<Start>,
    spotlight: Rc<Spotlight>,
    settings_window: Rc<crate::settings::window::SettingsWindow>,
    guide: Rc<crate::guide::Guide>,
    /// Asks for a name.
    prompt: Rc<crate::prompt::Prompt>,
    /// Light and dark Windows by the sun or at own times.
    theme: crate::theme_schedule::ThemeSchedule,
    /// The Win key and its shortcuts, while the dock is in place of the taskbar.
    keys: Option<Hook>,
    tasks: Tasks,
    known: Known,
    pins: RefCell<Vec<Pin>>,
    /// Where changed pins are written.
    save: Option<PathBuf>,
    /// Where the files are read from.
    folder: PathBuf,
    /// The top bar, while it is on.
    top_bar: RefCell<Option<Rc<top_bar::TopBar>>>,
    /// The docks of the other monitors (`DockAllMonitors`).
    seconds: RefCell<Vec<Rc<second::SecondDock>>>,
    /// The virtual desktops.
    desks: RefCell<shell::virtual_desktops::Desktops>,
    /// The clock the notifications of Windows went to last.
    toast_anchor: Cell<Option<shell::toasts::Anchor>>,
    /// What HeMi Launcher found, read every 30 s (when, and the list).
    app_updates: RefCell<(Option<Instant>, Vec<String>)>,
    /// The own updates of the production build (without HeMi Launcher).
    own_update: OwnUpdate,
    /// Restart or Shut down of the search after its first Enter, and when.
    quick_armed: RefCell<Option<(String, Instant)>>,
    /// The weather among the status icons, and what a reading brings (from its thread).
    weather: RefCell<WeatherState>,
    weather_came: WeatherCame,
    /// Pins that lead nowhere (`programs::gone`, small letters): those of the last look, and those a look in the
    /// background found now. A pin goes only when two looks two minutes apart found it gone.
    doubtful: RefCell<HashSet<String>>,
    gone_came: GoneCame,
    /// The system monitor: its readings, the last one, and the texts in the dock with Caps / Num Lock.
    monitor_sampler: RefCell<system::monitor::Monitor>,
    sample: Cell<system::monitor::Sample>,
    monitor_text: RefCell<String>,
    /// The removable drives connected now.
    removable: RefCell<Vec<system::drives::Device>>,
    keys_text: RefCell<String>,
    /// Windows of a workspace being opened that have not come yet, how long they have been awaited, and the windows
    /// placed already.
    pending: RefCell<(Vec<config::workspaces::Place>, u32, Vec<isize>)>,
    /// Apps started from here that have no window yet.
    starting: RefCell<HashMap<String, Instant>>,
    /// The mouse button is down there.
    pressed: Cell<Option<Part>>,
    /// A tray icon just clicked: no tip over the menu of its app until the mouse moves to another part.
    tip_quiet: Cell<Option<Part>>,
    drag: Cell<Option<Drag>>,
    /// An icon of the notification area pressed or dragged.
    tray_drag: Cell<Option<tray_drag::TrayDrag>>,
    /// While an icon of the area is dragged: how far each icon is moved along now, where it goes and how fast (they
    /// glide).
    tray_shift: RefCell<Vec<(f32, f32, f32)>>,
    /// A dragged tray icon is over the arrow (it goes under it): the arrow is highlighted.
    tray_on_arrow: Cell<bool>,
    /// An icon dragged out of the window of the hidden icons is over the area: it has a place of its own there.
    tray_incoming: Cell<bool>,
    /// A dragged tray icon is on the arrow: the window of the hidden icons opens in a moment.
    tray_arrow_wait: Cell<bool>,
    /// The dragged tray icon was off the arrow since the drag started (only then does the arrow open the window).
    tray_arrow_left: Cell<bool>,
    /// A tray icon was clicked (with this button): its app may show a menu, which the next press on the dock closes.
    app_menu: Cell<Option<Button>>,
    /// A dragged tray icon flying to its place: not drawn until it arrived.
    tray_landing: RefCell<Option<String>>,
    /// Edit mode: a grip or an empty place of the dock held.
    sizing: Cell<Option<sizing::Sizing>>,
    /// Icons of web pins that came from their sites: the shortcut and its picture.
    web_icons: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
    /// The running apps that are not pinned, in the order they were dragged to (their programs, for this run).
    running_order: RefCell<Vec<String>>,
    /// `--cycle`: the step of the rounds that comes next.
    cycle: Cell<Option<u32>>,
    /// An update comes soon.
    waiting: Cell<bool>,
    look: RefCell<Rc<Look>>,
    layers: RefCell<Option<Rc<Layers>>>,
    hot: Cell<Option<Part>>,
    /// The highlight under the mouse on the small parts (notification area, status, clock …) comes and goes gradually.
    fade: Fade<Part>,
    /// The parts whose highlight fades now and is drawn into their layer: only those layers are drawn with each step
    /// (all of them were, 296 drawings a second while the mouse went along the icons, 2026-12-09).
    fading: RefCell<Vec<Part>>,
    /// The wave of bigger icons follows the mouse.
    magnifying: Cell<bool>,
    /// The place the window has now (also in the middle of an animation) and the animation of its place.
    shown_rect: Cell<Option<RECT>>,
    moving: Cell<Option<Moving>>,
    /// Since when the icons grow or shrink softly (the wave began or ended), none while they follow the mouse.
    zoom_soft: Cell<Option<Instant>>,
    monitor: Option<POINT>,
    full_screen: RefCell<FullScreen>,
    /// An app is full screen: the dock is away.
    away_full: Cell<bool>,
    /// Auto-hide: away, and how long the mouse has been away from it.
    away_hidden: Cell<bool>,
    /// Shown for the first time (see `FIRST`).
    first_shown: Cell<bool>,
    /// The looks at the glass after the start done so far (`check_glass`).
    glass_checks: Cell<usize>,
    /// When it was made and when its place changed last: for the first showing.
    made: Instant,
    resized: Cell<Instant>,
    /// The monitors changed: the next of the later placings (`SETTLE_MS`).
    settle: Cell<usize>,
    mouse_away: Cell<u32>,
}

/// The wave of the magnification begins and ends in this many ms (× the speed of the animations).
const ZOOM_SOFT: f32 = 160.0;
/// While the icons follow the mouse each step is smoothed over this many ms.
const ZOOM_FOLLOW: f32 = 45.0;
const TICK: usize = 1;
/// A press of the mouse seen by `outside` while a pop-up is open.
const OUTSIDE: usize = 11;
/// A frame of the animation of the place of the window.
const MOVE: usize = 10;
/// Draws the small parts again while their highlight under the mouse changes.
const FADE_TIMER: usize = 9;
/// The windows of a workspace being opened are looked for.
const WORKSPACE: usize = 6;
/// Many changes come at once: they are shown together.
const SOON: usize = 2;
/// Looks whether the dock can be shown for the first time: once the state was read and its size stayed the same for
/// `FIRST_STILL`, at the latest after `FIRST_LATEST` (the tray icons come one by one after the start).
const FIRST: usize = 12;
/// A frame of the tray icons gliding aside for a dragged one.
const TRAY_GLIDE: usize = 13;
/// A dragged tray icon held on the arrow opens the window of the hidden icons.
const TRAY_ARROW: usize = 15;
/// The clock, at the start of each second.
const CLOCK: usize = 16;

/// Milliseconds to the next full second of the clock of Windows (a little after it; never so short that the timer
/// would become a timer of the frames, `Window::timer`).
fn to_next_second() -> u32 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (1000 - now.subsec_millis() + 5).max(40)
}
/// Looks whether the glass of the dock came (`check_glass`).
const GLASS: usize = 14;
/// When the glass is looked at: after the dock was shown the first time, then that much later each time (ms).
const GLASS_CHECKS: [u32; 3] = [3_000, 7_000, 20_000];
/// How many times the dock starts again for its glass.
const GLASS_RESTARTS: usize = 2;
/// How long they glide (× the speed of the animations).
const TRAY_GLIDE_MS: f32 = 200.0;
const FIRST_STILL: Duration = Duration::from_millis(300);
const FIRST_LATEST: Duration = Duration::from_millis(1500);
/// The mouse rests on an icon.
const PREVIEW: usize = 3;
/// The mouse left the icon of the preview.
const HIDE: usize = 4;
/// Auto-hide looks at the mouse.
const AUTO_HIDE: usize = 5;
const AUTO_HIDE_MS: u32 = 150;
/// `--cycle`: the next step of the rounds.
const CYCLE: usize = 7;
/// The monitors changed: the docks are placed again a few times.
const SETTLE: usize = 8;
/// Windows changes the monitors in steps (the work area, the scaling, the bars of other apps come later): placed only
/// at once, a dock stayed where the old monitor had its edge (again after 0.3, 1, 2.5 and 5 s).
const SETTLE_MS: [u32; 4] = [300, 1000, 2500, 5000];
/// The rounds of `--cycle`, each opens and closes Start, the control center and the calendar.
const CYCLE_ROUNDS: u32 = 24;

impl Dock {
    /// On the monitor with the point, or on the main one.
    pub fn new(
        ui: &Rc<Ui>,
        settings: Settings,
        pins: Vec<Pin>,
        folder: &Path,
        save: Option<PathBuf>,
        monitor: Option<POINT>,
        taskbar: Option<HiddenTaskbar>,
    ) -> Result<Rc<Dock>> {
        let (_, scale) = monitor_work_area(monitor);
        let window = Window::new(ui, crate::TITLE, WindowKind::Bar)?;
        let waker = window.waker();
        let tasks = Tasks::new(move || waker.wake())?;
        let watch = Rc::new(Watch::new(move || waker.wake()));
        let start = Start::new(ui, folder, save.as_deref())?;
        // the virtual desktops: Windows tells when they change
        let desks_waker = window.waker();
        shell::virtual_desktops::watch(move || desks_waker.wake());
        watch_mail(window.waker());
        apply_keys(&settings);
        // the quick search has a shortcut by default, so the hook is always on; only in place of
        // the taskbar while this is a test
        let keys = taskbar
            .is_some()
            .then(|| {
                let waker = window.waker();
                Hook::new(move || waker.wake()).ok()
            })
            .flatten();
        let known = Known::default();
        let entries = apps::entries(&pins, tasks.list(), &known);
        let dock = Rc::new(Dock {
            me: OnceCell::new(),
            preview: Preview::new(ui)?,
            control: Control::new(ui, watch.clone())?,
            recent: shell::recent::Recent::default(),
            seen: Cell::new(read_seen(&folder.join(SEEN_FILE))),
            seen_file: folder.join(SEEN_FILE),
            calendar: Calendar::new(ui, folder, save.as_deref())?,
            watch,
            signs: RefCell::default(),
            language: RefCell::default(),
            tray: RefCell::default(),
            items: RefCell::default(),
            tip: Tooltip::new(ui)?,
            info: Info::new(ui)?,
            bin: RefCell::new((-2, None)),
            ticks: Cell::default(),
            start_warm: Cell::default(),
            bar: AppBar::new(window.hwnd()),
            taskbar: RefCell::new(taskbar.map(Rc::new)),
            window,
            menu: Menu::new(ui)?,
            menu_closed: Cell::default(),
            last_down: Cell::default(),
            spotlight: Spotlight::new(ui, start.clone())?,
            theme: crate::theme_schedule::ThemeSchedule::start(),
            settings_window: crate::settings::window::SettingsWindow::new(ui)?,
            guide: crate::guide::Guide::new(ui)?,
            prompt: crate::prompt::Prompt::new(ui)?,
            start,
            keys,
            look: RefCell::new(Rc::new(Look::new(settings, entries, scale, None))),
            tasks,
            known,
            pins: RefCell::new(pins),
            save,
            folder: folder.to_path_buf(),
            top_bar: RefCell::default(),
            seconds: RefCell::default(),
            desks: RefCell::new(shell::virtual_desktops::read()),
            quick_armed: RefCell::default(),
            app_updates: RefCell::default(),
            own_update: OwnUpdate::default(),
            toast_anchor: Cell::default(),
            weather: RefCell::default(),
            weather_came: WeatherCame::default(),
            doubtful: RefCell::default(),
            gone_came: GoneCame::default(),
            monitor_sampler: RefCell::default(),
            sample: Cell::default(),
            monitor_text: RefCell::default(),
            removable: RefCell::default(),
            keys_text: RefCell::default(),
            pending: RefCell::default(),
            starting: RefCell::default(),
            pressed: Cell::default(),
            tip_quiet: Cell::default(),
            drag: Cell::default(),
            tray_drag: Cell::default(),
            tray_shift: RefCell::default(),
            tray_on_arrow: Cell::default(),
            tray_incoming: Cell::default(),
            tray_arrow_wait: Cell::default(),
            tray_arrow_left: Cell::default(),
            app_menu: Cell::default(),
            tray_landing: RefCell::default(),
            sizing: Cell::default(),
            web_icons: Default::default(),
            running_order: RefCell::default(),
            cycle: Cell::default(),
            waiting: Cell::default(),
            layers: RefCell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            fading: RefCell::default(),
            magnifying: Cell::default(),
            shown_rect: Cell::default(),
            moving: Cell::default(),
            zoom_soft: Cell::default(),
            monitor,
            full_screen: RefCell::default(),
            away_full: Cell::default(),
            away_hidden: Cell::default(),
            first_shown: Cell::default(),
            glass_checks: Cell::default(),
            made: Instant::now(),
            resized: Cell::new(Instant::now()),
            settle: Cell::default(),
            mouse_away: Cell::default(),
        });
        let weak: Weak<Dock> = Rc::downgrade(&dock);
        let _ = dock.me.set(weak.clone());
        let (has, set) = (weak.clone(), weak.clone());
        dock.start.set_taskbar(crate::start::TaskbarPins {
            has: Box::new(move |key| has.upgrade().is_some_and(|d| d.has_pin(key))),
            set: Box::new(move |key, on| {
                if let Some(Err(e)) = set.upgrade().map(|d| d.pin_from_start(key, on)) {
                    crate::diag::error("dock", &e.to_string());
                }
            }),
        });
        let planned = weak.clone();
        let text = dock.look().settings.planned_shutdown.clone();
        dock.control.restore_shutdown(&text, move |text| {
            if let Some(d) = planned.upgrade()
                && let Err(e) = d.change_settings(|s| s.planned_shutdown = text)
            {
                crate::diag::error("dock", &e.to_string());
            }
        });
        let changes = weak.clone();
        dock.control.set_on_change(move |change| {
            if let Some(d) = changes.upgrade()
                && let Err(e) = d.change_settings(change)
            {
                crate::diag::error("dock", &e.to_string());
            }
        });
        dock.settings_window.set_folder(dock.save.clone());
        let icons = weak.clone();
        dock.settings_window.set_tray_source(move || {
            let tray = icons.upgrade().and_then(|d| d.tray());
            tray.map(|t| t.tray.icons().into_iter().map(|i| i.path).collect())
                .unwrap_or_default()
        });
        let spaces = weak.clone();
        dock.settings_window.set_spaces_source(move || {
            spaces
                .upgrade()
                .map(|d| d.workspaces().into_iter().map(|w| w.0).collect())
                .unwrap_or_default()
        });
        let acts = weak.clone();
        dock.settings_window.set_on_space(move |action| {
            use crate::settings::window::SpaceAction;
            let Some(d) = acts.upgrade() else {
                return;
            };
            match action {
                SpaceAction::New => {
                    if let Err(e) = d.ask_workspace() {
                        crate::diag::error("workspace", &e.to_string());
                    }
                }
                SpaceAction::Load(name) => d.open_workspace(&name),
                SpaceAction::Save(name) => d.save_workspace(&name),
                SpaceAction::Pin(name) => d.pin_workspace(&name),
                SpaceAction::Remove(name) => d.delete_workspace(&name),
            }
        });
        let windows = weak.clone();
        dock.settings_window.set_apps_source(move || {
            let Some(d) = windows.upgrade() else {
                return vec![];
            };
            // the file names of the apps with an open window, by the name
            let mut apps: Vec<String> = vec![];
            for e in &d.look().entries {
                for w in &e.windows {
                    let name = std::path::Path::new(&w.program).file_name();
                    let name = name.map(|n| n.to_string_lossy().into_owned());
                    if let Some(name) =
                        name.filter(|n| !apps.iter().any(|a| a.eq_ignore_ascii_case(n)))
                    {
                        apps.push(name);
                    }
                }
            }
            apps.sort_by_key(|a| a.to_lowercase());
            apps
        });
        let changes = weak.clone();
        dock.start.set_on_change(move |change| {
            if let Some(d) = changes.upgrade()
                && let Err(e) = d.change_settings(change)
            {
                crate::diag::error("dock", &e.to_string());
            }
        });
        let sizes = weak.clone();
        dock.calendar.set_on_change(move |change| {
            if let Some(d) = sizes.upgrade()
                && let Err(e) = d.change_settings(change)
            {
                crate::diag::error("dock", &e.to_string());
            }
        });
        let opens = weak.clone();
        dock.start.set_on_settings(move || {
            if let Some(d) = opens.upgrade()
                && let Err(e) = d.open_settings(Some("start"))
            {
                crate::diag::error("dock", &e.to_string());
            }
        });
        let (finds, opens) = (weak.clone(), weak.clone());
        dock.start.set_dock_settings(crate::start::DockSettings {
            find: Box::new(move |query| {
                finds.upgrade().map_or(vec![], |d| {
                    let s = d.look().settings.clone();
                    d.settings_window.find(&s, query)
                })
            }),
            open: Box::new(move |key| {
                if let Some(d) = opens.upgrade() {
                    let s = d.look().settings.clone();
                    if let Err(e) = d.settings_window.open_found(&s, key) {
                        crate::diag::error("dock", &e.to_string());
                    }
                }
            }),
            controls: Box::new({
                let weak = weak.clone();
                move |text| weak.upgrade().map_or(vec![], |d| d.quick_controls(text))
            }),
            run: Box::new({
                let weak = weak.clone();
                move |id| weak.upgrade().is_none_or(|d| d.run_quick(id))
            }),
            set: Box::new({
                let weak = weak.clone();
                move |id, hit| {
                    if let Some(d) = weak.upgrade() {
                        d.control.quick_set(id, hit);
                    }
                }
            }),
        });
        let files = weak.clone();
        dock.settings_window.set_on_file(move |action| {
            if let Some(d) = files.upgrade()
                && let Err(e) = d.settings_file(action)
            {
                crate::diag::error("settings file", &e.to_string());
            }
        });
        let changes = weak.clone();
        dock.settings_window.set_on_change(move |change| {
            if let Some(d) = changes.upgrade()
                && let Err(e) = d.change_settings(change)
            {
                crate::diag::error("dock", &e.to_string());
            }
        });
        let changes = weak.clone();
        dock.guide.set_on_change(move |change| {
            if let Some(d) = changes.upgrade()
                && let Err(e) = d.change_settings(change)
            {
                crate::diag::error("dock", &e.to_string());
            }
        });
        let guide = weak.clone();
        dock.settings_window.set_on_guide(move || {
            if let Some(d) = guide.upgrade()
                && let Err(e) = d.open_guide()
            {
                crate::diag::error("setup guide", &e.to_string());
            }
        });
        dock.window.set_handler(weak);
        // files and links dropped from other programs
        let drops: Weak<dyn DropHandler> = Rc::downgrade(&dock) as Weak<Dock>;
        if let Err(e) = dock.window.accept_drops(drops) {
            crate::diag::error("drop", &e.to_string());
        }
        dock.apply_look();
        dock.apply_zones();
        dock.theme.apply(&dock.look().settings);
        // shown once the state was read (the badge at the clock, the status icons) and the tray icons came: not drawn
        // first shorter and a moment later longer (see `FIRST`)
        dock.build()?;
        dock.window.timer(FIRST, 100);
        dock.window.timer(TICK, 1000);
        dock.window.timer(CLOCK, to_next_second());
        crate::diag::watch_ui(dock.window.hwnd().0 as isize);
        Ok(dock)
    }

    /// Takes the tray icons over from Explorer.
    pub fn start_tray(&self, pins: Vec<String>, hidden: Vec<String>) -> Result<()> {
        let waker = self.window.waker();
        let tray = Rc::new(Tray::new(&self.tasks, move || waker.wake())?);
        *self.tray.borrow_mut() = Some(Rc::new(TrayParts {
            overflow: Overflow::new(self.window.ui(), tray.clone())?,
            tray,
            clicks: Clicks::default(),
            pins: RefCell::new(pins),
            hidden: RefCell::new(hidden),
        }));
        // an icon of the window of the hidden icons dragged out, or Ctrl + clicked
        let me = self.me.get().cloned().unwrap_or_default();
        if let Some(t) = self.tray() {
            t.overflow.set_on_out(move |icon, at| {
                match me.upgrade().map(|d| d.hidden_icon_out(&icon, at)) {
                    Some(Ok(taken)) => taken,
                    Some(Err(e)) => {
                        crate::diag::error("tray", &e.to_string());
                        false
                    }
                    None => false,
                }
            });
            let me = self.me.get().cloned().unwrap_or_default();
            t.overflow.set_on_drag(move |icon, at| {
                if let Some(Err(e)) = me.upgrade().map(|d| d.hidden_icon_over(&icon, at)) {
                    crate::diag::error("tray", &e.to_string());
                }
            });
            let me = self.me.get().cloned().unwrap_or_default();
            t.overflow.set_on_order(move |icons| {
                if let Some(d) = me.upgrade() {
                    d.order_hidden(&icons);
                }
            });
        }
        self.update_tray()
    }

    fn tray(&self) -> Option<Rc<TrayParts>> {
        self.tray.borrow().clone()
    }

    fn items(&self) -> Rc<Items> {
        self.items.borrow().clone()
    }

    fn read_tray(&self, scale: f32) {
        if let Some(t) = self.tray() {
            let look = self.look();
            let px = (look.sizes.tray_icon * scale).round() as u32;
            // the icon of Windows Security goes only while the shield shows its state (Defender on or no
            // antivirus at all); with another antivirus it stays in the area
            let antivirus = self.watch.last().antivirus;
            let apart =
                look.settings.show_security && antivirus.is_some_and(|a| a.defender || a.none);
            let new = Items::new(
                &t.tray,
                &look.settings,
                apart,
                (&t.pins.borrow(), &t.hidden.borrow()),
                px,
                &self.items(),
            );
            if crate::diag::on() {
                // which icons there are and why one is not shown (the shield of Windows Security on the laptop of the
                // user): the file of the program and the GUID only
                let icons: Vec<String> = t
                    .tray
                    .icons()
                    .iter()
                    .map(|i| {
                        let file = crate::diag::file_name(&i.path);
                        let file = if file.is_empty() {
                            "<no program>"
                        } else {
                            file
                        };
                        let shown = i.shown(look.settings.show_status_signs, apart);
                        format!("{file} {} hidden={} shown={shown}", i.guid_text(), i.hidden)
                    })
                    .collect();
                let head = format!("antivirus {antivirus:?}, shield apart {apart}, icons");
                crate::diag::changed_list("Tray", &head, &icons);
            }
            *self.items.borrow_mut() = Rc::new(new);
        }
    }

    fn update_tray(&self) -> Result<()> {
        let count = |i: &Items| (i.pinned.len(), i.hidden.is_empty());
        let old = self.items();
        crate::diag::step(
            || "reading the tray".into(),
            || self.read_tray(self.window.scale()),
        );
        let new = self.items();
        if let Some(t) = self.tray() {
            t.overflow.update(&new.hidden);
        }
        if count(&new) != count(&old) {
            self.build()
        } else if new.same_pictures(&old) {
            // the icons are read every second: drawn only when one changed
            Ok(())
        } else {
            self.draw_tray()
        }
    }

    fn soon(&self) {
        // not again and again: the timer would start from the beginning each time
        if !self.waiting.replace(true) {
            self.window.timer(SOON, 30);
        }
    }

    fn update_apps(&self) -> Result<()> {
        let old = self.look();
        let mut new = apps::entries(&self.pins.borrow().clone(), self.tasks.list(), &self.known);
        apps::order_running(&mut new, &self.running_order.borrow());
        if crate::diag::on() {
            // the windows that are not on the taskbar and why (a running app missing in the dock)
            crate::diag::changed_list("Windows left out", "windows", &shell::tasks::left_out());
        }
        if new == old.entries {
            return Ok(());
        }
        if crate::diag::on() {
            let apps: Vec<String> = new
                .iter()
                .filter(|e| e.kind == apps::Kind::App)
                .map(|e| {
                    let windows: Vec<String> = e
                        .windows
                        .iter()
                        .map(|w| format!("{:X} {}", w.handle, crate::diag::file_name(&w.program)))
                        .collect();
                    let pin = if e.pin.is_some() { "pinned " } else { "" };
                    format!(
                        "{pin}{} [{}]",
                        crate::diag::file_name(&e.icon),
                        windows.join(", ")
                    )
                })
                .collect();
            crate::diag::changed_list("Apps", "apps", &apps);
        }
        let has_window = |key: &String| new.iter().any(|e| e.key() == key && !e.windows.is_empty());
        self.starting.borrow_mut().retain(|key, _| !has_window(key));
        let calls = |e: &Entry| {
            let already = |o: &Entry| o.flashing() && o.same_icon(e);
            e.flashing() && !old.entries.iter().any(already)
        };
        let calling: Vec<usize> = (0..new.len()).filter(|&i| calls(&new[i])).collect();
        let pairs = old.entries.iter().zip(&new);
        let same = old.entries.len() == new.len() && pairs.clone().all(|(a, b)| a.same_icon(b));
        let picture = |e: &Entry| e.windows.iter().find_map(|w| w.overlay.clone());
        let other = pairs.map(|(a, b)| picture(a) != picture(b));
        let redraw: Vec<bool> = other.collect();
        let scale = self.window.scale();
        let look = crate::diag::step(
            || "reading the icons of the apps".into(),
            || Look::new(old.settings.clone(), new, scale, Some(&old)),
        );
        *self.look.borrow_mut() = Rc::new(look);
        if same {
            for i in (0..redraw.len()).filter(|&i| redraw[i]) {
                self.draw_app(i)?;
            }
            self.draw_marks()?;
        } else {
            self.build()?;
        }
        self.update_preview(&old.entries)?;
        calling.into_iter().try_for_each(|i| self.hop(i))
    }

    fn draw_app(&self, i: usize) -> Result<()> {
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let (ui, look) = (self.window.ui(), self.look());
        let (layer, r) = (&l.apps[i], l.places.apps[i]);
        layer.draw(ui, |p| look.app(p, i, r.w, r.h, &ui.palette()))?;
        self.redraw_seconds();
        Ok(())
    }

    /// A setting changed here (a shortcut): the dock takes it at once; written only into the test copy.
    fn read_icons_again(&self) -> Result<()> {
        let old = self.look();
        let (_, scale) = monitor_work_area(self.monitor());
        let new = Look::new(old.settings.clone(), old.entries.clone(), scale, None);
        new.keep_marks(&old);
        *self.look.borrow_mut() = Rc::new(new);
        for d in self.seconds.borrow().iter() {
            d.forget_icons();
        }
        crate::diag::write("Dock", "the icons read again a minute after the start");
        self.build()
    }

    fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<()> {
        let old = self.look();
        let mut s = old.settings.clone();
        change(&mut s);
        if s.language != old.settings.language {
            crate::language::changed(s.language);
        }
        crate::diag::settings_changed(&old.settings, &s);
        crate::diag::apply(s.debug_mode, self.save.as_deref());
        if let Some(folder) = &self.save
            && let Err(e) = std::fs::write(folder.join("settings.json"), s.to_json())
        {
            crate::diag::error("settings.json", &e.to_string());
        }
        let (_, scale) = monitor_work_area(self.monitor());
        let new = Look::new(s, old.entries.clone(), scale, Some(&old));
        *self.look.borrow_mut() = Rc::new(new);
        self.apply_zones();
        self.apply_look();
        self.theme.apply(&self.look().settings);
        apply_keys(&self.look().settings);
        // the icons of the notification area: switched off or some of them hidden for good
        self.read_tray(self.window.scale());
        if let Some(t) = self.tray() {
            t.overflow.update(&self.items().hidden);
        }
        if self.settings_window.shown() {
            self.settings_window.update(&self.look().settings)?;
        }
        if self.guide.shown() {
            self.guide.update(&self.look().settings)?;
        }
        self.build()
    }

    /// The menu of the settings file. Everything is written only into the test copy: without it the export still
    /// works, the rest changes nothing.
    fn settings_file(&self, action: crate::settings::window::FileAction) -> Result<()> {
        use crate::settings::window::FileAction;
        use crate::{dialogs, settings_file};
        let owner = self.settings_window.hwnd();
        let folder = self.save.clone();
        let profile = std::env::var("USERPROFILE").unwrap_or_default();
        let at = settings_file::Places {
            app: folder.as_deref(),
            profile: &profile,
        };
        let types = ("HeMiDock", "*.json");
        match action {
            // the folder of the app (%AppData%\HeMi\HeMiDock, with Config, Logs and the program), not Config alone
            // (the user, 2026-12-11)
            FileAction::Folder => {
                if let Some(f) = &folder {
                    let app = f.parent().unwrap_or(f);
                    programs::open("explorer.exe", &format!("\"{}\"", app.display()), false);
                }
            }
            FileAction::Export => {
                let Some(file) = dialogs::save_file(owner, types, "HeMiDock-settings", "json")
                else {
                    return Ok(());
                };
                let (start, own) = self.start.pins_and_own();
                let s = &self.look().settings;
                let text = settings_file::export(s, &self.pins.borrow(), &start, &own, &at);
                if let Err(e) = std::fs::write(&file, text) {
                    crate::diag::error("export", &e.to_string());
                }
            }
            FileAction::Import => {
                let Some(file) = dialogs::open_file(owner, types) else {
                    return Ok(());
                };
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let title = t("Import settings");
                if !self.look().settings.clone().apply_json(&text) {
                    dialogs::info(
                        owner,
                        title,
                        t("This file does not contain HeMiDock settings."),
                    );
                    return Ok(());
                }
                let value: serde_json::Value =
                    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
                // pinned apps in the file start programs: the user sees which ones before they are taken over
                let mut pins = false;
                if settings_file::has_pins(&value) {
                    let list = settings_file::describe(&value, &at);
                    let (yes, no) = if logic::text::is_czech() {
                        ("Ano", "Ne")
                    } else {
                        ("Yes", "No")
                    };
                    let question = format!(
                        "{}\n\n{}\n\n{yes}: {}\n{no}: {}",
                        t(
                            "The file also contains pinned apps. They replace your current pins of the dock and Start and will start these programs and paths:"
                        ),
                        if list.is_empty() { "–" } else { &list },
                        t("Import with pinned apps"),
                        t("Settings only"),
                    );
                    match dialogs::choose(owner, title, &question) {
                        Some(with) => pins = with,
                        None => return Ok(()),
                    }
                }
                self.change_settings(|s| {
                    s.apply_json(&text);
                })?;
                if pins {
                    let imported = settings_file::pins_of(&value, &at);
                    for (path, bytes) in &imported.files {
                        if let Some(dir) = path.parent() {
                            let _ = std::fs::create_dir_all(dir);
                        }
                        if let Err(e) = std::fs::write(path, bytes) {
                            eprintln!("import {}: {e}", path.display());
                        }
                    }
                    if let Some(dock) = imported.dock
                        && self.save.is_some()
                    {
                        self.change_pins(|p| *p = dock)?;
                    }
                    if self.save.is_some() {
                        self.start.replace_pins(imported.start, imported.own);
                    }
                }
            }
            FileAction::Reset => {
                let text = t(
                    "All settings of HeMiDock go back to how they were after installing. Pinned apps stay.",
                );
                if dialogs::confirm(owner, t("Reset to defaults"), text) {
                    // the guide is not shown again
                    self.change_settings(|s| {
                        *s = Settings {
                            setup_done: true,
                            ..Settings::default()
                        }
                    })?;
                }
            }
        }
        Ok(())
    }

    /// The frosted glass and the lighter drawing: always, in energy saver mode or with a low battery, or with an old
    /// graphics driver.
    fn apply_look(&self) {
        static LEGACY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let s = &self.look().settings;
        let saving = s.low_graphics_on_battery && system::quick::saving_energy();
        let lighter = s.low_graphics_on || saving || *LEGACY.get_or_init(system::quick::legacy_gpu);
        self.window
            .ui()
            .set_look(s.glass_mode, lighter, s.background_opacity);
        // "Shadow": the small soft shadow of Windows around the dock, Start, the pop-ups
        // and the menus, or none
        self.window.ui().set_shadow(s.dock_shadow > 0.0);
        self.window.ui().set_theme(s.theme_mode, own_accent(s));
    }

    /// The window zones as the settings say, in the accent colour.
    fn apply_zones(&self) {
        let s = &self.look().settings;
        let zones = logic::zones::layout(s.zone_layout, &s.zone_custom);
        let accent = self.window.ui().palette().accent.0 & 0xFF_FFFF;
        // where the windows of chosen apps open: in a zone of this layout
        shell::set_app_rules(logic::zones::rules(&s.app_rules), zones.clone());
        shell::zones::set(s.zones_on, zones, s.zone_key, accent);
    }

    /// The notifications were looked at: none is new now. Written only into the test copy.
    fn mark_seen(&self) -> Result<()> {
        let now = system::notifications::now();
        self.seen.set(now);
        if self.save.is_some() {
            let _ = std::fs::write(&self.seen_file, (now + YEAR_1_TO_1601).to_string());
        }
        self.update_badge()
    }

    fn update_badge(&self) -> Result<()> {
        let look = self.look();
        let count = look.settings.show_notification_count.then(|| {
            let all = self.watch.last().notifications;
            let seen = self.seen.get();
            all.iter()
                .filter(|(id, at)| *at > seen && !self.calendar.is_dismissed(*id))
                .count()
        });
        let gfx = self.window.ui().gfx();
        let before = look.badge_width(gfx);
        if !look.set_badge(count) {
            Ok(())
        } else if look.badge_width(gfx) == before {
            self.draw_clock()
        } else {
            self.build()
        }
    }

    /// The state of the shield of Windows Security: shown while Defender is on or no antivirus is (and its icon is in
    /// the notification area), by the badge of that icon.
    fn shield(&self, now: &system::Status) -> Option<u8> {
        let a = now.antivirus.filter(|a| a.defender || a.none)?;
        let t = self.tray()?;
        let icon = t
            .tray
            .icons()
            .into_iter()
            .find(shell::tray::TrayIcon::is_security)?;
        if a.none {
            return Some(3);
        }
        let pixels = icon.icon.and_then(|h| ui::icon_pixels(h.get(), 32).ok());
        Some(pixels.map_or(0, |p| system::security::state_of(&p.data, p.w, p.h)))
    }

    /// New mail came or was seen: the icons of Outlook again.
    fn update_mail(&self) -> Result<()> {
        if !MAIL_CHANGED.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let look = self.look();
        let outlook = (0..look.entries.len()).filter(|&i| is_mail(&look.entries[i]));
        outlook.into_iter().try_for_each(|i| self.draw_app(i))
    }

    /// The notifications of Windows: where they go now and the clock they go to (kept while the dock is hidden).
    fn apply_toasts(&self) {
        let s = &self.look().settings;
        let place = shell::toasts::place_of(s.toast_position, s.top_bar, s.dock_position);
        let anchor = if let Some(bar) = self.top_bar.borrow().clone() {
            bar.clock_anchor()
        } else if !self.window.visible() {
            self.toast_anchor.get()
        } else {
            self.layers().and_then(|l| l.places.clock).map(|r| {
                let (b, scale) = (self.window.bounds(), self.window.scale());
                shell::toasts::Anchor {
                    // across the dock: the dock itself
                    rect: windows::Win32::Foundation::RECT {
                        left: b.left + (r.x * scale) as i32,
                        top: b.top,
                        right: b.left + ((r.x + r.w) * scale) as i32,
                        bottom: b.bottom,
                    },
                    gap: 10.0,
                    below: s.dock_position == 3,
                }
            })
        };
        self.toast_anchor.set(anchor);
        shell::toasts::apply(place, anchor);
    }

    /// The new versions HeMi Launcher found, read every 30 seconds (a small file).
    fn watch_launcher(&self) -> Result<()> {
        let due = self
            .app_updates
            .borrow()
            .0
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(30));
        if !due {
            return Ok(());
        }
        let found = shell::launcher::updates();
        let changed = {
            let mut a = self.app_updates.borrow_mut();
            a.0 = Some(Instant::now());
            std::mem::replace(&mut a.1, found.clone()) != found
        };
        if changed {
            self.update_status()
        } else {
            Ok(())
        }
    }

    /// The own updates: only the production build, only without HeMi Launcher; the
    /// first look 30 s after the start, then as often as chosen. A found version shows among the signs; with "Install
    /// updates automatically" an installed dock installs it at once.
    fn watch_own_update(&self) -> Result<()> {
        if !logic::brand::PRODUCTION {
            return Ok(());
        }
        let u = &self.own_update;
        // the installer runs: the dock ends, the installer starts it again
        if u.quit.load(Ordering::Relaxed) {
            quit();
            return Ok(());
        }
        let came = u.came.lock().unwrap_or_else(PoisonError::into_inner).take();
        let s = self.look().settings.clone();
        if let Some(release) = came {
            let offered = release.filter(|r| updater::offered(r, &s.skipped_update, true));
            u.found.replace(offered.clone());
            self.update_status()?;
            if let Some(r) = offered
                && s.install_updates
                && updater::installed_for().is_some()
            {
                self.install_own_update(r);
            }
        }
        let now = Instant::now();
        let due = *u.due.borrow();
        let due = due.unwrap_or_else(|| {
            updater::delete_old_downloads();
            let first = now + Duration::from_secs(30);
            u.due.replace(Some(first));
            first
        });
        if now < due {
            return Ok(());
        }
        u.due.replace(Some(now + updater::every(s.update_interval)));
        // with HeMi Launcher the updates are its job: the dock only shows what it found
        if !s.check_updates || shell::launcher::exe().is_some() {
            if u.found.replace(None).is_some() {
                self.update_status()?;
            }
            return Ok(());
        }
        let into = u.came.clone();
        std::thread::spawn(move || {
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(updater::check());
        });
        Ok(())
    }

    /// Downloads and runs the installer in the background (a portable dock: the page of the release).
    fn install_own_update(&self, release: updater::Release) {
        let u = &self.own_update;
        let (busy, quit) = (u.busy.clone(), u.quit.clone());
        std::thread::spawn(move || {
            let show = |text: String| *busy.lock().unwrap_or_else(PoisonError::into_inner) = text;
            if updater::install(&release, &show) {
                quit.store(true, Ordering::Relaxed);
            }
        });
    }

    /// The menus of the signs among the status icons: the waiting updates and Windows Security, as by their icons.
    /// The menu of a status sign with one of its own (the shield, the updates of
    /// Windows, the new versions of the apps).
    fn status_menu(&self, only: status::Special) -> Vec<MenuItem> {
        use status::Special;
        let now = self.watch.last();
        let s = &self.look().settings;
        let mut items = vec![];
        // a new version of the dock itself (the production build without HeMi Launcher)
        let own = self
            .own_update
            .found
            .borrow()
            .clone()
            .filter(|_| only == Special::AppUpdate);
        if let Some(r) = own {
            let busy = self
                .own_update
                .busy
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if busy.is_empty() {
                let me = self.me.get().cloned();
                let install = r.clone();
                let text = if updater::installed_for().is_some() {
                    t1("Install HeMiDock {0}", r.version_text())
                } else {
                    t1("Download HeMiDock {0}", r.version_text())
                };
                items.push(MenuItem::new('\u{E896}', text, move || {
                    if let Some(d) = me.as_ref().and_then(Weak::upgrade) {
                        d.install_own_update(install.clone());
                    }
                }));
                let me = self.me.get().cloned();
                let skipped = r.version_text();
                items.push(MenuItem::new(
                    '\u{E711}',
                    t("Skip this version"),
                    move || {
                        if let Some(d) = me.as_ref().and_then(Weak::upgrade) {
                            let skipped = skipped.clone();
                            let _ = d.change_settings(|s| s.skipped_update = skipped);
                            d.own_update.found.replace(None);
                            let _ = d.update_status();
                        }
                    },
                ));
            } else {
                items.push(MenuItem::new('\u{E896}', busy, || {}));
            }
            items.push(MenuItem::line());
        }
        let apps = self.app_updates.borrow().1.clone();
        if !apps.is_empty() && only == Special::AppUpdate {
            items.push(MenuItem::new(
                '\u{E896}',
                t("Open HeMi Launcher"),
                shell::launcher::open,
            ));
            for app in apps {
                items.push(MenuItem::new('\u{E8FC}', app, shell::launcher::open));
            }
        }
        if s.show_status_signs && now.update_restart && only == Special::Update {
            if !items.is_empty() {
                items.push(MenuItem::line());
            }
            items.push(MenuItem::new('\u{E777}', t("Update and restart"), || {
                system::updates::shut_down(true, true);
            }));
            items.push(MenuItem::new('\u{E7E8}', t("Update and shut down"), || {
                system::updates::shut_down(false, true);
            }));
            items.push(MenuItem::new('\u{E895}', t("Open Windows Update"), || {
                programs::open("ms-settings:windowsupdate", "", false);
            }));
        }
        if s.show_security && self.shield(&now).is_some() && only == Special::Shield {
            if !items.is_empty() {
                items.push(MenuItem::line());
            }
            let open = |what: &'static str| move || programs::open(what, "", false);
            items.push(MenuItem::new(
                '\u{EA18}',
                t("View security dashboard"),
                open("windowsdefender:"),
            ));
            let mp = std::env::var("ProgramFiles")
                .map(|p| format!(r"{p}\Windows Defender\MpCmdRun.exe"))
                .ok()
                .filter(|p| Path::new(p).exists());
            if let Some(mp) = mp {
                let scan = mp.clone();
                items.push(MenuItem::new('\u{E721}', t("Run quick scan"), move || {
                    programs::run_hidden(&scan, "-Scan -ScanType 1");
                    programs::open("windowsdefender://threat", "", false);
                }));
                items.push(MenuItem::new(
                    '\u{E895}',
                    t("Update protection definitions"),
                    move || {
                        programs::run_hidden(&mp, "-SignatureUpdate");
                        programs::open("windowsdefender://threat", "", false);
                    },
                ));
            }
            items.push(MenuItem::line());
            items.push(MenuItem::new(
                '\u{E83D}',
                t("Virus & threat protection"),
                open("windowsdefender://threat"),
            ));
            items.push(MenuItem::new(
                '\u{E839}',
                t("Firewall & network protection"),
                open("windowsdefender://network"),
            ));
            items.push(MenuItem::new(
                '\u{E737}',
                t("App & browser control"),
                open("windowsdefender://appbrowser"),
            ));
            items.push(MenuItem::new(
                '\u{E7F8}',
                t("Device security"),
                open("windowsdefender://devicesecurity"),
            ));
        }
        items
    }

    fn update_status(&self) -> Result<()> {
        self.update_badge()?;
        let mut now = self.watch.last();
        // the calendar reads changed notifications in advance: it opens with them at once
        self.calendar.notes_listed(&now.notifications);
        now.weather = self
            .weather
            .borrow()
            .now
            .as_ref()
            .and_then(|w| Some((w.glyph?, w.text.clone())));
        now.shield = self.shield(&now);
        now.app_updates = self.app_updates.borrow().1.clone();
        if let Some(r) = &*self.own_update.found.borrow() {
            now.app_updates
                .push(format!("HeMiDock {}", r.version_text()));
        }
        // a drive came or went: the button comes or goes
        let drives = now.removable.clone();
        if self.removable.replace(drives) != now.removable {
            let shown = self.usb_width() > 0.0;
            if shown != self.layers().is_some_and(|l| l.places.usb.is_some()) {
                self.build()?;
            }
        }
        let moved = self.look().set_moon(now.quiet);
        let new = Signs::new(&self.look().settings, &now);
        let old = self.signs.replace(new);
        if moved {
            return self.build();
        }
        let (gfx, new) = (self.window.ui().gfx(), self.signs.borrow().clone());
        if new == old {
            Ok(())
        } else if new.width(gfx) == old.width(gfx) {
            self.draw_status()
        } else {
            self.build()
        }
    }

    fn language_width(&self) -> f32 {
        let (look, gfx) = (self.look(), self.window.ui().gfx());
        let lang = self.language.borrow();
        lang.as_ref().map_or(0.0, |l| l.width(&look.settings, gfx))
    }

    fn update_language(&self) -> Result<()> {
        let old_width = self.language_width();
        let new = Language::now(&self.look().settings);
        if self.language.replace(new.clone()) == new {
            return Ok(());
        }
        if self.language_width() == old_width {
            self.draw_language()
        } else {
            self.build()
        }
    }

    fn draw_language(&self) -> Result<()> {
        self.redraw_bar();
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let (Some(layer), Some(r)) = (&l.lang, l.places.lang) else {
            return Ok(());
        };
        let (ui, r) = (self.window.ui(), Rect::new(0.0, 0.0, r.w, r.h));
        let (colors, look) = (ui.palette(), self.look());
        layer.draw(ui, |p| {
            self.fade
                .hover()
                .fill(p, Part::Lang, r, CONTROL_RADIUS, colors.hover);
            if let Some(lang) = &*self.language.borrow() {
                lang.paint(p, &look.settings, r, &colors);
            }
        })
    }

    /// The keyboards to choose from; the window typed into keeps the focus.
    fn language_menu(&self) -> Vec<MenuItem> {
        use system::keyboard;
        // SAFETY: a plain call.
        let target = unsafe { GetForegroundWindow() };
        let current = keyboard::current();
        let mut items: Vec<MenuItem> = keyboard::all()
            .into_iter()
            .map(|l| {
                let glyph = if l == current { '\u{E73E}' } else { ' ' };
                let me = self.me.get().cloned();
                MenuItem::new(glyph, format!("{}   {}", l.short(), l.name()), move || {
                    l.switch(target);
                    if let Some(d) = me.as_ref().and_then(Weak::upgrade) {
                        let _ = d.update_language();
                    }
                })
            })
            .collect();
        items.push(MenuItem::line());
        items.push(MenuItem::new('\u{E774}', t("Language settings"), || {
            programs::open("ms-settings:regionlanguage", "", false);
        }));
        items
    }

    fn draw_status(&self) -> Result<()> {
        self.redraw_bar();
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let (Some(layer), Some(r)) = (&l.status, l.places.status) else {
            return Ok(());
        };
        let (ui, r) = (self.window.ui(), Rect::new(0.0, 0.0, r.w, r.h));
        let colors = ui.palette();
        layer.draw(ui, |p| {
            self.fade
                .hover()
                .fill(p, Part::Status, r, CONTROL_RADIUS, colors.hover);
            self.signs.borrow().paint(p, ui.gfx(), r, &colors);
        })
    }

    fn draw_marks(&self) -> Result<()> {
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let (ui, look) = (self.window.ui(), self.look());
        l.attention.draw(ui, |p| look.attention(p, &l.places))?;
        let calling = ui.speed() > 0.0 && look.entries.iter().any(|e| e.flashing());
        if l.pulsing.replace(calling) != calling {
            let v = l.attention.visual()?;
            if calling {
                motion::pulse(&v)?;
            } else {
                v.StopAnimation(windows::core::h!("Opacity"))?;
            }
        }
        {
            let starting = self.starting.borrow();
            let colors = ui.palette();
            for ((m, r), e) in l.app_marks.iter().zip(&l.places.apps).zip(&look.entries) {
                m.draw(ui, |p| {
                    look.mark_of(p, Rect::new(0.0, 0.0, r.w, r.h), e, &starting, &colors)
                })?;
            }
            l.marks.draw(ui, |p| {
                // edit mode: where the size and the width are dragged
                self.paint_grips(p, colors.accent);
            })?;
        }
        self.redraw_seconds();
        Ok(())
    }

    fn draw_tray(&self) -> Result<()> {
        self.redraw_bar();
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let (ui, items, hot) = (self.window.ui(), self.items(), self.fade.hover());
        let (colors, size) = (ui.palette(), self.look().sizes.tray_icon);
        // the arrow points to where the hidden icons open: down from a dock at the top
        let edge = self.look().settings.dock_position;
        // a dragged icon is with the mouse (the ghost), the others moved aside for it
        let dragged = self.tray_drag.get().filter(|d| d.moving).map(|d| d.icon);
        let on_arrow = dragged.is_some() && self.tray_on_arrow.get();
        let landing = self.tray_landing.borrow().clone();
        let shift = self.tray_shift.borrow();
        let vertical = l.places.vertical;
        l.tray.draw(ui, |p| {
            for (i, (r, item)) in l.places.tray.iter().zip(&items.pinned).enumerate() {
                if dragged == Some(i) || landing.as_ref() == Some(&item.icon.identifier()) {
                    continue;
                }
                let by = shift.get(i).map_or(0.0, |s| s.0);
                let r = if vertical {
                    Rect::new(r.x, r.y + by, r.w, r.h)
                } else {
                    Rect::new(r.x + by, r.y, r.w, r.h)
                };
                item.paint(p, r, size, hot.level(Part::Tray(i)), &colors);
            }
            if let Some(r) = l.places.arrow {
                if on_arrow {
                    p.fill(r, CONTROL_RADIUS, colors.hover);
                } else {
                    hot.fill(p, Part::Arrow, r, CONTROL_RADIUS, colors.hover);
                }
                crate::tray::paint_arrow(p, r, edge, colors.text);
            }
        })
    }

    /// The content and the place of the tray icon.
    fn tray_icon(&self, i: usize) -> Option<(shell::tray::TrayIcon, RECT)> {
        let icon = self.items().pinned.get(i)?.icon.clone();
        let r = *self.layers()?.places.tray.get(i)?;
        Some((icon, self.window.to_screen(r)))
    }

    fn look(&self) -> Rc<Look> {
        self.look.borrow().clone()
    }

    fn layers(&self) -> Option<Rc<Layers>> {
        self.layers.borrow().clone()
    }

    /// Makes the window as long as its content and draws all of it.
    fn build(&self) -> Result<()> {
        crate::diag::timed("Dock", "building the dock", 40, || self.build_dock())?;
        self.sync_top_bar()?;
        self.sync_seconds()
    }

    /// A dock on each other monitor while `DockAllMonitors` is on (and there is more than one monitor): new monitors
    /// get one, the ones of monitors gone (or of the monitor of the main dock now) are closed, the others placed again.
    fn sync_seconds(&self) -> Result<()> {
        let s = self.look().settings.clone();
        let (main, _) = monitor_bounds(self.monitor());
        // all monitors: `DockAllMonitors`, or the status icons on every dock (`StatusMonitor` 1, which needs a dock on
        // each); the status icons on another monitor: the chosen monitor keeps a dock of the apps
        let wanted: Vec<POINT> = if self.monitor.is_some() {
            vec![]
        } else if s.dock_all_monitors || s.status_monitor == 1 {
            ui::monitor_points()
                .into_iter()
                .filter(|p| monitor_bounds(Some(*p)).0 != main)
                .collect()
        } else if status_monitor(&s).is_some() {
            dock_monitor(&s)
                .filter(|p| monitor_bounds(Some(*p)).0 != main)
                .into_iter()
                .collect()
        } else {
            vec![]
        };
        let same = |a: POINT, b: POINT| monitor_bounds(Some(a)).0 == monitor_bounds(Some(b)).0;
        // out of the cell while windows are made: Windows may send messages to the dock meanwhile
        let mut seconds = self.seconds.take();
        seconds.retain(|d| wanted.iter().any(|p| same(*p, d.at)));
        for d in &seconds {
            if let Err(e) = d.build() {
                crate::diag::error("second dock", &e.to_string());
            }
        }
        let me = self.me.get().cloned().unwrap_or_default();
        for p in wanted {
            if !seconds.iter().any(|d| same(p, d.at)) {
                match second::SecondDock::new(self.window.ui(), me.clone(), p) {
                    Ok(d) => seconds.push(d),
                    Err(e) => crate::diag::error("second dock", &e.to_string()),
                }
            }
        }
        *self.seconds.borrow_mut() = seconds;
        Ok(())
    }

    /// The docks of the other monitors drawn again (other apps, marks, the clock).
    fn redraw_seconds(&self) {
        let Ok(seconds) = self.seconds.try_borrow().map(|s| s.clone()) else {
            return;
        };
        for d in seconds {
            if let Err(e) = d.redraw() {
                crate::diag::error("second dock", &e.to_string());
            }
        }
    }

    /// The top bar comes or goes with its setting, and is placed and drawn again.
    fn sync_top_bar(&self) -> Result<()> {
        let on = crate::settings::pages::top_bar_on(&self.look().settings);
        let bar = self.top_bar.borrow().clone();
        match (on, bar) {
            (true, Some(bar)) => bar.place(),
            (true, None) => {
                let me = self.me.get().cloned().unwrap_or_default();
                let bar = top_bar::TopBar::new(self.window.ui(), me)?;
                *self.top_bar.borrow_mut() = Some(bar);
                Ok(())
            }
            (false, Some(_)) => {
                self.top_bar.borrow_mut().take();
                Ok(())
            }
            (false, None) => Ok(()),
        }
    }

    /// What the top bar shows changed.
    fn redraw_bar(&self) {
        let bar = self.top_bar.borrow().clone();
        if let Some(bar) = bar
            && let Err(e) = bar.redraw()
        {
            crate::diag::error("top bar", &e.to_string());
        }
        // the status icons on every dock: the others too
        if self.look().settings.status_monitor == 1 {
            self.redraw_seconds();
        }
    }

    fn build_dock(&self) -> Result<()> {
        let (screen, scale) = monitor_bounds(self.monitor());
        let (look, ui) = (self.look(), self.window.ui());
        let items = self.items();
        let places = crate::diag::step(
            || "measuring the places".into(),
            || {
                look.places(
                    ui.gfx(),
                    self.tray_count(items.pinned.len()),
                    self.arrow_shown(!items.hidden.is_empty()),
                    &self.signs.borrow(),
                    self.texts_width(),
                    self.desks_shown(),
                    (screen.right - screen.left) as f32 / scale,
                )
            },
        );
        let px = |points: f32| (points * scale).round() as i32;
        let (pw, ph) = places.size();
        let (w, h) = (px(pw), px(ph));
        let side = places.vertical;
        let full = look.settings.dock_full != 0 && !side;
        let gap = if full {
            0
        } else {
            px(look.settings.bottom_margin as f32)
        };
        // the corners as set (points) and the outline, drawn by the dock; the shadow: `apply_look`
        let radius = if full {
            0.0
        } else {
            look.settings.rounding as f32
        };
        let _ = self.window.set_shape(radius, look.settings.dock_outline);
        let position = look.settings.dock_position;
        let top = position == 3;
        let edge = Edge::from_setting(position);
        let auto_hide = look.settings.auto_hide;
        let area = if auto_hide {
            self.bar.release();
            screen
        } else {
            crate::diag::step(
                || "the strip of the screen (AppBar)".into(),
                || {
                    self.bar
                        .reserve(if side { w } else { h } + gap, edge, screen)
                },
            )
        };
        shell::tell_apps(edge, screen, if side { w } else { h } + gap);
        if auto_hide {
            self.window.timer(AUTO_HIDE, AUTO_HIDE_MS);
        } else {
            self.window.stop_timer(AUTO_HIDE);
            self.away_hidden.set(false);
        }
        // full width: from edge to edge of the monitor, at its very edge (the area of an AppBar can be a few pixels smaller)
        // a side dock: in the middle of its edge, at most as long as the screen
        let h = if side {
            h.min(area.bottom - area.top)
        } else {
            h
        };
        let middle = area.top + (area.bottom - area.top - h) / 2;
        let (left, y) = match (full, top) {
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
        if crate::diag::on() {
            // what the size is made of (a change of a setting that has nothing to do with the dock changed its size)
            let parts: Vec<String> = places
                .parts
                .iter()
                .map(|(id, r)| format!("{id} {:.0}", if side { r.h } else { r.w }))
                .collect();
            crate::diag::changed(
                "Dock size",
                &format!("{w}x{h} at {left},{y}: {}", parts.join(", ")),
            );
        }
        // where everything was: glided from there to the new places, together with the edges of the window
        let before = self.layers().map(|l| l.glide.clone());
        let old_to = self.moving.get().map(|m| m.to).or(self.shown_rect.get());
        let to = RECT {
            left,
            top: y,
            right: left + w,
            bottom: y + h,
        };
        self.move_to(to, side)?;
        self.window.clear()?;
        let slot = Rect::new(0.0, 0.0, look.sizes.slot, look.sizes.slot);
        let add = |r: Rect| -> Result<Layer> {
            let l = Layer::new(ui, r.w, r.h, scale)?;
            l.place(r.x, r.y)?;
            self.window.add(&l.visual()?)?;
            Ok(l)
        };
        let highlight = add(slot)?;
        highlight.draw(ui, |p| p.fill(slot, CONTROL_RADIUS, ui.palette().hover))?;
        // the highlight of an icon comes and goes gradually, as in WinUI
        motion::soften_opacity(&highlight.visual()?, ui::fade::LENGTH * ui.speed())?;
        let whole = Rect::new(0.0, 0.0, pw, ph);
        let attention = add(whole)?;
        let start = places.start.map(add).transpose()?;
        if let Some(l) = &start {
            l.draw(ui, |p| look.start(p, &ui.palette()))?;
        }
        let mut buttons = vec![];
        for (_, r) in &places.buttons {
            buttons.push(add(*r)?);
        }
        if let Some(r) = places.start_line {
            let l = add(r)?;
            let line = Rect::new(0.0, 0.0, r.w, r.h);
            l.draw(ui, |p| p.fill(line, 0.0, ui.palette().divider))?;
            buttons.push(l);
        }
        if let Some(r) = places.desktop {
            let l = add(r)?;
            l.draw(ui, |p| {
                look.desktop(p, Rect::new(0.0, 0.0, r.w, r.h), &ui.palette())
            })?;
            buttons.push(l);
        }
        let app_marks: Vec<Layer> = places.apps.iter().map(|r| add(*r)).collect::<Result<_>>()?;
        let apps: Vec<Layer> = places.apps.iter().map(|r| add(*r)).collect::<Result<_>>()?;
        for (i, (l, r)) in apps.iter().zip(&places.apps).enumerate() {
            l.draw(ui, |p| look.app(p, i, r.w, r.h, &ui.palette()))?;
        }
        let marks = add(whole)?;
        if ui.speed() > 0.0 {
            for l in apps.iter().chain(&start) {
                motion::soften_scale(&l.visual()?, ZOOM_SOFT * ui.speed())?;
            }
        }
        // where a moved pin or part goes: across the dock
        let mark = if side {
            Rect::new(0.0, 0.0, look.sizes.slot, 2.0)
        } else {
            Rect::new(0.0, 0.0, 2.0, look.sizes.slot)
        };
        let line = add(mark)?;
        line.draw(ui, |p| p.fill(mark, 1.0, ui.palette().accent))?;
        line.visual()?.SetOpacity(0.0)?;
        let tray = add(whole)?;
        let status = places.status.map(add).transpose()?;
        let lang = places.lang.map(add).transpose()?;
        let usb = places.usb.map(add).transpose()?;
        let clock = places.clock.map(add).transpose()?;
        let monitor = places.monitor.map(add).transpose()?;
        let keys = places.keys.map(add).transpose()?;
        let desks = match (places.desks.first(), places.desks.last()) {
            // in a row, or one under another at a side edge
            (Some(a), Some(b)) => Some(add(Rect::new(a.x, a.y, b.x + b.w - a.x, b.y + b.h - a.y))?),
            _ => None,
        };
        // the names of the places, and the glide from the old ones
        let mut named: Vec<(String, Visual, Vector2)> = vec![];
        let at = |l: &Layer, r: Rect| l.pixel_place(r.x, r.y);
        if let (Some(l), Some(r)) = (&start, places.start) {
            named.push(("start".into(), l.visual()?, at(l, r)));
        }
        for (i, ((_, r), l)) in places.buttons.iter().zip(&buttons).enumerate() {
            named.push((format!("button{i}"), l.visual()?, at(l, *r)));
        }
        for (i, (r, e)) in places.apps.iter().zip(&look.entries).enumerate() {
            let key = match e.kind {
                Kind::App => format!("app {}", e.key()),
                kind => format!("{kind:?} {}", e.pin.unwrap_or(i)),
            };
            if let (Some(l), Some(m)) = (apps.get(i), app_marks.get(i)) {
                named.push((format!("mark {key}"), m.visual()?, at(m, *r)));
                named.push((key, l.visual()?, at(l, *r)));
            }
        }
        // the tray icons are one layer: it moves as its first icon (or the arrow)
        if let Some(r) = places.arrow.or(places.tray.first().copied()) {
            named.push(("tray".into(), tray.visual()?, tray.pixel_place(r.x, r.y)));
        }
        let parts = [
            ("status", &status, places.status),
            ("lang", &lang, places.lang),
            ("usb", &usb, places.usb),
            ("clock", &clock, places.clock),
            ("monitor", &monitor, places.monitor),
            ("keys", &keys, places.keys),
        ];
        for (name, l, r) in parts {
            if let (Some(l), Some(r)) = (l, r) {
                named.push((name.into(), l.visual()?, at(l, r)));
            }
        }
        if let (Some(l), Some(r)) = (&desks, places.desks.first()) {
            named.push(("desks".into(), l.visual()?, at(l, *r)));
        }
        if let (Some(before), Some(old_to)) = (before, old_to) {
            self.glide_from(&before, old_to, to, &named)?;
        }
        let glide = named.iter().map(|(k, _, p)| (k.clone(), *p)).collect();
        *self.layers.borrow_mut() = Some(Rc::new(Layers {
            app_marks,
            glide,
            desks,
            monitor,
            keys,
            places,
            highlight,
            attention,
            pulsing: Cell::new(false),
            start,
            buttons,
            apps,
            marks,
            line,
            tray,
            status,
            lang,
            usb,
            clock,
        }));
        // drawn again under a resting mouse (a window title changed): the highlight stays
        self.point(self.mouse_here())?;
        self.update_bin(true)?;
        self.draw_buttons()?;
        self.draw_marks()?;
        self.draw_tray()?;
        self.draw_status()?;
        self.draw_language()?;
        self.draw_usb()?;
        self.draw_texts()?;
        self.draw_desks()?;
        self.draw_clock()
    }

    fn draw_desks(&self) -> Result<()> {
        self.redraw_bar();
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let (Some(layer), Some(first)) = (&l.desks, l.places.desks.first()) else {
            return Ok(());
        };
        let ui = self.window.ui();
        let colors = ui.palette();
        // in the layer: from its start
        let rects: Vec<Rect> = l
            .places
            .desks
            .iter()
            .map(|r| Rect::new(r.x - first.x, r.y - first.y, r.w, r.h))
            .collect();
        let hot = self.fade.hover().map(|h| match h {
            Part::Desk(i) => Some(i),
            _ => None,
        });
        let desks = self.desks.borrow();
        layer.draw(ui, |p| status::paint_desks(p, &rects, &desks, hot, &colors))
    }

    /// The desktops changed (Windows tells): a different number places the dock again.
    fn update_desks(&self) -> Result<()> {
        let new = shell::virtual_desktops::read();
        let old = self.desks.replace(new.clone());
        if old == new {
            Ok(())
        } else if old.names.len() == new.names.len() {
            self.draw_desks()
        } else {
            self.build()
        }
    }

    /// Every second: the weather is read when the city changed (and stayed for 1.5 s: it changes letter by letter) and
    /// every 30 minutes; off, it goes away.
    fn tick_weather(&self) {
        let s = self.look().settings.clone();
        let city = s.weather_city.trim().to_string();
        let mut w = self.weather.borrow_mut();
        if !s.weather_on || city.is_empty() {
            let had = w.now.take().is_some();
            *w = WeatherState::default();
            drop(w);
            if had && let Err(e) = self.update_status() {
                crate::diag::error("weather", &e.to_string());
            }
            return;
        }
        if w.busy {
            return;
        }
        let place = if w.city == city {
            let due =
                w.at.is_none_or(|at| at.elapsed() >= Duration::from_secs(30 * 60));
            if !due {
                return;
            }
            w.place.clone()
        } else {
            match &w.waiting {
                Some((c, since)) if *c == city => {
                    if since.elapsed() < Duration::from_millis(1500) {
                        return;
                    }
                }
                _ => {
                    w.waiting = Some((city, Instant::now()));
                    return;
                }
            }
            None
        };
        w.busy = true;
        let (into, waker) = (self.weather_came.clone(), self.window.waker());
        std::thread::spawn(move || {
            let place = place.or_else(|| crate::weather::place_of(&city));
            let now = match &place {
                Some(p) => crate::weather::now(&city, p),
                None => crate::weather::not_found(&city),
            };
            *into
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((city, place, now));
            waker.wake();
        });
    }

    /// The keys a pin of the dock is known by (none for a space or a line).
    fn pin_keys(pin: &Pin) -> Vec<String> {
        if pin.spacer || pin.line {
            return vec![];
        }
        let app = pin
            .app_id
            .as_ref()
            .map(|id| format!("shell:AppsFolder\\{id}"));
        app.into_iter().chain(pin.path.clone()).collect()
    }

    /// Uninstalled apps and shortcuts that lead nowhere, among the pins of the dock and of Start: looked for in the
    /// background (the files of a slow drive must not stop the dock).
    fn look_for_gone_pins(&self) {
        let mut keys: Vec<String> = self.pins.borrow().iter().flat_map(Self::pin_keys).collect();
        keys.extend(self.start.pin_keys());
        let (into, waker) = (self.gone_came.clone(), self.window.waker());
        std::thread::spawn(move || {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
            // SAFETY: COM for the shell items of this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let gone = keys
                .iter()
                .filter(|k| programs::gone(k))
                .map(|k| k.to_lowercase())
                .collect();
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(gone);
            waker.wake();
        });
    }

    /// The look for gone pins came: those gone also the time before go (an app being updated is away a moment).
    fn take_gone_pins(&self) -> Result<()> {
        let came = self
            .gone_came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(gone) = came else {
            return Ok(());
        };
        let before = self.doubtful.replace(gone.clone());
        let sure: HashSet<String> = gone.intersection(&before).cloned().collect();
        if sure.is_empty() {
            return Ok(());
        }
        self.start.remove_gone(&sure);
        let lost = |p: &Pin| {
            let keys = Self::pin_keys(p);
            !keys.is_empty() && keys.iter().all(|k| sure.contains(&k.to_lowercase()))
        };
        if !self.pins.borrow().iter().any(lost) {
            return Ok(());
        }
        for p in self.pins.borrow().iter().filter(|p| lost(p)) {
            let name = p.name.clone().unwrap_or_default();
            crate::diag::write("Dock", &format!("pin {name} leads nowhere: removed"));
        }
        self.change_pins(|pins| pins.retain(|p| !lost(p)))
    }

    /// The weather came from its thread.
    fn take_weather(&self) -> Result<()> {
        let came = self
            .weather_came
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some((city, place, now)) = came else {
            return Ok(());
        };
        {
            let mut w = self.weather.borrow_mut();
            w.busy = false;
            w.waiting = None;
            w.city = city;
            w.place = place;
            crate::weather::set_tip(&now.tip);
            w.now = Some(now);
            w.at = Some(Instant::now());
        }
        if self.settings_window.shown() {
            self.settings_window.refresh_facts()?;
        }
        self.update_status()
    }

    /// The number of desktops in the dock, 0 when they are not there.
    fn desks_shown(&self) -> usize {
        if self.look().settings.show_desktops {
            self.desks.borrow().names.len()
        } else {
            0
        }
    }

    /// The system monitor and Caps / Num Lock in the dock.
    fn draw_texts(&self) -> Result<()> {
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let colors = ui.palette();
        let texts = [
            (
                &l.monitor,
                l.places.monitor,
                self.monitor_text.borrow().clone(),
            ),
            (&l.keys, l.places.keys, self.keys_text.borrow().clone()),
        ];
        for (layer, r, text) in texts {
            if let (Some(layer), Some(r)) = (layer, r) {
                let r = Rect::new(0.0, 0.0, r.w, r.h);
                layer.draw(ui, |p| p.text(&text, r, SMALL_TEXT, colors.text))?;
            }
        }
        Ok(())
    }

    /// Every second: the system monitor and Caps / Num Lock; a longer text places the dock again.
    fn update_texts(&self) -> Result<()> {
        let s = self.look().settings.clone();
        let monitor = if s.show_system_monitor {
            let sample = self
                .monitor_sampler
                .borrow_mut()
                .sample(s.monitor_gpu || s.monitor_vram);
            self.sample.set(sample);
            // one under another in a side dock
            let between = if crate::layout::vertical(&s) {
                "
"
            } else {
                "  "
            };
            status::monitor_parts(&s, &sample, false).join(between)
        } else {
            String::new()
        };
        let keys = status::keys_text(
            &s,
            if crate::layout::vertical(&s) {
                "
"
            } else {
                " "
            },
        );
        let gfx = self.window.ui().gfx();
        let wide = |t: &str| status::text_width(gfx, t);
        let old = (
            wide(&self.monitor_text.borrow()),
            wide(&self.keys_text.borrow()),
        );
        *self.monitor_text.borrow_mut() = monitor;
        *self.keys_text.borrow_mut() = keys;
        let new = (
            wide(&self.monitor_text.borrow()),
            wide(&self.keys_text.borrow()),
        );
        if old == new {
            self.draw_texts()
        } else {
            self.build()
        }
    }

    /// The widths of the keyboard language, the system monitor, the keys and the removable drives in the dock.
    fn texts_width(&self) -> [f32; 6] {
        let gfx = self.window.ui().gfx();
        let (monitor, keys) = (self.monitor_text.borrow(), self.keys_text.borrow());
        [
            self.language_width(),
            status::text_width(gfx, &monitor),
            status::text_width(gfx, &keys),
            self.usb_width(),
            status::text_height(&monitor),
            status::text_height(&keys),
        ]
    }

    /// Search, task view, the Recycle Bin (empty or full) and Downloads.
    fn draw_buttons(&self) -> Result<()> {
        let Some(layers) = self.layers() else {
            return Ok(());
        };
        let (ui, look) = (self.window.ui(), self.look());
        let colors = ui.palette();
        let bin = self.bin.borrow().1.clone();
        for ((extra, r), l) in layers.places.buttons.iter().zip(&layers.buttons) {
            let r = Rect::new(0.0, 0.0, r.w, r.h);
            l.draw(ui, |p| look.extra(p, *extra, r, bin.as_deref(), &colors))?;
        }
        Ok(())
    }

    /// The Recycle Bin every 5 s: its icon when it got empty or full, the number for its tooltip.
    fn update_bin(&self, force: bool) -> Result<()> {
        if !crate::layout::extras(&self.look().settings).contains(&Extra::Bin) {
            return Ok(());
        }
        let n = shell::recycle_bin::count();
        let old = self.bin.borrow().0;
        if n == old && !force {
            return Ok(());
        }
        let px = (self.look().sizes.system_icon * self.window.scale()).round() as u32;
        let icon = shell_icon(shell::recycle_bin::ICON, px).ok().map(Rc::new);
        *self.bin.borrow_mut() = (n, icon);
        self.draw_buttons()
    }

    /// The clock at the start of each second (the timer of the clock is set again to the next full second, so the
    /// minute changes with Windows and not up to a second later); drawn only when its text changed.
    fn clock_tick(&self) -> Result<()> {
        self.window.timer(CLOCK, to_next_second());
        if !self.look().tick() {
            return Ok(());
        }
        // another width of the clock moves everything
        let items = self.items();
        let (tray, arrow) = (
            self.tray_count(items.pinned.len()),
            self.arrow_shown(!items.hidden.is_empty()),
        );
        let gfx = self.window.ui().gfx();
        let (screen, scale) = monitor_bounds(self.monitor());
        let places = self.look().places(
            gfx,
            tray,
            arrow,
            &self.signs.borrow(),
            self.texts_width(),
            self.desks_shown(),
            (screen.right - screen.left) as f32 / scale,
        );
        if self.layers().is_some_and(|l| l.places == places) {
            self.draw_clock()
        } else {
            self.build()
        }
    }

    fn draw_clock(&self) -> Result<()> {
        self.redraw_bar();
        self.redraw_seconds();
        let Some(layers) = self.layers() else {
            return Ok(());
        };
        let (Some(l), Some(r)) = (&layers.clock, layers.places.clock) else {
            return Ok(());
        };
        let ui = self.window.ui();
        let colors = ui.palette();
        l.draw(ui, |p| {
            let r = Rect::new(0.0, 0.0, r.w, r.h);
            self.fade
                .hover()
                .fill(p, Part::Clock, r, CONTROL_RADIUS, colors.hover);
            self.look().clock(p, r, &colors);
        })
    }

    fn under(&self, x: f32, y: f32) -> Option<Part> {
        let layers = self.layers()?;
        let p = &layers.places;
        let apps = (0..p.apps.len()).map(Part::App);
        let tray = (0..p.tray.len()).map(Part::Tray);
        let extras = p.buttons.iter().map(|b| Part::Extra(b.0));
        let single = [
            Part::Start,
            Part::Arrow,
            Part::Status,
            Part::Lang,
            Part::Usb,
            Part::Clock,
            Part::Desktop,
        ]
        .into_iter();
        let desks = (0..p.desks.len()).map(Part::Desk);
        let mut parts = single.chain(extras).chain(apps).chain(tray).chain(desks);
        parts.find(|part| place_of(p, *part).is_some_and(|r| r.contains(x, y)))
    }

    /// The mouse over the dock, in its points; none while something is dragged.
    fn mouse_here(&self) -> Option<(f32, f32)> {
        if self.drag.get().is_some()
            || self.tray_drag.get().is_some()
            || self.sizing.get().is_some()
        {
            return None;
        }
        let (c, r, s) = (cursor(), self.window.bounds(), self.window.scale());
        let inside = c.x >= r.left && c.x < r.right && c.y >= r.top && c.y < r.bottom;
        // SAFETY: a plain call.
        let ours = unsafe { WindowFromPoint(c) } == self.window.hwnd();
        (inside && ours && self.window.visible())
            .then(|| ((c.x - r.left) as f32 / s, (c.y - r.top) as f32 / s))
    }

    /// One more step of the highlight of the small parts; the timer stops when it is done.
    fn fade_step(&self) -> Result<()> {
        let parts = self.fading.borrow().clone();
        if !self.fade.running() {
            self.window.stop_timer(FADE_TIMER);
            self.fading.borrow_mut().clear();
        }
        self.draw_lit(&parts)
    }

    /// The layers that draw the highlight of these parts (apps, Start, the buttons and Show desktop have the
    /// highlight of the compositor).
    fn draw_lit(&self, parts: &[Part]) -> Result<()> {
        let has = |f: fn(&Part) -> bool| parts.iter().any(f);
        if has(|p| matches!(p, Part::Tray(_) | Part::Arrow)) {
            self.draw_tray()?;
        }
        if has(|p| *p == Part::Status) {
            self.draw_status()?;
        }
        if has(|p| *p == Part::Lang) {
            self.draw_language()?;
        }
        if has(|p| *p == Part::Usb) {
            self.draw_usb()?;
        }
        if has(|p| matches!(p, Part::Desk(_))) {
            self.draw_desks()?;
        }
        if has(|p| *p == Part::Clock) {
            self.draw_clock()?;
        }
        Ok(())
    }

    /// Drawn into its layer when under the mouse.
    fn drawn_lit(p: Part) -> bool {
        !matches!(
            p,
            Part::App(_) | Part::Start | Part::Extra(_) | Part::Desktop
        )
    }

    /// How the icons grow and shrink: the wave begins and ends softly (`ZOOM_SOFT` ms), and while it follows the mouse
    /// each step is only smoothed (`ZOOM_FOLLOW` ms, evenly). With one length for both the icons either lagged behind
    /// the mouse or popped up at once (the user, 2026-12-07: "not smooth, maybe too fast").
    fn soften_zoom(&self, l: &Layers, changed: bool) -> Result<()> {
        let speed = self.window.ui().speed();
        if speed <= 0.0 {
            return Ok(());
        }
        let soft = self.zoom_soft.get();
        let follow = if changed {
            self.zoom_soft.set(Some(Instant::now()));
            false
        } else if soft.is_some_and(|at| at.elapsed().as_secs_f32() * 1000.0 > ZOOM_SOFT * speed) {
            self.zoom_soft.set(None);
            true
        } else {
            return Ok(());
        };
        let length = if follow { ZOOM_FOLLOW } else { ZOOM_SOFT } * speed;
        for layer in l.apps.iter().chain(&l.start) {
            motion::soften_scale_with(&layer.visual()?, length, follow)?;
        }
        Ok(())
    }

    /// The highlight and the magnification for the mouse at `at`.
    fn point(&self, at: Option<(f32, f32)>) -> Result<()> {
        let hot = at.and_then(|(x, y)| self.under(x, y));
        let old = self.hot.replace(hot);
        let changed = old != hot;
        if changed {
            self.tell_tray(old, hot);
            self.fade.set_speed(self.window.ui().speed());
            self.fade.follow(hot);
            let mut fading = self.fading.borrow_mut();
            for p in [old, hot].into_iter().flatten() {
                if Self::drawn_lit(p) && !fading.contains(&p) {
                    fading.push(p);
                }
            }
            if !fading.is_empty() {
                self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
            }
        }
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let look = self.look();
        let icon = hot.filter(|h| match h {
            Part::App(i) => look.entries[*i].kind == Kind::App,
            h => matches!(h, Part::Start | Part::Extra(_)),
        });
        // the magnification starts over an icon and stays until the mouse leaves the dock
        let wave = at.is_some() && (icon.is_some() || self.magnifying.get());
        let was = self.magnifying.replace(wave);
        self.soften_zoom(&l, wave != was)?;
        let x = at.filter(|_| wave).map(|(x, y)| self.along(x, y));
        let zoom = |r: &Rect| x.map_or(1.0, |x| look.sizes.magnified(x - l.places.middle(*r)));
        for (r, app) in l.places.apps.iter().zip(&l.apps) {
            app.set_scale(zoom(r))?;
        }
        if let (Some(r), Some(start)) = (&l.places.start, &l.start) {
            start.set_scale(zoom(r))?;
        }
        // Show desktop grows by a quarter under the mouse, at once; its layer is the
        // last of the buttons
        if l.places.desktop.is_some()
            && let Some(desktop) = l.buttons.last()
        {
            desktop.set_scale(if hot == Some(Part::Desktop) {
                1.25
            } else {
                1.0
            })?;
        }
        let lit = icon.filter(|_| look.settings.hover_effect != 0);
        let lit = lit.and_then(|h| place_of(&l.places, h));
        if let Some(r) = lit {
            l.highlight.place(r.x, r.y)?;
        }
        let opacity = if lit.is_some() { 1.0 } else { 0.0 };
        l.highlight.visual()?.SetOpacity(opacity)?;
        if changed {
            let parts = self.fading.borrow().clone();
            self.draw_lit(&parts)?;
        }
        Ok(())
    }

    /// Apps learn when the mouse is over their tray icon.
    fn tell_tray(&self, old: Option<Part>, new: Option<Part>) {
        self.tip.hide();
        self.window.stop_timer(PREVIEW);
        let shown = self.preview.shown().is_some();
        if shown {
            self.window.timer(HIDE, 250);
        }
        if let Some(Part::Tray(i)) = old
            && let Some((icon, _)) = self.tray_icon(i)
        {
            icon.mouse(MouseEvent::Leave, cursor());
        }
        // the menu of the app took the mouse away and gave it back: the tip stays hidden
        let quiet = new.is_some() && self.tip_quiet.get() == new;
        if new.is_some() && !quiet {
            self.tip_quiet.set(None);
        }
        if let Some(Part::Tray(i)) = new
            && let Some((icon, place)) = self.tray_icon(i)
        {
            icon.mouse(MouseEvent::Enter, cursor());
            if quiet {
                return;
            }
            let mut at = self.above(0.0);
            if crate::layout::vertical(&self.look().settings) {
                at.y = (place.top + place.bottom) / 2;
            } else {
                at.x = (place.left + place.right) / 2;
            }
            self.tip.show(&icon.title, at);
        }
        if new == Some(Part::Extra(Extra::Bin))
            && let Some(r) = self
                .layers()
                .and_then(|l| place_of(&l.places, Part::Extra(Extra::Bin)))
        {
            let text = match self.bin.borrow().0 {
                n if n > 0 => format!("{} ({n})", t("Recycle Bin")),
                _ => t("Recycle Bin").to_string(),
            };
            self.tip.show(&text, self.above(self.mid(r)));
        }
        if let Some(Part::Desk(i)) = new
            && let Some(r) = self.layers().and_then(|l| l.places.desks.get(i).copied())
        {
            let text = status::desk_tip(&self.desks.borrow(), i);
            self.tip.show(&text, self.above(self.mid(r)));
        }
        if new == Some(Part::Lang)
            && let Some(r) = self.layers().and_then(|l| l.places.lang)
            && let Some(lang) = &*self.language.borrow()
        {
            self.tip.show(&lang.name, self.above(self.mid(r)));
        }
        if new == Some(Part::Status)
            && let Some(r) = self.layers().and_then(|l| l.places.status)
        {
            let text = status::explain(&self.watch.last());
            self.tip.show(&text, self.above(self.mid(r)));
        }
        if let Some(Part::App(i)) = new
            && let Some(l) = self.layers()
        {
            let (look, r) = (self.look(), l.places.apps[i]);
            let e = &look.entries[i];
            if look.settings.show_previews && !e.windows.is_empty() {
                // from one preview to the next at once
                self.window.timer(PREVIEW, if shown { 120 } else { 600 });
            } else if look.settings.show_app_names {
                let text = match e.windows.len() {
                    0 | 1 => e.name.clone(),
                    n => format!("{} ({n})", e.name),
                };
                self.tip.show(&text, self.above(self.mid(r)));
            }
        }
    }

    fn show_preview(&self, i: usize) -> Result<()> {
        let (look, Some(l)) = (self.look(), self.layers()) else {
            return Ok(());
        };
        self.tip.hide();
        self.window.stop_timer(HIDE);
        let r = l.places.apps[i];
        let at = self.above(self.mid(r));
        self.preview
            .show(&look.entries[i], look.icons[i].clone(), at)
    }

    /// The windows of the app in the preview changed.
    fn update_preview(&self, old: &[Entry]) -> Result<()> {
        let Some(key) = self.preview.shown() else {
            return Ok(());
        };
        let handles = |all: &[Entry]| {
            let e = all.iter().find(|e| e.key() == key)?;
            Some(e.windows.iter().map(|w| w.handle).collect::<Vec<_>>())
        };
        let look = self.look();
        if handles(old) == handles(&look.entries) {
            return Ok(());
        }
        match look.entries.iter().position(|e| e.key() == key) {
            Some(i) => self.show_preview(i),
            None => {
                self.preview.hide();
                Ok(())
            }
        }
    }

    fn release(&self, button: Button, x: f32, y: f32) -> Result<()> {
        let part = self.under(x, y);
        // pressed somewhere else
        if self.pressed.take() != part {
            return Ok(());
        }
        if let Some(Part::Tray(i)) = part {
            // Ctrl + click: under the arrow
            if button == Button::Left && tray_drag::ctrl() {
                if let Some((icon, _)) = self.tray_icon(i) {
                    self.keep_tray_icon(&icon, None, false)?;
                }
                return Ok(());
            }
            if let (Some(t), Some((icon, place))) = (self.tray(), self.tray_icon(i)) {
                self.tip.hide();
                self.tip_quiet.set(part);
                // the app needs the foreground to show (and close) its menu
                self.window.activate();
                self.tray_clicked(button);
                t.clicks.up(&t.tray, &icon, button, place);
            }
            return Ok(());
        }
        self.tip.hide();
        self.preview.hide();
        self.window.stop_timer(PREVIEW);
        match (button, part) {
            // SAFETY: a plain call.
            (Button::Left, Some(Part::App(i))) if unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0 => {
                self.start_app(i, true)
            }
            (Button::Left, Some(p)) => {
                crate::diag::step(|| format!("click on {p:?}"), || self.click(p))
            }
            (Button::Right, _) => self.open_menu(part, self.along(x, y), (x, y)),
            (Button::Middle, Some(Part::App(i))) => self.start_app(i, true),
            (Button::Middle, Some(Part::Desk(i))) => {
                status::desk_click(&self.desks.borrow(), i, true);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The point of the screen above the dock, over `x` in it.
    /// Along the dock: down a side dock, else across the screen.
    fn along(&self, x: f32, y: f32) -> f32 {
        if crate::layout::vertical(&self.look().settings) {
            y
        } else {
            x
        }
    }

    /// The middle of the part at `r` along the dock.
    fn mid(&self, r: Rect) -> f32 {
        self.layers()
            .map_or(r.x + r.w / 2.0, |l| l.places.middle(r))
    }

    /// The monitor of the dock: the one asked for at the start, else the one of the settings (the main one when
    /// that monitor is not connected).
    /// The monitor of this dock: the one of the status icons when they are on another monitor (`StatusMonitor` 2 and
    /// more: this dock has them, a dock of the apps goes to the chosen monitor), the chosen one otherwise.
    fn monitor(&self) -> Option<POINT> {
        self.monitor.or_else(|| {
            let s = &self.look().settings;
            status_monitor(s).or_else(|| dock_monitor(s))
        })
    }

    /// The point a popup of the dock opens from, at `x` along the dock on its inner side; the popups learn that side.
    fn above(&self, x: f32) -> POINT {
        let (b, scale) = (self.window.bounds(), self.window.scale());
        let position = self.look().settings.dock_position;
        let side = Side::of_edge(position);
        self.menu.set_side(side);
        self.tip.set_side(side);
        self.preview.set_side(side);
        self.start.set_side(side);
        self.calendar.set_side(side);
        self.control.set_side(side);
        if let Some(t) = self.tray() {
            t.overflow.set_side(side);
        }
        let away = (8.0 * scale) as i32;
        let along = (x * scale) as i32;
        match side {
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

    fn click(&self, part: Part) -> Result<()> {
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let Some(r) = place_of(&l.places, part) else {
            return Ok(());
        };
        match part {
            Part::Arrow => self.tray().map_or(Ok(()), |t| {
                let size = self.look().sizes.tray_icon;
                let at = self.above(self.mid(r));
                t.overflow.toggle(self.items().hidden.clone(), size, at)
            }),
            Part::Clock => {
                self.calendar
                    .toggle(self.above(self.mid(r)), &self.look().settings)?;
                if self.calendar.shown() {
                    self.mark_seen()?;
                }
                Ok(())
            }
            Part::Status => self
                .control
                .toggle(self.above(self.mid(r)), &self.look().settings),
            Part::Lang | Part::Usb if self.menu_closed.take() => Ok(()),
            Part::Lang => self
                .menu
                .open(self.language_menu(), self.above(self.mid(r))),
            Part::Usb => self.menu.open(self.drives_menu(), self.above(self.mid(r))),
            Part::Extra(Extra::Search) => {
                self.start.toggle(self.start_point(), &self.look().settings)
            }
            Part::Desk(i) => {
                status::desk_click(&self.desks.borrow(), i, false);
                Ok(())
            }
            // Win + D
            Part::Desktop => {
                keys::tap(&[VK_LWIN, VK_D]);
                Ok(())
            }
            // Win + Tab
            Part::Extra(Extra::TaskView) => {
                keys::tap(&[VK_LWIN, VK_TAB]);
                Ok(())
            }
            Part::Extra(Extra::Bin) => {
                shell::recycle_bin::open();
                Ok(())
            }
            Part::Extra(Extra::Downloads) => {
                let profile = std::env::var("USERPROFILE").unwrap_or_default();
                programs::open(&format!(r"{profile}\Downloads"), "", false);
                Ok(())
            }
            Part::Start => {
                let look = self.look();
                self.start.toggle(self.above(self.mid(r)), &look.settings)
            }
            Part::App(i) => {
                let look = self.look();
                match look.entries[i].windows.as_slice() {
                    [] => self.start_app(i, false),
                    [one] => {
                        one.activate();
                        Ok(())
                    }
                    _ if look.settings.show_previews => self.show_preview(i),
                    all => {
                        let items = all.iter().map(|w| window_item(&look.entries[i], w));
                        self.menu.open(items.collect(), self.above(self.mid(r)))
                    }
                }
            }
            _ => Ok(()),
        }
    }

    /// The icon jumps: its app starts or calls.
    fn hop(&self, i: usize) -> Result<()> {
        let (Some(l), look) = (self.layers(), self.look()) else {
            return Ok(());
        };
        if self.window.ui().speed() <= 0.0
            || !look.settings.launch_animation
            || self.window.ui().lighter()
        {
            return Ok(());
        }
        let r = l.places.apps[i];
        let height = ((r.w - look.sizes.icon) / 2.0).max(3.0) * self.window.scale();
        let at = l.apps[i].pixel_place(r.x, r.y);
        // HeMiDock has its own speeds for the hop
        let speed = match look.settings.animation_speed {
            0 => 1.6,
            1 => 1.2,
            _ => 1.0,
        };
        motion::bounce(&l.apps[i].visual()?, at, height, speed)
    }

    fn start_app(&self, i: usize, new_window: bool) -> Result<()> {
        let look = self.look();
        let e = &look.entries[i];
        if e.kind != Kind::App {
            return Ok(());
        }
        let pins = self.pins.borrow();
        let pin = e.pin.and_then(|p| pins.get(p));
        let arguments = pin.and_then(|p| p.arguments.as_deref()).unwrap_or_default();
        match &e.program {
            // its shortcut only brings up the open window
            Some(p) if new_window && *p == apps::explorer() => programs::open(p, "", false),
            Some(p) if pin.is_none() && !e.icon.starts_with("shell:") => {
                programs::open(p, "", false)
            }
            _ => programs::open(&e.icon, arguments, false),
        }
        self.starting
            .borrow_mut()
            .insert(e.key().into(), Instant::now());
        self.draw_marks()?;
        self.hop(i)
    }

    /// Something for a menu to do with the dock.
    fn later(&self, run: impl Fn(&Dock) -> Result<()> + 'static) -> impl Fn() + 'static {
        let me = self.me.get().cloned().unwrap_or_default();
        move || {
            if let Some(Err(e)) = me.upgrade().map(|d| run(&d)) {
                crate::diag::error("dock", &e.to_string());
            }
        }
    }

    /// A program or app of Start is in the dock: by its path, its app id or the program of a pinned shortcut.
    fn has_pin(&self, key: &str) -> bool {
        !self.pins_of(key).is_empty()
    }

    /// The places of the pins of a program or app of Start.
    fn pins_of(&self, key: &str) -> Vec<usize> {
        let look = self.look();
        let pins = self.pins.borrow();
        let by_program = |i: usize| {
            let program = |e: &&Entry| e.pin == Some(i) && e.program.is_some();
            let program = look
                .entries
                .iter()
                .find(program)
                .and_then(|e| e.program.as_deref());
            program.is_some_and(|x| x.eq_ignore_ascii_case(key))
        };
        let path = |p: &Pin| {
            p.path
                .as_deref()
                .is_some_and(|x| x.eq_ignore_ascii_case(key))
        };
        let lower = key.to_lowercase();
        let id = |p: &Pin| {
            p.app_id
                .as_deref()
                .is_some_and(|id| lower.ends_with(&id.to_lowercase()))
        };
        (0..pins.len())
            .filter(|&i| path(&pins[i]) || id(&pins[i]) || by_program(i))
            .collect()
    }

    fn pin_from_start(&self, key: &str, on: bool) -> Result<()> {
        if on == self.has_pin(key) {
            return Ok(());
        }
        let key = key.to_string();
        if on {
            let name = programs::name(&key).or_else(|| {
                let file = Path::new(&key).file_stem()?;
                Some(file.to_string_lossy().into_owned())
            });
            let pin = Pin {
                path: Some(key),
                name,
                ..Default::default()
            };
            self.change_pins(|pins| pins.push(pin))
        } else {
            let gone = self.pins_of(&key);
            self.change_pins(|pins| {
                for i in gone.into_iter().rev() {
                    pins.remove(i);
                }
            })
        }
    }

    fn change_pins(&self, change: impl FnOnce(&mut Vec<Pin>)) -> Result<()> {
        change(&mut self.pins.borrow_mut());
        if let Some(folder) = &self.save {
            let text = Pin::write_all(&self.pins.borrow());
            if let Err(e) = std::fs::write(folder.join("pinned.json"), text) {
                crate::diag::error("pinned.json", &e.to_string());
            }
        }
        self.update_apps()
    }

    fn app_menu(&self, i: usize) -> Vec<MenuItem> {
        let look = self.look();
        let e = &look.entries[i];
        let mut items = vec![];
        if e.kind == Kind::App {
            let start = self.later(move |d| d.start_app(i, false));
            items.push(MenuItem::new('\u{E8A7}', &e.name, start));
        }
        if !e.windows.is_empty() {
            items.push(MenuItem::line());
            items.extend(e.windows.iter().map(|w| window_item(e, w)));
        }
        // recent files of the app, like the jump list of the taskbar
        let recent = match &e.program {
            Some(p) if Path::new(p).is_file() => self.recent.files(p, 8),
            _ => vec![],
        };
        if !recent.is_empty() {
            items.push(MenuItem::line());
            items.push(MenuItem::heading('\u{E81C}', t("Recent")));
            for file in recent {
                let name = Path::new(&file)
                    .file_name()
                    .map_or(file.clone(), |n| n.to_string_lossy().into_owned());
                let open = move || programs::open(&file, "", false);
                items.push(MenuItem::new('\u{E8A5}', name, open));
            }
        }
        items.push(MenuItem::line());
        let file = e.program.clone().filter(|p| Path::new(p).is_file());
        if let Some(program) = file {
            let what = match e.pin {
                Some(_) => e.icon.clone(),
                None => program.clone(),
            };
            let run = move || programs::open(&what, "", true);
            items.push(MenuItem::new('\u{E7EF}', t("Run as administrator"), run));
            let select = format!("/select,\"{program}\"");
            let show = move || programs::open("explorer.exe", &select, false);
            items.push(MenuItem::new('\u{E838}', t("Open file location"), show));
        }
        // own picture of a pinned icon (edit mode of the dock)
        if let Some(pin) = e
            .pin
            .filter(|_| e.kind == Kind::App && look.settings.dock_edit_mode)
        {
            let change = self.later(move |d| {
                let Some(file) = crate::own_picture::ask(d.window.hwnd()) else {
                    return Ok(());
                };
                match crate::own_picture::import_icon(&file, d.save.as_deref()) {
                    Ok(path) if crate::own_picture::load(&path, 32).is_some() => {
                        d.change_pins(|pins| {
                            if let Some(p) = pins.get_mut(pin) {
                                p.icon_path = Some(path.clone());
                            }
                        })
                    }
                    Ok(_) => Ok(()),
                    Err(e) => {
                        crate::diag::error("change icon", &e.to_string());
                        Ok(())
                    }
                }
            });
            // empty: the name of the app again
            let name = e.name.clone();
            let rename = self.later(move |d| {
                let me = d.me.get().cloned().unwrap_or_default();
                let question = t("Name in the dock (empty = the app's name)");
                d.prompt.ask(t("Rename"), question, &name, move |text| {
                    let Some(d) = me.upgrade() else {
                        return;
                    };
                    let text = text.trim().to_string();
                    let result = d.change_pins(|pins| {
                        if let Some(p) = pins.get_mut(pin) {
                            p.name = (!text.is_empty()).then_some(text);
                        }
                    });
                    if let Err(e) = result {
                        crate::diag::error("rename", &e.to_string());
                    }
                })
            });
            items.push(MenuItem::new('\u{E8AC}', t("Rename…"), rename));
            items.push(MenuItem::new('\u{E8B9}', t("Change icon…"), change));
            if e.own_icon.is_some() {
                let original = self.later(move |d| {
                    d.change_pins(|pins| {
                        if let Some(p) = pins.get_mut(pin) {
                            p.icon_path = None;
                        }
                    })
                });
                items.push(MenuItem::new('\u{E7A7}', t("Original icon"), original));
            }
        }
        if let Some(pin) = e.pin {
            let text = match e.kind {
                Kind::App => "Unpin from taskbar",
                Kind::Space => "Remove space",
                Kind::Line => "Remove separator",
            };
            let known = self.pins.borrow().get(pin).cloned();
            let remove = self.later(move |d| {
                d.change_pins(|pins| {
                    // they may have changed while the menu was open
                    if pins.get(pin) == known.as_ref() {
                        pins.remove(pin);
                    }
                })
            });
            items.push(MenuItem::new('\u{E77A}', t(text), remove));
        } else if let Some(program) = &e.program {
            let pin = Pin {
                path: Some(program.clone()),
                name: Some(e.name.clone()),
                ..Default::default()
            };
            let add = self.later(move |d| d.change_pins(|pins| pins.push(pin.clone())));
            items.push(MenuItem::new('\u{E718}', t("Pin to taskbar"), add));
        }
        if !e.windows.is_empty() {
            let text = match e.windows.len() {
                1 => t("Close window").into(),
                n => t1("Close all windows ({0})", n),
            };
            let all = e.windows.clone();
            let close = move || all.iter().for_each(TaskWindow::close);
            items.push(MenuItem::new('\u{E8BB}', text, close));
            // SAFETY: a plain call.
            let shift = unsafe { GetKeyState(VK_SHIFT.0.into()) } < 0;
            if shift && e.windows.iter().any(TaskWindow::can_be_killed) {
                let all = e.windows.clone();
                let kill = move || all.iter().for_each(TaskWindow::kill);
                items.push(MenuItem::new('\u{E71A}', t("Force quit"), kill));
            }
        }
        items
    }

    /// The items of the edit mode in the menu of the dock.
    fn edit_items(&self) -> Vec<MenuItem> {
        if !self.look().settings.dock_edit_mode {
            return vec![];
        }
        let add = |line: bool| {
            self.later(move |d| {
                let gap = Pin {
                    spacer: true,
                    line,
                    ..Default::default()
                };
                d.change_pins(|pins| pins.push(gap.clone()))
            })
        };
        let finish = self.later(|d| d.change_settings(|s| s.dock_edit_mode = false));
        let mut items = vec![
            MenuItem::new('\u{E710}', t("Add space"), add(false)),
            MenuItem::new('\u{E738}', t("Add separator"), add(true)),
        ];
        if !self.look().settings.dock_order.is_empty() {
            let original = self.later(|d| d.change_settings(|s| s.dock_order.clear()));
            items.push(MenuItem::new(
                '\u{E8CB}',
                t("Original order of the parts"),
                original,
            ));
        }
        items.extend([
            MenuItem::new('\u{E73E}', t("Finish editing"), finish),
            MenuItem::line(),
        ]);
        items
    }

    /// Edit mode: the part pressed with the left button, to be moved; the apps move one by one, the tray icons
    /// have their own presses.
    fn part_at(&self, b: Button, x: f32, y: f32) -> Option<&'static str> {
        if b != Button::Left || !self.look().settings.dock_edit_mode {
            return None;
        }
        if matches!(self.under(x, y), Some(Part::App(_) | Part::Tray(_))) {
            return None;
        }
        let l = self.layers()?;
        let found = l
            .places
            .parts
            .iter()
            .find(|(id, r)| *id != "apps" && r.contains(x, y));
        found.map(|(id, _)| *id)
    }

    /// Over the Start button, or at the start of the dock without it.
    fn start_point(&self) -> POINT {
        let r = self.layers().and_then(|l| l.places.start);
        self.above(r.map_or(0.0, |r| self.mid(r)))
    }

    fn pressed_key(&self, key: Key) -> Result<()> {
        match key {
            Key::Start => self.start.toggle(self.start_point(), &self.look().settings),
            Key::Search if self.start.shown() => Ok(()),
            Key::Search => self.start.toggle(self.start_point(), &self.look().settings),
            Key::PowerMenu => self.menu.open(self.power_menu(), self.start_point()),
            Key::Shortcut(i) => self.shortcut(keys::ACTIONS[i]),
            Key::Recorded(code) => self.settings_window.recorded(code),
            Key::Control => {
                let r = self.layers().and_then(|l| l.places.status);
                let at = self.above(r.map_or(0.0, |r| self.mid(r)));
                self.control.toggle(at, &self.look().settings)
            }
            Key::App(n) => {
                let look = self.look();
                let apps = look
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.kind == Kind::App);
                match apps.map(|(i, _)| i).nth(n) {
                    Some(i) => self.click(Part::App(i)),
                    None => Ok(()),
                }
            }
        }
    }

    /// What `--open` of a second start asks for, as numbered in `OPEN`.
    fn open_part(&self, what: usize) -> Result<()> {
        if what == OPEN_WORKSPACE {
            if let Some(name) = take_request(WORKSPACE_REQUEST) {
                self.open_workspace(name.trim());
            }
            return Ok(());
        }
        if what == PIN {
            let paths = take_request(PIN_REQUEST).unwrap_or_default();
            let there = |p: &&str| Path::new(p).exists();
            for path in paths.lines().map(str::trim).filter(there) {
                self.start.pin_path(path);
            }
            return Ok(());
        }
        if let Some(page) = what
            .checked_sub(SETTINGS_PAGE)
            .and_then(|i| SETTINGS_PAGES.get(i))
        {
            return self.open_settings(Some(page));
        }
        match OPEN.get(what).copied() {
            Some("start") => self.pressed_key(Key::Start),
            Some("search") => {
                self.start.use_settings(&self.look().settings);
                self.spotlight.toggle()
            }
            Some("control") => self.pressed_key(Key::Control),
            Some("calendar") => self.shortcut("calendar"),
            _ => self.open_settings(None),
        }
    }

    /// `--cycle` (debug only): after 4 s, 24 rounds of opening Start, the control center
    /// and the calendar (each open 1.2 s, then 0.4 s closed); memory, handles and GDI objects go into the log after the
    /// rounds 1, 8, 16 and 24.
    pub fn start_cycle(&self) {
        self.cycle.set(Some(0));
        self.window.timer(CYCLE, 4000);
    }

    fn cycle_step(&self) -> Result<()> {
        let Some(step) = self.cycle.get() else {
            self.window.stop_timer(CYCLE);
            return Ok(());
        };
        // the rounds with all three, then 16 rounds of each alone (which of them keeps something)
        const ALL: u32 = CYCLE_ROUNDS * 6;
        const ALONE: u32 = 16 * 2;
        let (round, part, closing) = if step < ALL {
            (step / 6 + 1, (step % 6) / 2, step % 2 == 1)
        } else {
            let s = step - ALL;
            (s % ALONE / 2 + 1, s / ALONE, s % 2 == 1)
        };
        let shown = match part {
            0 => self.start.shown(),
            1 => self.control.shown(),
            _ => self.calendar.shown(),
        };
        // opened, or closed when it is still open (it may have closed by itself)
        if closing == shown {
            match part {
                0 => self.pressed_key(Key::Start)?,
                1 => self.pressed_key(Key::Control)?,
                _ => self.shortcut("calendar")?,
            }
        }
        if step < ALL && closing && part == 2 && matches!(round, 1 | 8 | 16 | 24) {
            crate::diag::note(
                "Cycle",
                &format!("round {round}: {}", crate::diag::resources()),
            );
        }
        if step >= ALL && closing && matches!(round, 1 | 16) {
            let name = ["Start", "control center", "calendar"][part as usize % 3];
            crate::diag::note(
                "Cycle",
                &format!("{name} alone, round {round}: {}", crate::diag::resources()),
            );
        }
        let next = step + 1;
        if next >= ALL + 3 * ALONE {
            self.cycle.set(None);
            self.window.stop_timer(CYCLE);
        } else {
            self.cycle.set(Some(next));
            self.window.timer(CYCLE, if closing { 400 } else { 1200 });
        }
        Ok(())
    }

    /// The window of the settings, at a page when its id is given.
    pub fn open_settings(&self, page: Option<&str>) -> Result<()> {
        self.settings_window.open(&self.look().settings, page)
    }

    /// The setup guide over the dock (the first start, or Settings → General).
    pub fn open_guide(&self) -> Result<()> {
        self.guide.open(&self.look().settings)
    }

    /// At the first start (the settings say the guide was not done yet): the guide over the dock just shown.
    pub fn guide_if_first(&self) -> Result<()> {
        if self.look().settings.setup_done {
            return Ok(());
        }
        self.open_guide()
    }

    /// The system controls the search text finds: the sliders, switches and choices with their
    /// value, the actions, the saved workspaces.
    fn quick_controls(&self, text: &str) -> Vec<crate::quick_row::Found> {
        use crate::quick_row::{Found, Widget};
        use logic::quick_controls::{Kind, finds};
        let simple = logic::search::simple(text);
        let mut found = vec![];
        let armed = self.quick_armed.borrow().clone();
        for c in logic::quick_controls::find(&simple) {
            let mut widget = Widget::Text;
            let sub = match c.kind {
                Kind::Toggle => match self.control.quick_state(c.id) {
                    Some(on) => {
                        widget = Widget::Toggle(on);
                        String::new()
                    }
                    // the row says so, no switch that does nothing
                    None => t("Not available on this PC").to_string(),
                },
                Kind::Action if c.confirm => {
                    let again = armed
                        .as_ref()
                        .is_some_and(|(id, at)| id == c.id && at.elapsed() < ARMED);
                    if again {
                        t("Press Enter again to confirm")
                    } else {
                        t("Enter twice")
                    }
                    .to_string()
                }
                Kind::Action => t("Enter").to_string(),
                Kind::Slider | Kind::Choice => match self.control.quick_widget(c.id) {
                    Some(w) => {
                        widget = w;
                        String::new()
                    }
                    None => t("Not available on this PC").to_string(),
                },
            };
            found.push(Found {
                name: t(c.name).to_string(),
                sign: c.glyph,
                id: c.id.to_string(),
                sub,
                widget,
            });
        }
        let mut spaces: Vec<String> = self
            .workspaces()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        spaces.sort();
        for name in spaces {
            let words = format!(
                "workspace|pracovni prostor|{}",
                logic::search::simple(&name)
            );
            if finds(&words, &simple) {
                found.push(Found {
                    name: t1("Open workspace {0}", &name),
                    sign: '\u{E737}',
                    id: format!("ws:{name}"),
                    sub: t("Enter").to_string(),
                    widget: Widget::Text,
                });
            }
        }
        found
    }

    /// Runs a system control of the search; Restart and Shut down only at a second Enter within a few seconds.
    fn run_quick(&self, id: &str) -> bool {
        if let Some(name) = id.strip_prefix("ws:") {
            self.open_workspace(name);
            return true;
        }
        let Some(c) = logic::quick_controls::ALL.iter().find(|c| c.id == id) else {
            return true;
        };
        if c.confirm {
            let again = self
                .quick_armed
                .borrow()
                .as_ref()
                .is_some_and(|(armed, at)| armed == id && at.elapsed() < ARMED);
            if !again {
                *self.quick_armed.borrow_mut() = Some((id.to_string(), Instant::now()));
                return false;
            }
            *self.quick_armed.borrow_mut() = None;
        }
        match id {
            "lock" => programs::run_hidden("rundll32.exe", "user32.dll,LockWorkStation"),
            "sleep" => system::power::sleep(),
            "signout" => programs::run_hidden("shutdown.exe", "/l"),
            "restart" => programs::run_hidden("shutdown.exe", "/r /t 0"),
            "shutdown" => programs::run_hidden("shutdown.exe", "/s /t 0"),
            "bin" => shell::recycle_bin::empty(HWND::default()),
            "screenshot" => programs::open("ms-screenclip:", "", false),
            "clipboard" => {
                self.start.watch_clipboard(false);
                system::quick::clear_clipboard();
            }
            // a switch flips in place: the search stays
            id => {
                self.control.quick(id);
                return false;
            }
        }
        true
    }

    /// An own shortcut of the settings.
    fn shortcut(&self, action: &str) -> Result<()> {
        match action {
            "start" => self.pressed_key(Key::Start),
            "spotlight" => {
                self.start.use_settings(&self.look().settings);
                self.spotlight.toggle()
            }
            "powermenu" => self.pressed_key(Key::PowerMenu),
            "control" => self.pressed_key(Key::Control),
            "calendar" => {
                let r = self.layers().and_then(|l| l.places.clock);
                let at = self.above(r.map_or(0.0, |r| self.mid(r)));
                self.calendar.toggle(at, &self.look().settings)?;
                if self.calendar.shown() {
                    self.mark_seen()?;
                }
                Ok(())
            }
            "mute" => {
                self.watch.toggle_mute();
                Ok(())
            }
            "dnd" => {
                let _ = system::quiet::set(!system::quiet::is_on());
                self.watch.read();
                Ok(())
            }
            "desktop" => {
                shell::desktop::toggle_desktop();
                Ok(())
            }
            "ontop" => {
                let s = &self.look().settings;
                let a = self.window.ui().palette().accent.0;
                let accent = (a & 0xFF) << 16 | (a & 0xFF00) | (a >> 16 & 0xFF);
                shell::desktop::toggle_topmost(accent, s.dock_outline);
                Ok(())
            }
            "autohide" => self.change_settings(|s| s.auto_hide = !s.auto_hide),
            "zones" => self.change_settings(|s| s.zones_on = !s.zones_on),
            "zonelayout" => {
                let s = &self.look().settings;
                let (layout, name) = logic::zones::next(s.zone_layout, &s.zone_custom);
                self.change_settings(|s| s.zone_layout = layout)?;
                // an own layout has its own name, not translated
                let known = logic::zones::NAMES.iter().chain(&["Custom"]);
                let shown: &str = match known.copied().find(|&n| n == name) {
                    Some(n) => t(n),
                    None => &name,
                };
                self.info.show(&t1("Zones: {0}", shown))?;
                shell::zones::preview();
                Ok(())
            }
            "settings" => self.open_settings(None),
            "wsave" => self.ask_workspace(),
            "wopen" => self.workspace_menu(),
            _ => Ok(()),
        }
    }

    /// The saved workspaces (`workspaces.json`).
    pub fn workspaces(&self) -> config::workspaces::Workspaces {
        let text = std::fs::read_to_string(self.folder.join("workspaces.json")).unwrap_or_default();
        config::workspaces::read(&text)
    }

    /// Written only into the test copy.
    fn write_workspaces(&self, all: &config::workspaces::Workspaces) {
        let Some(folder) = &self.save else {
            return;
        };
        let text = config::workspaces::write(all);
        if let Err(e) = std::fs::write(folder.join("workspaces.json"), text) {
            crate::diag::error("workspaces.json", &e.to_string());
        }
    }

    /// The windows of the apps and their programs (Store apps cannot be told apart: not them).
    fn open_windows(&self) -> Vec<(isize, String)> {
        let look = self.look();
        let windows = look.entries.iter().flat_map(|e| &e.windows);
        // not the windows of this app (settings, a dialog)
        let me = std::env::current_exe().unwrap_or_default();
        windows
            .filter(|w| !w.program.is_empty())
            .filter(|w| !Path::new(&w.program).eq(&me))
            .filter(|w| {
                !w.program
                    .to_lowercase()
                    .ends_with("applicationframehost.exe")
            })
            .map(|w| (w.handle, w.program.clone()))
            .collect()
    }

    /// The open apps and their places under a name.
    pub fn save_workspace(&self, name: &str) {
        let places = self
            .open_windows()
            .into_iter()
            .filter_map(|(handle, path)| {
                let (x, y, w, h, max) = shell::desktop::window_place(handle)?;
                Some(config::workspaces::Place {
                    path,
                    x,
                    y,
                    w,
                    h,
                    max,
                })
            })
            .collect();
        let mut all = self.workspaces();
        config::workspaces::put(&mut all, name, places);
        self.write_workspaces(&all);
    }

    /// A shortcut of the workspace in the folder `Workspaces` of the settings, pinned to the dock: a click starts the
    /// program with `--workspace`, which the running dock opens.
    pub fn pin_workspace(&self, name: &str) {
        let (Some(folder), Ok(exe)) = (&self.save, std::env::current_exe()) else {
            return;
        };
        let folder = folder.join("Workspaces");
        let file: String = name
            .chars()
            .filter(|c| {
                !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                    && !c.is_control()
            })
            .collect();
        let link = folder
            .join(format!("{file}.lnk"))
            .to_string_lossy()
            .into_owned();
        let made = std::fs::create_dir_all(&folder).is_ok()
            && programs::write_link(
                &link,
                &exe.to_string_lossy(),
                &format!("--workspace \"{name}\""),
            )
            .is_ok();
        if !made {
            crate::diag::error("workspace", "the shortcut could not be written");
            return;
        }
        if let Err(e) = self.pin_paths(&[link]) {
            crate::diag::error("workspace", &e.to_string());
        }
    }

    pub fn delete_workspace(&self, name: &str) {
        let mut all = self.workspaces();
        all.retain(|w| w.0 != name);
        self.write_workspaces(&all);
    }

    /// Starts what is not running and moves the windows to their places; the apps get some seconds to open.
    pub fn open_workspace(&self, name: &str) {
        let Some((_, places)) = self.workspaces().into_iter().find(|w| w.0 == name) else {
            return;
        };
        let open = self.open_windows();
        let (mut pending, mut used) = (vec![], vec![]);
        for p in places {
            let free = open
                .iter()
                .find(|(h, path)| !used.contains(h) && path.eq_ignore_ascii_case(&p.path));
            if let Some((handle, _)) = free {
                used.push(*handle);
                shell::desktop::move_window(*handle, p.x, p.y, p.w, p.h, p.max);
                continue;
            }
            programs::open(&p.path, "", false);
            pending.push(p);
        }
        if !pending.is_empty() {
            *self.pending.borrow_mut() = (pending, 0, used);
            self.window.timer(WORKSPACE, 500);
        }
    }

    /// Every half a second, for at most 20 s: the new windows of the started apps go to their places.
    fn place_pending(&self) -> Result<()> {
        let open = self.open_windows();
        let mut pending = self.pending.borrow_mut();
        let (places, ticks, used) = &mut *pending;
        *ticks += 1;
        for (handle, path) in open {
            if used.contains(&handle) {
                continue;
            }
            if let Some(i) = places
                .iter()
                .position(|p| p.path.eq_ignore_ascii_case(&path))
            {
                let p = places.remove(i);
                used.push(handle);
                shell::desktop::move_window(handle, p.x, p.y, p.w, p.h, p.max);
            }
        }
        if places.is_empty() || *ticks >= 40 {
            places.clear();
            self.window.stop_timer(WORKSPACE);
        }
        Ok(())
    }

    /// The shortcut "Save a workspace": its name first.
    fn ask_workspace(&self) -> Result<()> {
        let me = self.me.get().cloned().unwrap_or_default();
        let count = self.workspaces().len();
        self.prompt.ask(
            t("Workspace"),
            t("Name of the workspace"),
            "",
            move |name| {
                let name = name.trim();
                if let Some(d) = me.upgrade() {
                    // empty: "Workspace 3"
                    let name = if name.is_empty() {
                        t1("Workspace {0}", count + 1)
                    } else {
                        name.to_string()
                    };
                    d.save_workspace(&name);
                    // the list of the settings shows it
                    if d.settings_window.shown()
                        && let Err(e) = d.settings_window.refresh_facts()
                    {
                        crate::diag::error("settings", &e.to_string());
                    }
                }
            },
        )
    }

    /// The shortcut "Open a workspace": a menu of the saved ones at the mouse.
    fn workspace_menu(&self) -> Result<()> {
        let mut items: Vec<MenuItem> = self
            .workspaces()
            .into_iter()
            .map(|(name, _)| {
                let open = name.clone();
                MenuItem::new(
                    '\u{E8A1}',
                    name,
                    self.later(move |d| {
                        d.open_workspace(&open);
                        Ok(())
                    }),
                )
            })
            .collect();
        if items.is_empty() {
            items.push(MenuItem::new(' ', t("No saved workspaces"), || {}).enabled(false));
        }
        let mut at = POINT::default();
        // SAFETY: a local struct.
        let _ = unsafe { GetCursorPos(&mut at) };
        self.menu.set_side(Side::Above);
        self.menu.open(items, at)
    }

    /// The menu of the Start button (Win+X): tools of Windows, then the power items and the desktop.
    fn power_menu(&self) -> Vec<MenuItem> {
        let s = &self.look().settings;
        let off = crate::items::split(&s.power_menu_hidden);
        let terminal = |admin: bool| {
            move || {
                let wt = std::env::var("LOCALAPPDATA")
                    .map(|l| format!(r"{l}\Microsoft\WindowsApps\wt.exe"));
                let wt = wt.ok().filter(|w| Path::new(w).exists());
                programs::open(wt.as_deref().unwrap_or("powershell.exe"), "", admin);
            }
        };
        let open = |what: &'static str| move || programs::open(what, "", false);
        let me = self.me.get().cloned();
        let search = move || {
            if let Some(d) = me.as_ref().and_then(Weak::upgrade) {
                let _ = d.pressed_key(Key::Search);
            }
        };
        let groups: [Vec<Tool>; 3] = [
            vec![
                (
                    "Installed apps",
                    '\u{E71D}',
                    Box::new(open("ms-settings:appsfeatures")),
                ),
                (
                    "Power options",
                    '\u{E945}',
                    Box::new(open("ms-settings:powersleep")),
                ),
                ("Event Viewer", '\u{E9F9}', Box::new(open("eventvwr.msc"))),
                ("System", '\u{E770}', Box::new(open("ms-settings:about"))),
                ("Device Manager", '\u{E772}', Box::new(open("devmgmt.msc"))),
                (
                    "Network connections",
                    '\u{E839}',
                    Box::new(open("ms-settings:network")),
                ),
                (
                    "Disk Management",
                    '\u{EDA2}',
                    Box::new(open("diskmgmt.msc")),
                ),
                (
                    "Computer Management",
                    '\u{E912}',
                    Box::new(open("compmgmt.msc")),
                ),
                ("Terminal", '\u{E756}', Box::new(terminal(false))),
                ("Terminal (Admin)", '\u{E7EF}', Box::new(terminal(true))),
            ],
            vec![
                ("Task Manager", '\u{E9D9}', Box::new(open("taskmgr.exe"))),
                ("Settings", '\u{E713}', Box::new(open("ms-settings:"))),
                ("File Explorer", '\u{EC50}', Box::new(open("explorer.exe"))),
                ("Search", '\u{E721}', Box::new(search)),
                ("Run", '\u{E756}', Box::new(|| keys::tap(&[VK_LWIN, VK_R]))),
            ],
            vec![(
                "Desktop",
                '\u{E7F4}',
                Box::new(|| keys::tap(&[VK_LWIN, VK_D])),
            )],
        ];
        let mut pool: Vec<Tool> = groups.into_iter().flatten().collect();
        let mut take = |id: &str| {
            let at = pool.iter().position(|t| t.0 == id)?;
            Some(pool.remove(at))
        };
        let order = crate::items::ordered(&crate::items::MENU, &s.power_menu_order);
        let mut groups: Vec<Vec<Tool>> = order
            .iter()
            .map(|g| {
                g.iter()
                    .filter(|id| !off.contains(id))
                    .filter_map(|id| take(id))
                    .collect()
            })
            .collect();
        let desktop = groups.pop().unwrap_or_default();
        let mut items = vec![];
        for shown in groups {
            if !items.is_empty() && !shown.is_empty() {
                items.push(MenuItem::line());
            }
            for (id, glyph, run) in shown {
                items.push(MenuItem::new(glyph, t(id), run));
            }
        }
        // as Windows: the power items in one submenu "Shut down or sign out", then Desktop
        let power: Vec<MenuItem> = crate::start::shown_power(s)
            .concat()
            .into_iter()
            .map(|id| {
                MenuItem::new(crate::start::power_glyph(id), t(id), move || {
                    crate::start::run_power(id)
                })
            })
            .collect();
        if !power.is_empty() {
            if !items.is_empty() {
                items.push(MenuItem::line());
            }
            items.push(MenuItem::sub('\u{E7E8}', t("Shut down or sign out"), power));
        }
        // Desktop goes with the power items, as in Windows
        for (id, glyph, run) in desktop {
            items.push(MenuItem::new(glyph, t(id), run));
        }
        items
    }

    /// The window to its new place: only its length changing (an app opened or closed) goes
    /// smoothly, 300 ms with a soft start and stop (220 ms and only a soft stop for a new goal in the middle); the
    /// content is drawn for the new place at once and kept where it will be on the screen, so the icons do not jump
    /// while the glass grows or shrinks around them. The first placement, another edge or thickness and animations off
    /// go at once.
    fn move_to(&self, to: RECT, side: bool) -> Result<()> {
        let now = self
            .shown_rect
            .get()
            .unwrap_or_else(|| self.window.bounds());
        let length_only = if side {
            now.left == to.left && now.right - now.left == to.right - to.left
        } else {
            now.top == to.top && now.bottom - now.top == to.bottom - to.top
        };
        let speed = self.window.ui().speed();
        if self.shown_rect.get() != Some(to) {
            self.resized.set(Instant::now());
        }
        let animate = self.shown_rect.get().is_some()
            && self.window.visible()
            && length_only
            && speed > 0.0
            && self.sizing.get().is_none()
            && now != to;
        if !animate {
            self.moving.set(None);
            self.window.stop_timer(MOVE);
            self.shown_rect.set(Some(to));
            self.window.place(to);
            return self.keep_content(to, to);
        }
        // the same goal: the running animation goes on (starting it again with each change made it jerk)
        if let Some(m) = self.moving.get()
            && m.to == to
        {
            return self.keep_content(now, to);
        }
        let retarget = self.moving.get().is_some();
        self.moving.set(Some(Moving {
            from: now,
            to,
            since: Instant::now(),
            retarget,
        }));
        self.window.timer(MOVE, ui::fade::FRAME_MS);
        self.keep_content(now, to)
    }

    /// The content in the window at `shown`, where it is on the screen at the goal `to`.
    /// The parts and apps of a new building glide from where they were (`before`, in the window at `old_to`) to their
    /// new places in the window at `to`, with the curve and the length of the window's own move; new ones come up.
    fn glide_from(
        &self,
        before: &[(String, Vector2)],
        old_to: RECT,
        to: RECT,
        named: &[(String, Visual, Vector2)],
    ) -> Result<()> {
        let speed = self.window.ui().speed();
        if speed <= 0.0 {
            return Ok(());
        }
        // as long as the window moves now (`move_step`), or as a move of its own
        let (length, in_out) = match self.moving.get() {
            Some(m) if m.retarget => (220.0, false),
            _ => (300.0, true),
        };
        let shift = Vector2 {
            X: (old_to.left - to.left) as f32,
            Y: (old_to.top - to.top) as f32,
        };
        for (key, v, now) in named {
            match before.iter().find(|(k, _)| k == key) {
                Some((_, was)) => {
                    let from = *was + shift;
                    if (from.X - now.X).abs() >= 1.0 || (from.Y - now.Y).abs() >= 1.0 {
                        // the tray layer lies at 0: it moves by the way of its first icon
                        let (from, end) = if key == "tray" {
                            (from - *now, Vector2::default())
                        } else {
                            (from, *now)
                        };
                        motion::glide(v, from, end, length * speed, in_out)?;
                    }
                }
                None => motion::grow_in(v, length * speed)?,
            }
        }
        Ok(())
    }

    fn keep_content(&self, shown: RECT, to: RECT) -> Result<()> {
        let offset = windows_numerics::Vector3 {
            X: (to.left - shown.left) as f32,
            Y: (to.top - shown.top) as f32,
            Z: 0.0,
        };
        self.window.content().SetOffset(offset)
    }

    /// A frame of the animation of the place.
    fn move_step(&self) -> Result<()> {
        let Some(m) = self.moving.get() else {
            self.window.stop_timer(MOVE);
            return Ok(());
        };
        let length = if m.retarget { 220.0 } else { 300.0 } * self.window.ui().speed();
        let t = (m.since.elapsed().as_secs_f32() * 1000.0 / length.max(1.0)).min(1.0);
        // a soft start and stop; a change already under way only slows down at the end
        let k = if m.retarget {
            1.0 - (1.0 - t).powi(3)
        } else if t < 0.5 {
            4.0 * t * t * t
        } else {
            1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
        };
        let lerp = |a: i32, b: i32| a + ((b - a) as f32 * k).round() as i32;
        let r = RECT {
            left: lerp(m.from.left, m.to.left),
            top: lerp(m.from.top, m.to.top),
            right: lerp(m.from.right, m.to.right),
            bottom: lerp(m.from.bottom, m.to.bottom),
        };
        if self.shown_rect.get() != Some(r) {
            self.shown_rect.set(Some(r));
            self.window.place(r);
            self.keep_content(r, m.to)?;
        }
        if t >= 1.0 {
            self.moving.set(None);
            self.window.stop_timer(MOVE);
        }
        Ok(())
    }

    /// A press on the dock (also the one on the second monitor) closes the open pop-ups; the one the pressed part opens stays: its click closes it (a toggle).
    pub(crate) fn dismiss_popups(&self, button: Button, part: Option<Part>) {
        let keep = match (button, part) {
            (_, Some(Part::Status)) => Keep::Control,
            (Button::Left, Some(Part::Clock)) => Keep::Calendar,
            (Button::Left, Some(Part::Start | Part::Extra(Extra::Search))) => Keep::Start,
            (Button::Left, Some(Part::Arrow)) => Keep::Overflow,
            (Button::Left, Some(Part::Lang | Part::Usb)) => Keep::Menu,
            _ => Keep::Nothing,
        };
        self.dismiss_except(keep);
    }

    /// A tray icon was clicked: the menu its app may open is closed by the next press on the dock.
    pub(crate) fn tray_clicked(&self, button: Button) {
        self.app_menu.set(Some(button));
    }

    /// The menu of a tray app is still open: the dock takes the foreground, so the app loses it and closes its menu,
    /// as when the taskbar of Windows is clicked (the dock itself never takes it on a click, the user 2026-12-14: the
    /// menu of Steam stayed open).
    fn close_app_menu(&self) {
        use windows::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetWindowLongW,
            GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        };
        let Some(button) = self.app_menu.take() else {
            return;
        };
        // SAFETY: plain calls on windows that may be gone: they fail then.
        let open = unsafe {
            let front = GetForegroundWindow();
            let mut process = 0;
            GetWindowThreadProcessId(front, Some(&mut process));
            let menu = FindWindowW(windows::core::w!("#32768"), None)
                .is_ok_and(|m| IsWindowVisible(m).as_bool());
            let style = GetWindowLongW(front, GWL_STYLE) as u32;
            let ex = GetWindowLongW(front, GWL_EXSTYLE) as u32;
            // a menu drawn by the app itself (Steam: a pop-up tool window on top); after a right click whatever
            // the app put in front is its menu (a left click may have opened its window, that one stays)
            let own_menu = button == Button::Right
                || (style & WS_POPUP.0 != 0 && ex & (WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) != 0);
            !front.is_invalid()
                && process != std::process::id()
                && (menu || !IsWindowVisible(front).as_bool() || own_menu)
        };
        if open {
            self.window.activate();
        }
    }

    /// Closes the pop-ups but `keep` (the dock, the second dock and the top bar).
    pub(crate) fn dismiss_except(&self, keep: Keep) {
        self.close_app_menu();
        if keep != Keep::Control {
            self.control.close_now();
        }
        if keep != Keep::Calendar {
            self.calendar.close_now();
        }
        if keep != Keep::Start {
            self.start.close_now();
        }
        if keep != Keep::Overflow
            && let Some(t) = self.tray()
        {
            t.overflow.close_now();
        }
        if self.menu.shown() {
            self.menu.hide();
            // the language, the drives or the system menu: their menu was open, the click only closes it
            self.menu_closed.set(keep == Keep::Menu);
        }
    }

    /// While a pop-up is open the presses of the mouse are watched everywhere (`outside`), else not.
    fn watch_outside(&self) {
        let overflow = self.tray().is_some_and(|t| t.overflow.shown());
        let open = self.control.shown()
            || self.calendar.shown()
            || self.start.shown()
            || self.menu.shown()
            || overflow;
        crate::outside::watch(open, self.window.hwnd(), OUTSIDE);
    }

    /// Presses seen by `outside`: one on the dock whose own message did not come closes the pop-ups as that message
    /// would; one outside every window of the dock closes them all. The windows of the dock handle their own presses.
    fn outside_presses(&self) {
        use windows::Win32::UI::WindowsAndMessaging::{
            GA_ROOT, GetAncestor, GetWindowThreadProcessId, WindowFromPoint,
        };
        self.window.stop_timer(OUTSIDE);
        for (at, button) in crate::outside::take() {
            // SAFETY: plain calls; they fail for a window that is gone.
            let root = unsafe { GetAncestor(WindowFromPoint(at), GA_ROOT) };
            if root == self.window.hwnd() {
                let came = self
                    .last_down
                    .get()
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(500));
                if !came {
                    let (b, s) = (self.window.bounds(), self.window.scale());
                    let (x, y) = ((at.x - b.left) as f32 / s, (at.y - b.top) as f32 / s);
                    crate::diag::write("Outside", "a press on the dock without its message");
                    self.dismiss_popups(button, self.under(x, y));
                }
                continue;
            }
            let mut process = 0;
            // SAFETY: a local value.
            unsafe { GetWindowThreadProcessId(root, Some(&mut process)) };
            if process != std::process::id() {
                self.dismiss_except(Keep::Nothing);
            }
        }
        self.watch_outside();
    }

    /// The press closed the menu the released part would open: true once.
    pub(crate) fn menu_was_closed(&self) -> bool {
        self.menu_closed.take()
    }

    /// The right button on a part: `x` along the dock, `at` the point in the dock.
    #[allow(clippy::too_many_lines)]
    fn open_menu(&self, part: Option<Part>, x: f32, at: (f32, f32)) -> Result<()> {
        if part == Some(Part::Start) {
            return self.menu.open(self.power_menu(), self.start_point());
        }
        if part == Some(Part::Extra(Extra::Bin)) {
            let empty = self.later(|d| {
                shell::recycle_bin::empty(d.window.hwnd());
                d.update_bin(true)
            });
            let full = self.bin.borrow().0 != 0;
            let items = vec![
                MenuItem::new('\u{E8A7}', t("Open"), shell::recycle_bin::open),
                MenuItem::new('\u{E74D}', t("Empty Recycle Bin"), empty).enabled(full),
            ];
            return self.menu.open(items, self.above(x));
        }
        let r = part.and_then(|p| self.layers().and_then(|l| place_of(&l.places, p)));
        match (part, r) {
            // the right button on the status icons opens the control center too
            // the shield and the update signs have menus of their own
            (Some(Part::Status), Some(r)) => {
                let (mx, my) = at;
                let gfx = self.window.ui().gfx();
                let local = Rect::new(0.0, 0.0, r.w, r.h);
                let special = self
                    .signs
                    .borrow()
                    .special_at(gfx, local, mx - r.x, my - r.y);
                let items = special.map(|k| self.status_menu(k)).unwrap_or_default();
                if items.is_empty() {
                    return self
                        .control
                        .toggle(self.above(self.mid(r)), &self.look().settings);
                }
                return self.menu.open(items, self.above(self.mid(r)));
            }
            // the language: the same menu as the left button
            (Some(Part::Lang), Some(r)) => {
                return self
                    .menu
                    .open(self.language_menu(), self.above(self.mid(r)));
            }
            // the clock: the menu of the clock of the taskbar of Windows
            (Some(Part::Clock), Some(r)) => {
                return self.menu.open(clock_menu(), self.above(self.mid(r)));
            }
            _ => {}
        }
        let items = match part {
            Some(Part::App(i)) => self.app_menu(i),
            // a right click on the dock itself: in edit mode spaces and lines (after the pinned apps, then dragged where
            // they belong), Task Manager, the settings, quit (the taskbar of Windows comes back)
            _ => self
                .edit_items()
                .into_iter()
                .chain([
                    MenuItem::new('\u{E9D9}', t("Task Manager"), || {
                        programs::open("taskmgr.exe", "", false);
                    }),
                    MenuItem::new(
                        '\u{E713}',
                        t("Settings"),
                        self.later(|d| d.open_settings(None)),
                    ),
                    MenuItem::line(),
                    MenuItem::new('\u{E7E8}', t("Quit"), quit),
                ])
                .collect(),
        };
        self.menu.open(items, self.above(x))
    }

    /// The pressed pin follows the mouse, a line shows its new place.
    fn drag_to(&self, x: f32) -> Result<bool> {
        let (Some(mut d), Some(l)) = (self.drag.get(), self.layers()) else {
            return Ok(false);
        };
        if !d.moving {
            if (x - d.from).abs() < DRAG_START {
                return Ok(true);
            }
            d.moving = true;
            self.drag.set(Some(d));
            self.tip.hide();
            self.preview.hide();
            self.window.stop_timer(PREVIEW);
            self.point(None)?;
        }
        let (p, side) = (&l.places, l.places.vertical);
        let put = |along: f32, across: f32| {
            if side {
                l.line.place(across, along)
            } else {
                l.line.place(along, across)
            }
        };
        if let Some(part) = d.part {
            let parts: Vec<(&'static str, Rect)> = p
                .parts
                .iter()
                .map(|(id, r)| (*id, p.lying(&[*r])[0]))
                .collect();
            let (_, at) = crate::layout::part_place(&parts, part, x);
            let across = p.lying(&[p.parts[0].1])[0].y;
            put(at - 1.0, across)?;
            l.line.visual()?.SetOpacity(1.0)?;
            return Ok(true);
        }
        let look = self.look();
        let lying = p.lying(&p.apps);
        let Some(&r) = lying.get(d.entry) else {
            return Ok(true);
        };
        let place = |i: usize, along: f32| -> Result<()> {
            let r = lying[i];
            let (x, y) = if side { (r.y, along) } else { (along, r.y) };
            if let Some(m) = l.app_marks.get(i) {
                m.place(x, y)?;
            }
            l.apps[i].place(x, y)
        };
        // the dragged icon follows the mouse, over the others and a little bigger (lifted)
        let ends = (0.0, p.width - r.w);
        place(d.entry, (x - r.w / 2.0).clamp(ends.0, ends.1))?;
        let slot = apps::drag_place(&look.entries, &lying, d.entry, x).map(|(_, slot)| slot);
        if d.slot.is_none() {
            let dragged = l.apps[d.entry].visual()?;
            self.window.to_top(&dragged)?;
            l.apps[d.entry].set_scale(DRAG_LIFT)?;
            // the others glide aside
            let length = DRAG_GLIDE * self.window.ui().speed();
            for (i, a) in l.apps.iter().chain(&l.app_marks).enumerate() {
                if i != d.entry && i != d.entry + l.apps.len() {
                    motion::soften_offset(&a.visual()?, length)?;
                }
            }
            if let Some(m) = l.app_marks.get(d.entry) {
                self.window.to_top(&m.visual()?)?;
            }
            l.line.visual()?.SetOpacity(0.0)?;
        }
        // the others make room where it goes (only when that changes: the glide is not started again)
        let at = slot.unwrap_or(d.entry);
        if d.slot != Some(at) {
            for i in (0..l.apps.len().min(lying.len())).filter(|&i| i != d.entry) {
                place(i, lying[i].x + apps::drag_shift(&lying, d.entry, at, i))?;
            }
            self.drag.set(Some(Drag {
                slot: Some(at),
                ..d
            }));
        }
        Ok(true)
    }

    /// True when a drag ended here: no click then.
    fn drop(&self, x: f32, on_bin: bool) -> Result<bool> {
        let Some(d) = self.drag.take() else {
            return Ok(false);
        };
        self.window.release_capture();
        if !d.moving {
            return Ok(false);
        }
        self.pressed.set(None);
        if let Some(part) = d.part {
            let parts: Vec<(&'static str, Rect)> = self
                .layers()
                .map(|l| {
                    let p = &l.places;
                    p.parts
                        .iter()
                        .map(|(id, r)| (*id, p.lying(&[*r])[0]))
                        .collect()
                })
                .unwrap_or_default();
            let (before, _) = crate::layout::part_place(&parts, part, x);
            // the order is stored for all docks
            let order = crate::layout::moved(&self.look().settings.dock_order, part, before);
            self.change_settings(|s| s.dock_order = order)?;
            self.build()?;
            return Ok(true);
        }
        // onto the Recycle Bin: unpinned
        if let (true, Some(pin)) = (on_bin, d.pin) {
            let known = self.pins.borrow().get(pin).cloned();
            self.change_pins(|pins| {
                if pins.get(pin) == known.as_ref() {
                    pins.remove(pin);
                }
            })?;
            self.build()?;
            return Ok(true);
        }
        let (look, l) = (self.look(), self.layers());
        let to = l.as_ref().and_then(|l| {
            let lying = l.places.lying(&l.places.apps);
            apps::drag_place(&look.entries, &lying, d.entry, x).map(|(to, _)| to)
        });
        drop(l);
        drop(look);
        self.put_dragged(d.entry, d.pin, to)?;
        // the icons go to their new places (or back): the building glides the dragged one from where it was let go
        self.build()?;
        Ok(true)
    }

    /// The dragged app `entry` (the pin `pin`) let go: moved among the pins, pinned, or moved among the running apps.
    /// Shared with the docks of the other monitors.
    pub fn put_dragged(
        &self,
        entry: usize,
        pin: Option<usize>,
        to: Option<apps::DragTo>,
    ) -> Result<()> {
        let look = self.look();
        let Some(e) = look.entries.get(entry).cloned() else {
            return Ok(());
        };
        let shown: Vec<String> = look
            .entries
            .iter()
            .filter(|e| e.pin.is_none() && e.kind == Kind::App)
            .filter_map(|e| e.program.clone())
            .collect();
        drop(look);
        match (to, pin) {
            (Some(apps::DragTo::Pin(to)), Some(pin)) if to != pin => {
                let known = self.pins.borrow().get(pin).cloned();
                self.change_pins(|pins| {
                    if pins.get(pin) == known.as_ref() {
                        let moved = pins.remove(pin);
                        pins.insert(to.min(pins.len()), moved);
                    }
                })
            }
            // a running app let go among the pins: pinned there (as "Pin to taskbar" of its menu)
            (Some(apps::DragTo::Pin(to)), None) => {
                let Some(program) = e.program.clone() else {
                    return Ok(());
                };
                let new = Pin {
                    path: Some(program),
                    name: Some(e.name.clone()),
                    ..Default::default()
                };
                self.change_pins(|pins| pins.insert(to.min(pins.len()), new))
            }
            // among the running apps that are not pinned, for this run
            (Some(apps::DragTo::Running(to)), None) => {
                if let Some(program) = &e.program {
                    *self.running_order.borrow_mut() = apps::moved_running(&shown, program, to);
                    self.update_apps()?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The first showing of the dock, with all it shows already read.
    fn show_first(&self) -> Result<()> {
        self.window.stop_timer(FIRST);
        if self.first_shown.replace(true) {
            return Ok(());
        }
        let ms = self.made.elapsed().as_millis();
        crate::diag::write("Dock", &format!("shown {ms} ms after the start"));
        self.window.timer(GLASS, GLASS_CHECKS[0]);
        self.apply_visible()
    }

    /// The glass made right after the sign-in stays a solid colour: Windows draws the backdrop of that compositor
    /// never, also when the brush is made again (2026-12-09: twice so at the start with Windows, fine after a restart
    /// of the dock). So a few seconds after the start the dock looks at three points of its own background on the
    /// screen: all of them exactly the solid colour means no glass, and the dock starts once again.
    fn check_glass(&self) -> Result<()> {
        self.window.stop_timer(GLASS);
        let n = self.glass_checks.get() + 1;
        self.glass_checks.set(n);
        let again = || {
            if let Some(ms) = GLASS_CHECKS.get(n) {
                self.window.timer(GLASS, *ms);
            }
        };
        let look = self.look();
        // a solid dock is right then; started again twice already (at sign-in, see `wait_for_desktop`), never again
        let again_before = std::env::args().filter(|a| a == "--glass-again").count();
        if !self.window.ui().glass()
            || look.settings.background_opacity >= 90.0
            || again_before >= GLASS_RESTARTS
        {
            return Ok(());
        }
        // only the bare dock is looked at: nothing under the mouse, nothing open, nothing moving
        if !self.window.visible()
            || self.hot.get().is_some()
            || self.busy()
            || self.moving.get().is_some()
        {
            again();
            return Ok(());
        }
        let b = self.window.bounds();
        let vertical = self.layers().is_some_and(|l| l.places.vertical);
        // 3 pixels inside the edge away from the screen edge (above the icons), at a quarter, the half and three
        // quarters of the length
        let points: Vec<POINT> = [0.25, 0.5, 0.75]
            .iter()
            .map(|k| {
                if vertical {
                    POINT {
                        x: (b.left + b.right) / 2,
                        y: b.top + ((b.bottom - b.top) as f32 * k) as i32,
                    }
                } else {
                    POINT {
                        x: b.left + ((b.right - b.left) as f32 * k) as i32,
                        y: b.top + 3,
                    }
                }
            })
            .collect();
        let [_, r, g, bl] = self.window.ui().palette().solid.argb();
        let near = |a: u32, b: u8| (a as i32 - b as i32).abs() <= 2;
        let hwnd = self.window.hwnd();
        // SAFETY: plain calls; the screen DC is released after its use.
        let solid = unsafe {
            let dc = GetDC(None);
            let solid = points.iter().all(|p| {
                let mine = GetAncestor(WindowFromPoint(*p), GA_ROOT) == hwnd;
                let c = GetPixel(dc, p.x, p.y).0;
                mine && c != u32::MAX
                    && near(c & 0xFF, r)
                    && near((c >> 8) & 0xFF, g)
                    && near((c >> 16) & 0xFF, bl)
            });
            ReleaseDC(None, dc);
            solid
        };
        if !solid {
            again();
            return Ok(());
        }
        crate::diag::write(
            "Dock",
            "the glass did not come after the start: the dock starts again",
        );
        self.start_again();
        Ok(())
    }

    /// A new dock with the same options, once this one ended (`--wait-pid`), and this one ends.
    fn start_again(&self) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let mut args: Vec<String> = vec![];
        let mut given = std::env::args().skip(1);
        while let Some(a) = given.next() {
            if a == "--wait-pid" {
                given.next();
            } else {
                args.push(a);
            }
        }
        args.extend([
            "--wait-pid".into(),
            std::process::id().to_string(),
            "--glass-again".into(),
        ]);
        if std::process::Command::new(exe).args(&args).spawn().is_ok() {
            quit();
        }
    }

    /// Shown unless an app is full screen or auto-hide took it away.
    fn apply_visible(&self) -> Result<()> {
        let show = self.first_shown.get() && !self.away_full.get() && !self.away_hidden.get();
        if show == self.window.visible() {
            return Ok(());
        }
        if show {
            self.window.show();
            self.build()
        } else {
            self.tip.hide();
            self.preview.hide();
            self.magnifying.set(false);
            self.point(None)?;
            self.window.hide();
            Ok(())
        }
    }

    /// A popup or a menu of the dock is open, or something is dragged.
    fn busy(&self) -> bool {
        self.menu.shown()
            || self.start.shown()
            || self.preview.shown().is_some()
            || self.drag.get().is_some()
    }

    fn check_full_screen(&self) -> Result<()> {
        let mut check = self.full_screen.borrow_mut();
        if self.start.shown() {
            check.forget();
        }
        // SAFETY: a plain call.
        let monitor = unsafe { MonitorFromWindow(self.window.hwnd(), MONITOR_DEFAULTTONEAREST) };
        let (bounds, _) = monitor_bounds(self.monitor());
        let full = !self.start.shown() && !self.menu.shown() && check.check(monitor, bounds);
        drop(check);
        let popup = self.start.shown() || self.menu.shown();
        let seconds = self.seconds.borrow().clone();
        for d in seconds {
            d.check_full_screen(popup)?;
        }
        if self.away_full.replace(full) == full {
            return Ok(());
        }
        self.apply_visible()
    }

    /// The window in front lies over the dock.
    fn covered(&self) -> bool {
        // SAFETY: plain calls on a window that may be gone: they fail then.
        unsafe {
            let front = GetForegroundWindow();
            let mut r = RECT::default();
            if front.is_invalid()
                || fullscreen::is_shell_or_own(front)
                || IsIconic(front).as_bool()
                || GetWindowRect(front, &mut r).is_err()
            {
                return false;
            }
            let b = self.window.bounds();
            r.left < b.right && r.right > b.left && r.top < b.bottom && r.bottom > b.top
        }
    }

    /// Away after a moment without the mouse (with dodge only while a window covers it), back at the edge.
    fn auto_hide(&self) -> Result<()> {
        let busy = self.busy();
        let seconds = self.seconds.borrow().clone();
        for d in seconds {
            d.auto_hide(busy, AUTO_HIDE_MS)?;
        }
        let s = &self.look().settings;
        let mut c = POINT::default();
        // SAFETY: a local struct.
        if !s.auto_hide || unsafe { GetCursorPos(&mut c) }.is_err() {
            return Ok(());
        }
        let (screen, _) = monitor_bounds(self.monitor());
        let b = self.window.bounds();
        let at_edge = match self.look().settings.dock_position {
            1 => c.x <= screen.left + 1 && c.y >= b.top && c.y < b.bottom,
            2 => c.x >= screen.right - 2 && c.y >= b.top && c.y < b.bottom,
            3 => c.y <= screen.top + 1 && c.x >= b.left && c.x < b.right,
            _ => c.y >= screen.bottom - 2 && c.x >= b.left && c.x < b.right,
        };
        let stays = self.busy() || s.auto_hide_dodge && !self.covered();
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
        let away = self.mouse_away.get() + AUTO_HIDE_MS;
        self.mouse_away.set(away);
        if (away as f64) < s.auto_hide_delay * 1000.0 {
            return Ok(());
        }
        self.away_hidden.set(true);
        self.apply_visible()
    }

    fn handle(&self, e: Event) -> Result<()> {
        match e {
            Event::Move(x, y) => {
                if self.move_edit()? {
                    return Ok(());
                }
                if self.tray_drag_to(x, y)? {
                    return Ok(());
                }
                if self.drag_to(self.along(x, y))? && self.drag.get().is_some_and(|d| d.moving) {
                    return Ok(());
                }
                self.point(Some((x, y)))
            }
            // the mouse is held by the dock
            Event::Leave
                if self.drag.get().is_some()
                    || self.tray_drag.get().is_some()
                    || self.sizing.get().is_some() =>
            {
                Ok(())
            }
            Event::Leave => {
                self.pressed.set(None);
                self.point(None)
            }
            Event::Down(b, x, y) => {
                self.pressed.set(self.under(x, y));
                self.last_down.set(Some(Instant::now()));
                self.dismiss_popups(b, self.under(x, y));
                // edit mode: a grip, or an empty place to drag the dock to another edge
                if b == Button::Left && self.press_edit(x, y) {
                    return Ok(());
                }
                // a pin, or a running app that is not pinned (the user, 2026-11-23: they could not be moved)
                let movable = |i: usize| {
                    let look = self.look();
                    let e = &look.entries[i];
                    let running =
                        e.kind == Kind::App && !e.windows.is_empty() && e.program.is_some();
                    (e.pin.is_some() || running).then_some(e.pin)
                };
                // an icon of the area: dragged, or clicked when let go in place
                if let (Button::Left, Some(Part::Tray(i))) = (b, self.under(x, y))
                    && !tray_drag::ctrl()
                {
                    self.tray_drag.set(Some(tray_drag::TrayDrag {
                        icon: i,
                        from: self.along(x, y),
                        at: cursor(),
                        moving: false,
                    }));
                    self.window.capture();
                }
                if let (Button::Left, Some(Part::App(i))) = (b, self.under(x, y))
                    && let Some(pin) = movable(i)
                {
                    self.drag.set(Some(Drag {
                        entry: i,
                        pin,
                        from: self.along(x, y),
                        moving: false,
                        part: None,
                        slot: None,
                    }));
                    self.window.capture();
                } else if let Some(part) = self.part_at(b, x, y) {
                    self.drag.set(Some(Drag {
                        entry: 0,
                        pin: None,
                        from: self.along(x, y),
                        moving: false,
                        part: Some(part),
                        slot: None,
                    }));
                    self.window.capture();
                }
                if let Some(Part::Tray(i)) = self.under(x, y)
                    && let (Some(t), Some((icon, _))) = (self.tray(), self.tray_icon(i))
                {
                    t.clicks.down(&icon, b);
                }
                Ok(())
            }
            Event::Up(Button::Left, _, _) if self.release_edit()? => Ok(()),
            Event::Up(Button::Left, x, y) if self.tray_drop(x, y)? => Ok(()),
            Event::Up(Button::Left, x, y)
                if self.drop(
                    self.along(x, y),
                    self.under(x, y) == Some(Part::Extra(Extra::Bin)),
                )? =>
            {
                Ok(())
            }
            Event::Up(b, x, y) => self.release(b, x, y),
            Event::Timer(PREVIEW) => {
                self.window.stop_timer(PREVIEW);
                match self.hot.get() {
                    Some(Part::App(i)) => self.show_preview(i),
                    _ => Ok(()),
                }
            }
            Event::Timer(HIDE) => {
                let look = self.look();
                let of_icon = match self.hot.get() {
                    Some(Part::App(i)) => Some(look.entries[i].key().to_string()),
                    _ => None,
                };
                if !self.preview.hovered() && (of_icon.is_none() || of_icon != self.preview.shown())
                {
                    self.window.stop_timer(HIDE);
                    self.preview.hide();
                }
                Ok(())
            }
            Event::Wheel(wheel) => {
                let look = self.look();
                if self.hot.get() == Some(Part::Status) {
                    self.watch.change_volume(wheel.signum() * 0.02);
                }
                if let Some(Part::App(i)) = self.hot.get()
                    && let Some(w) = preview::next(&look.entries[i], wheel)
                {
                    programs::bring_forward(w.hwnd());
                }
                Ok(())
            }
            Event::Timer(AUTO_HIDE) => self.auto_hide(),
            Event::Timer(OUTSIDE) => {
                self.outside_presses();
                Ok(())
            }
            Event::Timer(MOVE) => self.move_step(),
            Event::Timer(FADE_TIMER) => self.fade_step(),
            Event::Timer(WORKSPACE) => self.place_pending(),
            Event::Request(what) => self.open_part(what),
            Event::Wake => {
                if self.keys.is_some() {
                    for key in Hook::take() {
                        self.pressed_key(key)?;
                    }
                }
                self.control.refresh()?;
                self.soon();
                // the foreground changed, or a window moved
                self.check_full_screen()?;
                self.take_weather()?;
                self.take_gone_pins()?;
                self.take_web_icons()?;
                self.update_desks()?;
                self.update_mail()?;
                self.update_language()
            }
            // nothing moves under a pressed button, the click would be lost
            Event::Timer(SOON) if self.pressed.get().is_none() && self.drag.get().is_none() => {
                self.window.stop_timer(SOON);
                self.waiting.set(false);
                self.update_apps()?;
                self.update_status()?;
                self.update_tray()
            }
            Event::Timer(TRAY_GLIDE) => self.tray_glide(),
            Event::Timer(TRAY_ARROW) => self.tray_arrow_held(),
            Event::Timer(GLASS) => self.check_glass(),
            Event::Timer(FIRST) => {
                let ready = self.watch.ready() && self.resized.get().elapsed() >= FIRST_STILL;
                if ready || self.made.elapsed() >= FIRST_LATEST {
                    self.show_first()?;
                }
                Ok(())
            }
            Event::Timer(CYCLE) => self.cycle_step(),
            Event::Timer(TICK) => {
                // the GPU was reset (a new driver): all windows get new devices and are drawn again
                self.window.ui().recover_if_lost();
                // a copy: Windows can end the session in the middle of the check
                let taskbar = self.taskbar.borrow().clone();
                if let Some(t) = taskbar {
                    t.check();
                }
                if let Some(t) = self.tray() {
                    t.tray.forget_dead();
                }
                let tick = self.ticks.get().wrapping_add(1);
                self.ticks.set(tick);
                if tick.is_multiple_of(5) {
                    check("tick", self.update_bin(false));
                }
                let late = |at: &mut Instant| at.elapsed() > Duration::from_secs(8);
                let mut starting = self.starting.borrow_mut();
                let gone = starting.extract_if(|_, at| late(at)).count();
                drop(starting);
                if gone > 0 {
                    check("tick", self.draw_marks());
                }
                // some windows come and go without a word
                self.soon();
                self.apply_look();
                check("tick", self.check_full_screen());
                check("tick", self.update_language());
                check("tick", self.update_texts());
                self.tick_weather();
                self.start
                    .watch_clipboard(self.look().settings.search_clipboard);
                // right after sign-in Windows may give a wrong icon for a while (File Explorer as a plain window
                // picture), kept until a restart: the icons are read again once, a minute after the start (1.2.0)
                if tick == 60 {
                    check("tick", self.read_icons_again());
                }
                if tick >= GONE_FIRST && (tick - GONE_FIRST).is_multiple_of(GONE_EVERY) {
                    self.look_for_gone_pins();
                }
                // the settings read the slow facts of the PC in advance: their first opening is quick
                if tick == 20 {
                    self.settings_window.prepare();
                }
                // the calendar reads its notifications and appointments in advance: it opens with all of them
                if tick == 25 {
                    self.calendar.prepare(&self.look().settings);
                }
                // another HeMi app changed the shared language: the texts follow at once
                if let Some(l) = crate::language::poll()
                    && l != self.look().settings.language
                {
                    check("tick", self.change_settings(|s| s.language = l));
                }
                // Start drawn in advance once its list of apps is read: its first opening is quick
                if !self.start_warm.get() && tick >= 2 {
                    let settings = self.look().settings.clone();
                    self.start_warm
                        .set(self.start.warm(self.start_point(), &settings));
                }
                check("tick", self.watch_launcher());
                check("tick", self.watch_own_update());
                self.apply_toasts();
                // windows Windows moved only for the dock go back; no outline around the windows when it is off
                shell::window_places::apply(true, !self.look().settings.dock_outline);
                REMOVE_READ_MAIL.store(self.look().settings.remove_read_mail, Ordering::Relaxed);
                Ok(())
            }
            Event::Timer(CLOCK) => self.clock_tick(),
            Event::Scale => {
                let (_, scale) = monitor_work_area(self.monitor());
                let old = self.look();
                let (s, entries) = (old.settings.clone(), old.entries.clone());
                let new = Look::new(s, entries, scale, None);
                new.keep_marks(&old);
                *self.look.borrow_mut() = Rc::new(new);
                self.read_tray(scale);
                self.build()
            }
            Event::Theme => {
                self.apply_zones();
                self.build()
            }
            Event::Screens => {
                self.settle.set(0);
                self.window.timer(SETTLE, SETTLE_MS[0]);
                let taskbar = self.taskbar.borrow().clone();
                if let Some(t) = taskbar {
                    t.screens_changed();
                }
                self.bar.ask_again();
                self.build()
            }
            Event::Timer(SETTLE) => {
                self.window.stop_timer(SETTLE);
                self.bar.ask_again();
                let next = self.settle.get() + 1;
                self.settle.set(next);
                if let Some(ms) = SETTLE_MS.get(next) {
                    self.window.timer(SETTLE, *ms);
                }
                self.build()
            }
            Event::Explorer => {
                self.bar.forget();
                for d in self.seconds.borrow().iter() {
                    d.forget();
                }
                self.build()
            }
            // at once: Windows would remember the taskbar as hidden
            Event::EndSession => {
                let taskbar = self.taskbar.take();
                drop(taskbar);
                Ok(())
            }
            Event::Close => {
                quit();
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn window_item(e: &Entry, w: &TaskWindow) -> MenuItem {
    let title = if w.title.trim().is_empty() {
        &e.name
    } else {
        &w.title
    };
    let mut text: String = title.chars().take(47).collect();
    if text.len() < title.len() {
        text.push('…');
    }
    let glyph = if w.active { '\u{E73E}' } else { ' ' };
    let w = w.clone();
    MenuItem::new(glyph, text, move || w.activate())
}

/// The own accent colour of the settings (`AccentMode` 1, "#RRGGBB").
fn own_accent(s: &Settings) -> Option<u32> {
    let hex = s.accent_color.strip_prefix('#')?;
    (s.accent_mode == 1 && hex.len() == 6)
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

/// The keys of Windows taken over and the own shortcuts, as the settings say.
fn apply_keys(s: &Settings) {
    let (o, set) = (&keys::OPTIONS, std::sync::atomic::Ordering::Relaxed);
    let replace = s.replace_start_menu;
    o.start.store(replace && s.key_start, set);
    o.search.store(replace && s.key_search, set);
    o.power.store(replace && s.key_power_menu, set);
    o.control.store(s.key_control, set);
    o.apps.store(s.app_shortcuts, set);
    keys::set_shortcuts(&s.hotkeys);
}

/// What `--open` can open; a second start sends its number.
/// The room between the time and the date of a clock on one line.
const ONE_LINE_GAP: f32 = 8.0;

/// Do not disturb as the moon at the clock instead of among the status icons: while
/// the dock shows its clock, along the bottom or the top (at a side edge it stays among the icons).
pub fn moon_at_clock(s: &Settings) -> bool {
    s.show_clock && !crate::layout::vertical(s)
}

pub const OPEN: [&str; 5] = ["start", "search", "control", "calendar", "settings"];

/// The pages of the settings `--open settings:<page>` opens, asked for as `SETTINGS_PAGE` +
/// their place here.
pub const SETTINGS_PAGES: [&str; 11] = [
    "general", "windows", "search", "dock", "topbar", "start", "status", "quick", "clock", "keys",
    "about",
];
pub const SETTINGS_PAGE: usize = 300;

/// Requests of another start of the program, beside the parts of `OPEN`: a workspace to open, files to pin to Start.
pub const OPEN_WORKSPACE: usize = 100;
pub const PIN: usize = 101;
pub const WORKSPACE_REQUEST: &str = "workspace-request.txt";
pub const PIN_REQUEST: &str = "pin-requests.txt";

/// Hands a request over in a file of the folder of the settings (a pin is added as a line, a workspace replaces the
/// file).
pub fn request(file: &str, text: &str, add: bool) {
    let folder = config::data_folder();
    let _ = std::fs::create_dir_all(&folder);
    let path = folder.join(file);
    let text = if add {
        let before = std::fs::read_to_string(&path).unwrap_or_default();
        format!("{before}{text}\n")
    } else {
        text.to_string()
    };
    if let Err(e) = std::fs::write(path, text) {
        eprintln!("{file}: {e}");
    }
}

/// Takes a request handed over: its text, the file gone.
fn take_request(file: &str) -> Option<String> {
    let path = config::data_folder().join(file);
    let text = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(path);
    Some(text)
}

/// A step of the timer that failed goes into the log; the other steps go on (one failing step held the clock back
/// until the mouse came, the user 2026-12-14).
fn check(what: &str, done: Result<()>) {
    if let Err(e) = done {
        crate::diag::error(what, &e.to_string());
    }
}

impl Handler for Dock {
    fn event(&self, e: Event) {
        if let Err(err) = self.handle(e) {
            crate::diag::error("dock", &format!("{e:?}: {err}"));
        }
        // a pop-up opened or closed: the presses outside are watched while one is open
        self.watch_outside();
    }
}

/// The monitor chosen for the dock (`DockMonitor`).
fn dock_monitor(s: &Settings) -> Option<POINT> {
    ui::monitor_points()
        .get(s.dock_monitor.max(0) as usize)
        .copied()
}

/// The monitor chosen for the status icons and the clock when it is another one than that of the dock and is connected
/// (`StatusMonitor` 2 and more; not connected: they stay on the dock).
fn status_monitor(s: &Settings) -> Option<POINT> {
    let i = usize::try_from(s.status_monitor - 2).ok()?;
    let p = *ui::monitor_points().get(i)?;
    let dock = dock_monitor(s)?;
    (monitor_bounds(Some(p)).0 != monitor_bounds(Some(dock)).0).then_some(p)
}

/// The menu of the clock on the right button, as the clock of the taskbar of Windows has it.
/// The icon of a dock entry; without one of its own (an app Windows gives none for) the icon of the program it runs.
fn entry_icon(e: &Entry, px: u32) -> Option<ui::Pixels> {
    let what = || format!("the icon of {}", crate::diag::file_name(&e.icon));
    crate::diag::step(what, || entry_icon_read(e, px))
}

fn entry_icon_read(e: &Entry, px: u32) -> Option<ui::Pixels> {
    shell_icon(&e.icon, px).ok().or_else(|| {
        let program = e
            .program
            .as_deref()
            .filter(|p| !p.eq_ignore_ascii_case(&e.icon))?;
        shell_icon(program, px).ok()
    })
}

pub(crate) fn clock_menu() -> Vec<MenuItem> {
    let open = |what: &'static str| move || programs::open(what, "", false);
    vec![
        MenuItem::new(
            '\u{E787}',
            t("Date and time settings"),
            open("ms-settings:dateandtime"),
        ),
        MenuItem::new(
            '\u{EA8F}',
            t("Notifications"),
            open("ms-settings:notifications"),
        ),
    ]
}
