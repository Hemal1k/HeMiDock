//! The calendar under the clock: a strip with today (a click goes back to it, the arrow folds the calendar away) and an
//! own month of six weeks. The month and the year are clickable (months and years to pick), the arrows and the wheel move,
//! week numbers when chosen.

use config::Settings;
use logic::date::{DAY, Date, weekday};
use logic::ics;
use logic::text::t;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use system::notifications::{self, Note};
use ui::*;
use windows::Win32::Foundation::{POINT, RECT, SYSTEMTIME};
use windows::Win32::Globalization::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::core::{HSTRING, PCWSTR, Result};

mod grip;

/// Changes the settings of the dock (the size set with the mouse).
type SettingsChange = Box<dyn Fn(&dyn Fn(&mut Settings))>;

const PAD: f32 = 12.0;
/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 77;
/// The notifications dismissed have faded out: their parts go.
const LEAVE_TIMER: usize = 78;
/// How long the parts of the window move and the window changes its size (at the normal speed of the animations).
const MOVE_MS: f32 = 250.0;
/// How long the notifications scroll by a turn of the wheel.
const SCROLL_MS: f32 = 120.0;
/// The calendar opens once its notifications and appointments are read, at the latest after this (ms): it does not
/// grow twice while it comes in (the user, 2026-12-11, on the notebook with Outlook).
const OPEN_TIMER: usize = 79;
const OPEN_WAIT: u32 = 700;
/// Read before (only checked again): shown sooner.
const OPEN_WAIT_KNOWN: u32 = 250;
const STRIP: f32 = 36.0;
const NAV: f32 = 34.0;
const NAMES: f32 = 22.0;
const CELL: f32 = 40.0;
const BODY_PAD: f32 = 10.0;

const HEADER: Style = Style::new(Font::Semibold, 12.5, Align::Start);
const LABEL: Style = Style::new(Font::Semibold, 13.0, Align::Start);
const DAY_NAME: Style = Style::new(Font::Semibold, 12.0, Align::Middle);
const DAY_TEXT: Style = Style::new(Font::Text, 14.0, Align::Middle);
const TODAY: Style = Style::new(Font::Semibold, 14.0, Align::Middle);
const WEEK: Style = Style::new(Font::Text, 11.0, Align::Middle);
const PICK: Style = Style::new(Font::Text, 12.5, Align::Middle);
const PICK_NOW: Style = Style::new(Font::Semibold, 12.5, Align::Middle);
const NOTE_APP: Style = Style::new(Font::Text, 12.0, Align::Start);
const NOTE_TIME: Style = Style::new(Font::Text, 11.0, Align::End);
const NOTE_TITLE: Style = Style::new(Font::Semibold, 13.0, Align::Start);
const NOTE_TEXT: Style = Style::new(Font::Text, 12.0, Align::Start);
const EMPTY: Style = Style::new(Font::Text, 12.0, Align::Middle);
const CLEAR: Style = Style::new(Font::Text, 12.0, Align::Middle);

const EVENT: f32 = 40.0;
const EVENT_NOTE: f32 = 22.0;
const EVENTS_MOST: f32 = 180.0;
const EVENTS_HEAD: Style = Style::new(Font::Semibold, 12.0, Align::Start);
const EVENT_SUBJECT: Style = Style::new(Font::Text, 12.5, Align::Start);
const EVENT_SUB: Style = Style::new(Font::Text, 11.0, Align::Start);

/// Appointments of a page of 42 days (by its first day); None: they could not be read.
type Page = (i64, Option<Vec<ics::Event>>);
/// The internet calendar as read last, kept for 15 minutes.
type Read = Option<(String, std::time::Instant, ics::Calendar)>;

/// The appointment on that day; also one without length.
fn on_day(e: &ics::Event, day: i64) -> bool {
    let (from, to) = (day * DAY, (day + 1) * DAY);
    e.start < to && (e.end > from || e.end == e.start && e.start >= from)
}

/// "14:05" in the format of the user, from seconds on the clock of the user.
fn clock(at: i64) -> String {
    let d = Date::from_days(at.div_euclid(DAY));
    let second = at.rem_euclid(DAY);
    let st = SYSTEMTIME {
        wHour: (second / 3600) as u16,
        wMinute: (second / 60 % 60) as u16,
        ..system_time(d)
    };
    let mut b = [0u16; 64];
    // SAFETY: a local struct and a buffer with its length.
    let len = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(&st),
            PCWSTR::null(),
            Some(&mut b),
        )
    };
    String::from_utf16_lossy(&b[..(len - 1).max(0) as usize])
}

/// The appointments of 42 days from `page` from the internet calendar of the settings. An address without encryption
/// (http://) is not read: it often has a private key in it. webcal:// is the same calendar over https://.
fn read_events(source: &str, page: i64, cache: &Mutex<Read>) -> Option<Vec<ics::Event>> {
    let source = source.trim();
    let lower = source.to_lowercase();
    if lower.starts_with("http://") {
        return None;
    }
    let mut kept = cache.lock().unwrap_or_else(PoisonError::into_inner);
    let fresh = kept
        .as_ref()
        .is_some_and(|(s, at, _)| s == source && at.elapsed().as_secs() < 15 * 60);
    if !fresh {
        let text = if lower.starts_with("http") || lower.starts_with("webcal") {
            let address = match lower.strip_prefix("webcal") {
                Some(_) => format!("https{}", &source[6..]),
                None => source.to_string(),
            };
            system::web::get_text(&address).ok()?
        } else {
            std::fs::read_to_string(source).ok()?
        };
        *kept = Some((
            source.to_string(),
            std::time::Instant::now(),
            ics::Calendar::read(&text),
        ));
    }
    let (_, _, calendar) = kept.as_ref()?;
    Some(calendar.events(page * DAY, (page + 42) * DAY, system::web::utc_to_local))
}

/// A page read from Outlook: its first day, the hidden calendars, when, the appointments.
type OutlookPage = (i64, String, std::time::Instant, Vec<ics::Event>);

/// An appointment of Outlook by its subject and start: its id, store and calendar.
type OutlookKey = (String, i64, String, String, usize);

/// The appointments of Outlook by their subject and start: their id and store, to open them.
static OUTLOOK_IDS: Mutex<Vec<OutlookKey>> = Mutex::new(vec![]);

/// The colour of a calendar of Outlook: the first one in the accent colour, the others each their own.
fn calendar_color(e: &ics::Event, accent: Color) -> Color {
    const COLORS: [u32; 6] = [0x3FB950, 0xD29922, 0xE5534B, 0xAF7BFF, 0x36D1C4, 0xFF7AB6];
    let calendar = {
        let ids = OUTLOOK_IDS.lock().unwrap_or_else(PoisonError::into_inner);
        ids.iter()
            .find(|k| k.0 == e.summary && k.1 == e.start)
            .map_or(0, |k| k.4)
    };
    if calendar == 0 {
        return accent;
    }
    let c = COLORS[(calendar - 1) % COLORS.len()];
    Color(0xFF00_0000 | c)
}

/// The id and store of an appointment of Outlook shown now.
fn outlook_id(e: &ics::Event) -> Option<(String, String)> {
    let ids = OUTLOOK_IDS.lock().unwrap_or_else(PoisonError::into_inner);
    ids.iter()
        .find(|k| k.0 == e.summary && k.1 == e.start)
        .map(|k| (k.2.clone(), k.3.clone()))
}

/// The pages read from Outlook in the last 5 minutes (by their first day and the hidden calendars).
static OUTLOOK_PAGES: Mutex<Vec<OutlookPage>> = Mutex::new(vec![]);

/// The appointments of 42 days from `page` from the classic Outlook (the running one, or one started in the
/// background), kept for 5 minutes so paging back and forth does not ask again; None when Outlook does not answer.
fn outlook_events(page: i64, hidden: &str) -> Option<Vec<ics::Event>> {
    let fresh = |p: &OutlookPage| p.0 == page && p.1 == hidden && p.2.elapsed().as_secs() < 5 * 60;
    if let Some(kept) = OUTLOOK_PAGES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|p| fresh(p))
    {
        return Some(kept.3.clone());
    }
    let names = hidden
        .split('|')
        .filter(|n| !n.is_empty())
        .map(String::from)
        .collect();
    let found = system::outlook::appointments(
        page * DAY,
        (page + 42) * DAY,
        names,
        system::web::local_to_utc,
    )
    .ok()?;
    {
        let mut ids = OUTLOOK_IDS.lock().unwrap_or_else(PoisonError::into_inner);
        if ids.len() > 2000 {
            ids.clear();
        }
        for a in &found {
            if !ids.iter().any(|k| k.0 == a.subject && k.1 == a.start) {
                let key = (
                    a.subject.clone(),
                    a.start,
                    a.id.clone(),
                    a.store.clone(),
                    a.calendar,
                );
                ids.push(key);
            }
        }
    }
    let events: Vec<ics::Event> = found
        .into_iter()
        .map(|a| ics::Event {
            summary: a.subject,
            location: a.location,
            start: a.start,
            end: a.end,
            all_day: a.all_day,
        })
        .collect();
    let mut kept = OUTLOOK_PAGES.lock().unwrap_or_else(PoisonError::into_inner);
    kept.retain(|p| p.2.elapsed().as_secs() < 5 * 60 && !(p.0 == page && p.1 == hidden));
    kept.push((
        page,
        hidden.to_string(),
        std::time::Instant::now(),
        events.clone(),
    ));
    Some(events)
}

/// The head of the notifications, the place of "No new notifications", the most the list takes.
const NOTES_HEAD: f32 = 32.0;
const NOTES_EMPTY: f32 = 65.0;
/// "No new notifications" in a height set with the mouse: one line.
const NOTES_EMPTY_LEAST: f32 = 24.0;
/// The list of the notifications takes what the screen has left, between these (the user, 2026-12-11: more of them
/// at once).
const NOTES_MOST: f32 = 520.0;
const NOTES_LEAST: f32 = 200.0;
/// The list takes at most this part of the height of the screen, the rest scrolls (the user, 2026-12-16: the panel
/// not needlessly high with many notifications, whatever the resolution and the scale).
const NOTES_SCREEN_PART: f32 = 0.25;
/// The scroll bar and the fade at the edge where more notifications are.
const SCROLL_BAR: f32 = 3.0;
/// The top of the next notification seen at the bottom of a full list.
const PEEK: f32 = 30.0;
const NOTE_GAP: f32 = 6.0;
/// The most the text under the title of a notification takes (about three lines; the rest ends with "…").
const NOTE_TEXT_MOST: f32 = 52.0;

/// The text under the title: its lines, each wrapped.
fn note_text(n: &Note) -> String {
    n.text.join("\n")
}

/// The height of a notification whose text is `width` wide.
fn note_height(gfx: &ui::Gfx, width: f32, n: &Note) -> f32 {
    let text = if n.text.is_empty() {
        0.0
    } else {
        2.0 + gfx
            .wrapped_height(&note_text(n), NOTE_TEXT, width)
            .min(NOTE_TEXT_MOST)
    };
    6.0 + 24.0 + 2.0 + 18.0 + text + 8.0
}

/// Notifications dismissed here, kept in the settings folder: Windows does not always let an app without a package
/// remove them, so these are not shown again and "Clear all" really clears.
fn read_dismissed(file: &PathBuf) -> HashSet<u32> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default()
}

/// The newest 500 are kept (the ids grow); none: no file.
fn write_dismissed(file: &Option<PathBuf>, ids: &HashSet<u32>) {
    let Some(file) = file else { return };
    if ids.is_empty() {
        let _ = std::fs::remove_file(file);
        return;
    }
    let mut all: Vec<u32> = ids.iter().copied().collect();
    all.sort_unstable();
    let kept = &all[all.len().saturating_sub(500)..];
    if let Ok(text) = serde_json::to_string(kept) {
        let _ = std::fs::write(file, text);
    }
}

/// What came from the thread that asks Windows: None = not allowed.
/// The notifications read (none: not allowed) and the icons of their apps, read on the same thread (by `icon_keys`).
type Loaded = Arc<Mutex<Option<(Option<Vec<Note>>, Vec<(String, Option<Pixels>)>)>>>;

/// The ways to the icon of the app of a notification, the first that has one wins: by its id, the logo Windows gives, the
/// program of a balloon of the notification area (else this app), a shortcut with its name.
fn icon_keys(note: &Note) -> Vec<String> {
    let mut keys = vec![];
    if !note.aumid.is_empty() {
        keys.push(format!("shell:AppsFolder\\{}", note.aumid));
    }
    if !note.logo.is_empty() {
        keys.push(format!("logo:{}:{}", note.app, note.aumid));
    }
    if note.aumid == shell::notify::APP_ID {
        let own = shell::notify::source(&note.title).or_else(|| {
            std::env::current_exe()
                .ok()
                .map(|e| e.to_string_lossy().into_owned())
        });
        keys.extend(own);
        return keys;
    }
    if !note.key.is_empty() {
        keys.push(note.key.clone());
    }
    keys
}

/// The icon behind one of `icon_keys` (on any thread).
fn icon_of(key: &str, note: &Note, px: u32) -> Option<Pixels> {
    if key.starts_with("logo:") {
        Pixels::decode(&note.logo)
            .ok()
            .map(|p| p.trimmed().scaled(px))
    } else {
        shell_icon(key, px).ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Pick {
    #[default]
    Days,
    Months,
    Years,
}

/// What the calendar shows; days are numbers of days since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub today: i64,
    /// The first day of the month shown.
    pub month: Date,
    pub selected: Option<i64>,
    /// The first day shown after the wheel moved the days by weeks.
    pub top: Option<i64>,
    pub pick: Pick,
    /// 0 = Monday.
    pub first_day: i64,
}

impl View {
    pub fn new(today: i64, first_day: i64) -> View {
        let d = Date::from_days(today);
        View {
            today,
            month: Date::new(d.year, d.month, 1),
            selected: None,
            top: None,
            pick: Pick::Days,
            first_day,
        }
    }

    /// The first of the 42 days: moved by the wheel, else the week of the first of the month.
    pub fn first_shown(&self) -> i64 {
        self.top.unwrap_or_else(|| {
            let first = self.month.days();
            first - (weekday(first) - self.first_day).rem_euclid(7)
        })
    }

    /// The arrows and the wheel outside the days: a month, a year (months shown) or twelve years (years shown).
    pub fn shift(&mut self, step: i64) {
        let m = self.month;
        self.month = match self.pick {
            Pick::Months => Date::new(m.year + step, m.month, 1),
            Pick::Years => Date::new(m.year + 12 * step, m.month, 1),
            Pick::Days => {
                self.top = None;
                Date::month_start(m.year, m.month + step)
            }
        };
    }

    /// The wheel over the days: by a week; the month that fills most of the view is the one named.
    pub fn roll(&mut self, step: i64) {
        if self.pick != Pick::Days {
            return self.shift(step);
        }
        let top = self.first_shown() + 7 * step;
        self.top = Some(top);
        let middle = Date::from_days(top + 17);
        self.month = Date::new(middle.year, middle.month, 1);
    }

    pub fn select(&mut self, day: i64) {
        self.selected = Some(day);
        let d = Date::from_days(day);
        // a day of another month: that month, unless the wheel has moved the days (they stay where they are)
        if self.top.is_none() && d.month != self.month.month {
            self.month = Date::new(d.year, d.month, 1);
        }
    }

    pub fn back_to_today(&mut self) {
        *self = View::new(self.today, self.first_day);
    }

    /// The first of the twelve years shown: always the same for a year.
    pub fn years_from(&self) -> i64 {
        self.month.year - self.month.year.rem_euclid(12)
    }
}

/// The week of the year by ISO 8601: the week of its Thursday.
pub fn iso_week(day: i64) -> i64 {
    let thursday = day - weekday(day) + 3;
    let year = Date::from_days(thursday).year;
    (thursday - Date::new(year, 1, 1).days()) / 7 + 1
}

fn system_time(d: Date) -> SYSTEMTIME {
    SYSTEMTIME {
        wYear: d.year as u16,
        wMonth: d.month as u16,
        wDay: d.day as u16,
        wDayOfWeek: ((weekday(d.days()) + 1) % 7) as u16,
        ..Default::default()
    }
}

/// A date in a format of Windows ("dddd", "MMMM") in the language of the user.
fn format(d: Date, format: &str) -> String {
    let format = HSTRING::from(format);
    let mut b = [0u16; 128];
    let st = system_time(d);
    // SAFETY: the format lives through the call, the buffer passes its length.
    let len = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(&st),
            PCWSTR(format.as_ptr()),
            Some(&mut b),
            PCWSTR::null(),
        )
    };
    String::from_utf16_lossy(&b[..(len - 1).max(0) as usize])
}

fn locale(what: u32) -> String {
    let mut b = [0u16; 128];
    // SAFETY: the buffer passes its length.
    let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), what, Some(&mut b)) };
    String::from_utf16_lossy(&b[..(len - 1).max(0) as usize])
}

/// 0 = Monday: from the settings or the region of Windows.
pub fn first_day(s: &Settings) -> i64 {
    match s.calendar_first_day {
        1 => 0,
        2 => 6,
        _ => locale(LOCALE_IFIRSTDAYOFWEEK).parse().unwrap_or(0),
    }
}

/// "sobota 5. prosince" (the day first) or "Saturday, December 5".
fn today_text(today: i64) -> String {
    let d = Date::from_days(today);
    let month_day = format(d, &locale(LOCALE_SMONTHDAY));
    let separator = if month_day.starts_with(|c: char| c.is_ascii_digit()) {
        " "
    } else {
        ", "
    };
    format!("{}{separator}{month_day}", format(d, "dddd"))
}

/// "po", "út" … from Monday.
fn day_names() -> Vec<String> {
    (0..7).map(|i| locale(LOCALE_SABBREVDAYNAME1 + i)).collect()
}

fn today() -> i64 {
    let now = crate::clock::now();
    Date::new(now.wYear.into(), now.wMonth.into(), now.wDay.into()).days()
}

/// SubtleFillColorSecondary: the week of the chosen day.
fn band(c: &Palette) -> Color {
    if c.light {
        Color(0x0900_0000)
    } else {
        Color(0x0FFF_FFFF)
    }
}

fn card_fill(c: &Palette) -> Color {
    if c.light {
        Color(0xB3FF_FFFF)
    } else {
        Color(0x0DFF_FFFF)
    }
}

fn card_stroke(c: &Palette) -> Color {
    if c.light {
        Color(0x0F00_0000)
    } else {
        Color(0x1900_0000)
    }
}

fn on_accent(c: &Palette) -> Color {
    if c.light {
        Color(0xFFFF_FFFF)
    } else {
        Color(0xFF00_0000)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    ClearAll,
    Quiet,
    Dismiss(u32),
    /// The rest of a notification: opens its app, as a click on a notification of Windows.
    Open(u32),
    Today,
    Fold,
    Month,
    Year,
    Previous,
    Next,
    Day(i64),
    Pick(i64),
    /// An appointment of Outlook under the days: opened in Outlook.
    Event(usize),
}

/// The card of the notifications above the calendar.
struct Notes {
    card: Rect,
    clear: Option<Rect>,
    quiet: Rect,
    /// Where the notifications are, the whole of them scrolls in it.
    list: Rect,
    total: f32,
}

struct Frame {
    notes: Notes,
    width: f32,
    height: f32,
    card: Rect,
    today: Rect,
    fold: Rect,
    /// Without the calendar when folded.
    body: Option<Body>,
}

struct Body {
    month: Rect,
    year: Option<Rect>,
    previous: Rect,
    next: Rect,
    names: Rect,
    grid: Rect,
    weeks: bool,
    /// The appointments of the chosen day, when the calendar has a source.
    events: Option<Rect>,
}

/// What the calendar shows, for its frame.
struct Shape {
    folded: bool,
    weeks: bool,
    /// The widths of the month and the year.
    labels: (f32, f32),
    pick: Pick,
    /// The height of the appointments, when shown.
    events: Option<f32>,
    /// The least height of the card.
    keep: f32,
}

fn frame(notes: Notes, width: f32, shape: Shape) -> Frame {
    let Shape {
        folded,
        weeks,
        labels,
        pick,
        events,
        keep,
    } = shape;
    let top = notes.card.y + notes.card.h + 10.0;
    let card = Rect::new(PAD, top, width - 2.0 * PAD, 0.0);
    let today = Rect::new(card.x + 12.0, card.y + 3.0, card.w - 60.0, STRIP - 6.0);
    let fold = Rect::new(
        card.x + card.w - 6.0 - 30.0,
        card.y + 4.0,
        30.0,
        STRIP - 8.0,
    );
    let mut height = STRIP;
    let body = (!folded).then(|| {
        let inner = Rect::new(
            card.x + BODY_PAD,
            card.y + STRIP + 1.0 + 8.0,
            card.w - 2.0 * BODY_PAD,
            0.0,
        );
        let nav = Rect::new(inner.x + 4.0, inner.y, inner.w - 4.0, NAV);
        let month = Rect::new(nav.x - 5.0, nav.y + 4.0, labels.0 + 10.0, NAV - 8.0);
        let year = (pick == Pick::Days)
            .then(|| Rect::new(month.x + month.w, month.y, labels.1 + 10.0, month.h));
        let next = Rect::new(nav.x + nav.w - 30.0, nav.y + 3.0, 30.0, NAV - 6.0);
        let previous = Rect::new(next.x - 30.0, next.y, 30.0, next.h);
        let names = Rect::new(inner.x, nav.y + NAV + 4.0, inner.w, NAMES);
        let grid = Rect::new(inner.x, names.y + NAMES + 2.0, inner.w, 6.0 * CELL);
        let events =
            events.map(|h| Rect::new(inner.x + 4.0, grid.y + grid.h + 8.0, inner.w - 4.0, h));
        let bottom = events.map_or(grid.y + grid.h, |e| e.y + e.h);
        height = (bottom + 8.0 - card.y).max(keep);
        Body {
            month,
            year,
            previous,
            next,
            names,
            grid,
            weeks,
            events,
        }
    });
    let card = Rect::new(card.x, card.y, card.w, height);
    Frame {
        notes,
        width,
        height: card.y + card.h + PAD,
        card,
        today,
        fold,
        body,
    }
}

impl Body {
    fn columns(&self) -> f32 {
        if self.weeks { 8.0 } else { 7.0 }
    }

    fn cell(&self, row: usize, col: usize) -> Rect {
        let w = self.grid.w / self.columns();
        let shift = if self.weeks { 1.0 } else { 0.0 };
        Rect::new(
            self.grid.x + (col as f32 + shift) * w,
            self.grid.y + row as f32 * CELL,
            w,
            CELL,
        )
    }

    /// The months or the years: 4 in a row, 3 rows over the place of the days.
    fn pick_cell(&self, i: usize) -> Rect {
        let top = self.names.y;
        let h = (self.grid.y + self.grid.h - top) / 3.0;
        let w = self.grid.w / 4.0;
        Rect::new(
            self.grid.x + (i % 4) as f32 * w,
            top + (i / 4) as f32 * h,
            w,
            h,
        )
        .inset(3.0)
    }
}

/// The parts of the window, each a visual the compositor moves and sizes on its own: the card of the notifications, its
/// head, the list with a part for each notification, and the card of the calendar. They change with the panel of the
/// window, in the same frames and with the same curve (`Window::use_panel`).
struct Parts {
    /// Made for this width and scale.
    width: f32,
    scale: f32,
    card: Plate,
    head: Layer,
    list: Group,
    empty: Layer,
    bar: Layer,
    calendar: Layer,
    grip: Layer,
    notes: HashMap<u32, NotePart>,
    /// Notifications dismissed, fading out.
    leaving: Vec<Layer>,
}

/// A notification in the list: its layer, its size and its place in the list (points).
struct NotePart {
    layer: Layer,
    w: f32,
    h: f32,
    y: f32,
}

pub struct Calendar {
    me: RefCell<Weak<Calendar>>,
    window: Rc<Window>,
    /// The side of its point it opens to (the side of the dock).
    side: std::cell::Cell<ui::anchor::Side>,
    settings: RefCell<Settings>,
    view: Cell<View>,
    folded: Cell<bool>,
    /// The parts of the window, each moved by the compositor (`Parts`).
    parts: RefCell<Option<Parts>>,
    /// Where the window is (a column of the work area as wide as the panel with its shadow).
    room: Cell<RECT>,
    /// The notifications drawn with a highlight last time: drawn again when it goes.
    drawn_hot: RefCell<HashSet<u32>>,
    at: Cell<POINT>,
    hot: Cell<Option<Spot>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<Spot>,
    /// "Open in Outlook" over an event of Outlook.
    tip: Rc<ui::Tooltip>,
    names: RefCell<Vec<String>>,
    notes: RefCell<Vec<Note>>,
    /// Windows allows reading them.
    allowed: Cell<bool>,
    loaded: Loaded,
    dismissed: RefCell<HashSet<u32>>,
    dismissed_file: Option<PathBuf>,
    /// The card of the notifications keeps its height while open: the calendar does not jump when one goes.
    keep: Cell<f32>,
    scroll: Cell<f32>,
    mouse: Cell<(f32, f32)>,
    icons: RefCell<HashMap<String, Option<Rc<Pixels>>>>,
    events: RefCell<Option<Page>>,
    events_came: Arc<Mutex<Option<Page>>>,
    loading: Cell<Option<i64>>,
    /// The calendar opened again: the events are read again (those read before stay shown until then).
    reload: Cell<bool>,
    read: Arc<Mutex<Read>>,
    /// The calendar keeps its height while open: it does not jump while the days are gone through (the user's note).
    keep_card: Cell<f32>,
    /// Edit mode: the grip held.
    sizing: Cell<Option<grip::Sizing>>,
    on_change: RefCell<Option<SettingsChange>>,
    /// The height of the window as placed.
    placed: Cell<f32>,
    /// Being opened the first time: waits for the notifications (`notes_known`) and the appointments (`loading`).
    opening: Cell<bool>,
    /// The notifications are being read on a thread; read again once that ends (Windows changed them meanwhile).
    notes_loading: Cell<bool>,
    notes_again: Cell<bool>,
    /// The notifications were read once: later the dock keeps them up to date (`notes_listed`), the window opens at once.
    notes_known: Cell<bool>,
    /// The ids and times of the notifications as the dock saw them last.
    notes_listed: RefCell<Vec<(u32, i64)>>,
    /// Apps by their names for notifications without a logo (a shortcut of Start): the list of apps is read once.
    app_keys: Arc<Mutex<HashMap<String, String>>>,
}

impl Calendar {
    /// The side of its point it opens to: away from the dock.
    pub fn set_side(&self, side: ui::anchor::Side) {
        self.side.set(side);
    }

    /// `folder` holds `dismissed-notifications.json`; it is written only into `save` (the test copy).
    pub fn new(
        ui: &Rc<Ui>,
        folder: &std::path::Path,
        save: Option<&std::path::Path>,
    ) -> Result<Rc<Calendar>> {
        const FILE: &str = "dismissed-notifications.json";
        let dismissed = read_dismissed(&folder.join(FILE));
        let dismissed_file = save.map(|s| s.join(FILE));
        let calendar = Rc::new(Calendar {
            me: RefCell::default(),
            window: Window::new(ui, "Calendar", WindowKind::Popup)?,
            side: Default::default(),
            settings: RefCell::default(),
            view: Cell::new(View::new(today(), 0)),
            folded: Cell::default(),
            parts: RefCell::default(),
            room: Cell::default(),
            drawn_hot: RefCell::default(),
            at: Cell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            tip: ui::Tooltip::new(ui)?,
            names: RefCell::default(),
            notes: RefCell::default(),
            allowed: Cell::default(),
            loaded: Arc::default(),
            dismissed: RefCell::new(dismissed),
            dismissed_file,
            keep: Cell::default(),
            scroll: Cell::default(),
            mouse: Cell::default(),
            icons: RefCell::default(),
            events: RefCell::default(),
            events_came: Arc::default(),
            loading: Cell::default(),
            reload: Cell::default(),
            read: Arc::default(),
            keep_card: Cell::default(),
            sizing: Cell::default(),
            on_change: RefCell::default(),
            placed: Cell::default(),
            opening: Cell::default(),
            notes_loading: Cell::default(),
            notes_again: Cell::default(),
            notes_known: Cell::default(),
            notes_listed: RefCell::default(),
            app_keys: Arc::default(),
        });
        *calendar.me.borrow_mut() = Rc::downgrade(&calendar);
        let weak: Weak<Calendar> = Rc::downgrade(&calendar);
        calendar.window.set_handler(weak);
        calendar.window.use_panel()?;
        Ok(calendar)
    }

    /// Above the point of the screen (pixels), at today.
    pub fn toggle(&self, at: POINT, settings: &Settings) -> Result<()> {
        if self.window.visible() || self.opening.replace(false) {
            self.window.stop_timer(OPEN_TIMER);
            self.window.hide();
            return Ok(());
        }
        *self.settings.borrow_mut() = settings.clone();
        *self.names.borrow_mut() = day_names();
        self.view.set(View::new(today(), first_day(settings)));
        self.at.set(at);
        self.hot.set(None);
        self.fade.set_speed(self.window.ui().speed());
        self.fade.reset(None);
        self.keep.set(0.0);
        self.scroll.set(0.0);
        self.keep_card.set(0.0);
        // appointments may have changed meanwhile: read again, but the ones read before are shown until then – the
        // window grew while it came in when they arrived (the user, 2026-12-10: it does not come in smoothly)
        self.reload.set(true);
        let known = self.events_known();
        // the dock keeps the notifications up to date (`notes_listed`): read here only the first time
        if !self.notes_known.get() {
            self.load_notes();
        }
        self.load_events();
        // shown at once with what is known (the appointments read again come in smoothly); only the first time it
        // waits a moment for them: not first small and then growing twice
        self.opening.set(true);
        if self.all_read() {
            return self.open_now();
        }
        self.window
            .timer(OPEN_TIMER, if known { OPEN_WAIT_KNOWN } else { OPEN_WAIT });
        Ok(())
    }

    /// Read in advance (a while after the start of the dock): the first opening has it all at once.
    pub fn prepare(&self, settings: &Settings) {
        if self.window.visible() || self.opening.get() {
            return;
        }
        *self.settings.borrow_mut() = settings.clone();
        self.view.set(View::new(today(), first_day(settings)));
        self.load_notes();
        self.load_events();
    }

    /// The appointments of the page of today were read already.
    fn events_known(&self) -> bool {
        let page = self.view.get().first_shown();
        !self.events_on()
            || self
                .events
                .borrow()
                .as_ref()
                .is_some_and(|(p, _)| *p == page)
    }

    fn all_read(&self) -> bool {
        self.notes_known.get() && (self.loading.get().is_none() || self.events.borrow().is_some())
    }

    /// The notifications of Windows as the dock sees them (every second): when they changed, they are read again on a
    /// thread, so the window has them when it opens. Only once read by the window itself: reading them first asks
    /// Windows for the access.
    pub fn notes_listed(&self, list: &[(u32, i64)]) {
        if !self.notes_known.get() || *self.notes_listed.borrow() == list {
            return;
        }
        *self.notes_listed.borrow_mut() = list.to_vec();
        self.load_notes();
    }

    fn open_now(&self) -> Result<()> {
        self.window.stop_timer(OPEN_TIMER);
        if !self.opening.replace(false) {
            return Ok(());
        }
        self.place()?;
        let ui = self.window.ui();
        let from = self.side.get().come_from(24.0 * self.window.scale());
        // the whole window with its glass, frame and shadow, as the flyouts of Windows 11
        self.window
            .show_coming((from.X, from.Y), 220.0 * ui.speed(), false);
        self.window.activate();
        Ok(())
    }

    /// Dismissed here: not counted at the clock either.
    pub fn is_dismissed(&self, id: u32) -> bool {
        self.dismissed.borrow().contains(&id)
    }

    pub fn set_on_change(&self, change: impl Fn(&dyn Fn(&mut Settings)) + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(change));
    }

    /// Closed from outside: a press on the dock (the dock never takes the keyboard, so the window does not lose it).
    pub fn close_now(&self) {
        if self.window.visible() {
            self.tip.hide();
            self.window.hide();
        }
    }

    pub fn shown(&self) -> bool {
        self.window.visible()
    }

    /// The tip of an event of Outlook, above the mouse.
    fn tip_for(&self, spot: Option<Spot>) {
        let outlook = match spot {
            Some(Spot::Event(n)) => self
                .day_events()
                .ok()
                .and_then(|l| l.get(n).cloned())
                .as_ref()
                .and_then(outlook_id)
                .is_some(),
            _ => false,
        };
        if !outlook {
            self.tip.hide();
            return;
        }
        let mut at = POINT::default();
        // SAFETY: a plain call into a local.
        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) }.is_ok() {
            at.y -= 12;
            self.tip.show(t("Open in Outlook"), at);
        }
    }

    /// Asks Windows on a thread of its own; the window learns it by its waker.
    fn load_notes(&self) {
        if self.notes_loading.replace(true) {
            self.notes_again.set(true);
            return;
        }
        let (into, waker) = (self.loaded.clone(), self.window.waker());
        let px = (22.0 * self.window.scale()).round() as u32;
        let known: HashSet<String> = self.icons.borrow().keys().cloned().collect();
        let keys = self.app_keys.clone();
        std::thread::spawn(move || {
            let mut notes = notifications::load();
            // without an icon by its id or a logo: a shortcut with the name of the app; the list of apps is read only
            // for a name not met before
            if let Some(notes) = &mut notes {
                let mut keys = keys.lock().unwrap_or_else(PoisonError::into_inner);
                let new = |n: &Note| n.logo.is_empty() && !n.app.is_empty();
                if notes
                    .iter()
                    .any(|n| new(n) && !keys.contains_key(&n.app.to_lowercase()))
                {
                    let (apps, _) = shell::catalog::load();
                    for n in notes.iter().filter(|n| new(n)) {
                        let found = apps.iter().find(|a| a.name.eq_ignore_ascii_case(&n.app));
                        let key = found.map(|a| a.key.clone()).unwrap_or_default();
                        keys.insert(n.app.to_lowercase(), key);
                    }
                }
                for n in notes.iter_mut().filter(|n| n.logo.is_empty()) {
                    if let Some(key) = keys.get(&n.app.to_lowercase()) {
                        n.key = key.clone();
                    }
                }
            }
            // the icons here too, not while the window comes in (the user, 2026-12-10: it did not come in smoothly with
            // notifications)
            let mut icons: Vec<(String, Option<Pixels>)> = vec![];
            {
                use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
                // SAFETY: COM for this thread.
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            }
            for note in notes.iter().flatten() {
                for key in icon_keys(note) {
                    let had = known.contains(&key) || icons.iter().any(|(k, _)| *k == key);
                    if had {
                        break;
                    }
                    let icon = icon_of(&key, note, px);
                    let found = icon.is_some();
                    icons.push((key, icon));
                    if found {
                        break;
                    }
                }
            }
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some((notes, icons));
            waker.wake();
        });
    }

    /// The notifications came: without the ones dismissed here; ids that Windows no longer has are forgotten.
    fn events_on(&self) -> bool {
        let s = self.settings.borrow();
        (s.calendar_source == 2 && !s.calendar_ics.trim().is_empty())
            || (s.calendar_source == 1 && system::outlook::available())
    }

    /// The appointments of the page shown, on a thread of its own, when not there yet.
    fn load_events(&self) {
        let page = self.view.get().first_shown();
        let loaded = self.events.borrow().as_ref().map(|(p, _)| *p);
        let again = self.reload.replace(false);
        if !self.events_on() || (loaded == Some(page) && !again) || self.loading.get() == Some(page)
        {
            return;
        }
        self.loading.set(Some(page));
        let (source, outlook) = {
            let s = self.settings.borrow();
            let hidden = (s.calendar_source == 1).then(|| s.outlook_calendars_hidden.clone());
            (s.calendar_ics.clone(), hidden)
        };
        let (into, read, waker) = (
            self.events_came.clone(),
            self.read.clone(),
            self.window.waker(),
        );
        std::thread::spawn(move || {
            let events = match outlook {
                Some(hidden) => outlook_events(page, &hidden),
                None => read_events(&source, page, &read),
            };
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some((page, events));
            waker.wake();
        });
    }

    fn take_events(&self) -> bool {
        let came = self
            .events_came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(page) = came else { return false };
        if self.loading.get() == Some(page.0) {
            self.loading.set(None);
        }
        *self.events.borrow_mut() = Some(page);
        true
    }

    /// What is under the days for the chosen day: a note or the appointments.
    fn day_events(&self) -> std::result::Result<Vec<ics::Event>, &'static str> {
        let v = self.view.get();
        let day = v.selected.unwrap_or(v.today);
        let events = self.events.borrow();
        match events.as_ref() {
            Some((page, Some(all))) if *page == v.first_shown() => {
                let mut list: Vec<ics::Event> =
                    all.iter().filter(|e| on_day(e, day)).cloned().collect();
                list.sort_by_key(|e| (!e.all_day, e.start));
                if list.is_empty() {
                    Err("No appointments")
                } else {
                    Ok(list)
                }
            }
            Some((page, None)) if *page == v.first_shown() => Err("Outlook did not answer."),
            _ => Err("Loading…"),
        }
    }

    /// The height of the appointments under the days.
    fn events_height(&self) -> Option<f32> {
        if !self.events_on() {
            return None;
        }
        let list = match self.day_events() {
            Ok(list) => (list.len() as f32 * (EVENT + 2.0)).min(EVENTS_MOST),
            Err(_) => EVENT_NOTE,
        };
        Some(1.0 + 8.0 + 18.0 + 4.0 + list + 2.0)
    }

    fn paint_events(&self, p: &Painter, r: Rect, c: &Palette) {
        let v = self.view.get();
        let day = v.selected.unwrap_or(v.today);
        p.fill(Rect::new(r.x - 4.0, r.y, r.w + 10.0, 1.0), 0.0, c.divider);
        let head = if day == v.today {
            t("Today").to_string()
        } else {
            let d = Date::from_days(day);
            format(d, &locale(LOCALE_SMONTHDAY))
        };
        p.text(
            &head,
            Rect::new(r.x, r.y + 9.0, r.w, 18.0),
            EVENTS_HEAD,
            c.text,
        );
        let list = Rect::new(r.x, r.y + 9.0 + 22.0, r.w, r.h - 9.0 - 22.0);
        match self.day_events() {
            Err(note) => p.text(
                t(note),
                Rect::new(list.x, list.y, list.w, EVENT_NOTE),
                NOTE_APP,
                c.text2,
            ),
            Ok(events) => p.clip(list, |p| {
                let mut y = list.y;
                for (n, e) in events.into_iter().enumerate() {
                    let row = Rect::new(list.x, y, list.w, EVENT);
                    y += EVENT + 2.0;
                    self.fade.hover().fill(
                        p,
                        Spot::Event(n),
                        Rect::new(row.x - 6.0, row.y, row.w + 6.0, row.h),
                        4.0,
                        c.hover,
                    );
                    p.fill(
                        Rect::new(row.x, row.y + 4.0, 3.0, row.h - 8.0),
                        1.5,
                        calendar_color(&e, c.accent),
                    );
                    let time = if e.all_day {
                        t("All day").to_string()
                    } else {
                        let from = if e.start < day * DAY {
                            "…".into()
                        } else {
                            clock(e.start)
                        };
                        let to = if e.end >= (day + 1) * DAY {
                            "…".into()
                        } else {
                            clock(e.end)
                        };
                        format!("{from} – {to}")
                    };
                    let sub = if e.location.trim().is_empty() {
                        time
                    } else {
                        format!("{time} · {}", e.location)
                    };
                    let x = row.x + 11.0;
                    p.text(
                        &e.summary,
                        Rect::new(x, row.y + 4.0, row.w - 14.0, 17.0),
                        EVENT_SUBJECT,
                        c.text,
                    );
                    p.text(
                        &sub,
                        Rect::new(x, row.y + 21.0, row.w - 14.0, 15.0),
                        EVENT_SUB,
                        c.text2,
                    );
                }
            }),
        }
    }

    /// After a change of the view: the window grows or shrinks when its content does, the appointments come.
    fn refresh(&self) -> Result<()> {
        self.load_events();
        if self.frame().height == self.placed.get() {
            self.redraw()
        } else {
            self.place()
        }
    }

    fn take_notes(&self) -> bool {
        let came = self
            .loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some((notes, icons)) = came else {
            return false;
        };
        self.notes_loading.set(false);
        self.notes_known.set(true);
        if self.notes_again.replace(false) {
            self.load_notes();
        }
        {
            let mut known = self.icons.borrow_mut();
            for (key, icon) in icons {
                known.entry(key).or_insert_with(|| icon.map(Rc::new));
            }
        }
        self.allowed.set(notes.is_some());
        let mut notes = notes.unwrap_or_default();
        let mut dismissed = self.dismissed.borrow_mut();
        let before = dismissed.len();
        dismissed.retain(|id| notes.iter().any(|n| n.id == *id));
        if dismissed.len() != before {
            write_dismissed(&self.dismissed_file, &dismissed);
        }
        notes.retain(|n| !dismissed.contains(&n.id));
        notes.truncate(30);
        *self.notes.borrow_mut() = notes;
        true
    }

    fn dismiss(&self, ids: &[u32]) -> Result<()> {
        self.keep.set(self.frame().notes.card.h);
        let mut dismissed = self.dismissed.borrow_mut();
        for &id in ids {
            dismissed.insert(id);
            notifications::remove(id);
        }
        write_dismissed(&self.dismissed_file, &dismissed);
        drop(dismissed);
        self.notes.borrow_mut().retain(|n| !ids.contains(&n.id));
        self.scroll.set(0.0);
        self.place()
    }

    /// What the list of the notifications may take: the height of the screen without the calendar under it.
    fn notes_most(&self, width: f32, shape: impl Fn() -> Shape) -> f32 {
        let probe = frame(self.notes_frame(width, 0.0), width, shape());
        let below = probe.height - probe.card.y + 10.0;
        let (work, scale) = monitor_work_area(Some(self.at.get()));
        let screen = (work.bottom - work.top) as f32 / scale;
        let head = PAD + 6.0 + NOTES_HEAD + 8.0 + 8.0;
        (screen - 2.0 * 10.0 - below - head)
            .min(screen * NOTES_SCREEN_PART)
            .clamp(NOTES_LEAST, NOTES_MOST)
    }

    fn notes_frame(&self, width: f32, most: f32) -> Notes {
        let s = self.settings.borrow();
        let notes = self.notes.borrow();
        let gfx = self.window.ui().gfx();
        let card_w = width - 2.0 * PAD;
        // the text of a card: the list (`card.w - 18`) without the margins of the card (14)
        let text_w = card_w - 32.0;
        let total: f32 = notes
            .iter()
            .map(|n| note_height(gfx, text_w, n) + NOTE_GAP)
            .sum();
        let body = if notes.is_empty() {
            NOTES_EMPTY
        } else if total <= most {
            total
        } else {
            // more than fits: the next notification shows at least its top, so it is clear that more are there
            let mut end = 0.0;
            let mut body = most;
            for n in notes.iter() {
                let next = end + note_height(gfx, text_w, n) + NOTE_GAP;
                if next > most {
                    if most - end < PEEK {
                        body = (end + PEEK).min(total);
                    }
                    break;
                }
                end = next;
            }
            body
        };
        let mut h = 6.0 + NOTES_HEAD + 8.0 + body + 8.0;
        // a height set with the mouse: the least, never lower than the first notification needs; more notifications
        // take more, as far as the screen has room (the user, 2026-12-11: only one was seen)
        let set = s.calendar_notif_height as f32;
        if set > 0.0 {
            let first = notes
                .first()
                .map_or(NOTES_EMPTY_LEAST, |n| note_height(gfx, text_w, n));
            let least = set.max(6.0 + NOTES_HEAD + 8.0 + first + 8.0);
            h = if notes.is_empty() {
                least
            } else {
                h.max(least)
            };
        }
        let h = h.max(self.keep.get());
        let card = Rect::new(PAD, PAD, card_w, h);
        let head_y = card.y + 6.0;
        let quiet = Rect::new(card.x + card.w - 6.0 - 34.0, head_y + 1.0, 34.0, 30.0);
        let clear = (!notes.is_empty()).then(|| {
            let w = gfx.measure(t("Clear all"), CLEAR) + 16.0;
            Rect::new(quiet.x - 4.0 - w, quiet.y, w, quiet.h)
        });
        let list_y = head_y + NOTES_HEAD + 8.0;
        let list = Rect::new(
            card.x + 12.0,
            list_y,
            card.w - 18.0,
            card.y + h - 8.0 - list_y,
        );
        Notes {
            card,
            clear,
            quiet,
            list,
            total,
        }
    }

    /// The icon of the app of a notification (`icon_keys`), mostly read already with the notifications.
    fn icon(&self, note: &Note, px: u32) -> Option<Rc<Pixels>> {
        let mut icons = self.icons.borrow_mut();
        for key in icon_keys(note) {
            let found = icons
                .entry(key.clone())
                .or_insert_with(|| icon_of(&key, note, px).map(Rc::new));
            if found.is_some() {
                return found.clone();
            }
        }
        None
    }

    /// The places of the notifications as they are scrolled.
    fn note_places(&self, n: &Notes) -> Vec<(u32, Rect)> {
        let mut y = n.list.y - self.scroll.get();
        let notes = self.notes.borrow();
        let gfx = self.window.ui().gfx();
        notes
            .iter()
            .map(|note| {
                let h = note_height(gfx, n.list.w - 14.0, note);
                let r = Rect::new(n.list.x, y, n.list.w, h);
                y += h + NOTE_GAP;
                (note.id, r)
            })
            .collect()
    }

    /// The whole card of the notifications in one picture (`picture`).
    #[cfg(test)]
    fn paint_notes(&self, p: &Painter, n: &Notes, c: &Palette) {
        p.fill(n.card, 10.0, card_fill(c));
        p.outline(n.card, 10.0, card_stroke(c));
        self.paint_notes_head(p, n, c);
        let notes = self.notes.borrow();
        if notes.is_empty() {
            let y = n.list.y + ((n.list.h - NOTES_EMPTY) / 2.0).max(0.0);
            p.at(n.list.x, y, |p| self.paint_empty(p, n, c));
            return;
        }
        p.clip(Rect::new(n.card.x, n.list.y, n.card.w, n.list.h), |p| {
            for (note, (_, r)) in notes.iter().zip(self.note_places(n)) {
                if r.y <= n.list.y + n.list.h && r.y + r.h >= n.list.y {
                    self.paint_note(p, note, r, c);
                }
            }
        });
        p.at(n.list.x + n.list.w + 1.0, n.list.y, |p| {
            self.paint_bar(p, n, c)
        });
    }

    /// The head of the card of the notifications: its title, "Clear all" and the bell of Do not disturb.
    fn paint_notes_head(&self, p: &Painter, n: &Notes, c: &Palette) {
        let hot = self.fade.hover();
        let lit = |spot: Spot, r: Rect| hot.fill(p, spot, r, 4.0, c.hover);
        let head = Rect::new(n.card.x + 12.0, n.quiet.y, 200.0, n.quiet.h);
        let count = self.notes.borrow().len();
        let more = n.total > n.list.h + 1.0;
        let title = if more {
            format!("{}  ({count})", t("Notifications"))
        } else {
            t("Notifications").to_string()
        };
        p.text(&title, head, HEADER, c.text);
        if let Some(r) = n.clear {
            lit(Spot::ClearAll, r);
            p.text(t("Clear all"), r, CLEAR, c.text);
        }
        lit(Spot::Quiet, n.quiet);
        let bell = Rect::new(n.quiet.x + 8.0, n.quiet.y + 6.0, 18.0, 18.0);
        p.glyph('\u{EA8F}', bell, 15.0, c.text);
        if system::quiet::is_on() {
            // the bell crossed out
            for i in 0..14 {
                let d = 2.0 + i as f32;
                p.fill(
                    Rect::new(bell.x + d - 0.9, bell.y + d - 0.9, 1.8, 1.8),
                    0.9,
                    c.text,
                );
            }
        }
    }

    /// "No new notifications" in the middle of the list (at 0, 0: the top left of the list).
    fn paint_empty(&self, p: &Painter, n: &Notes, c: &Palette) {
        let text = if system::quiet::is_on() {
            t("Do not disturb is on")
        } else {
            t("No new notifications")
        };
        p.text(
            text,
            Rect::new(0.0, 0.0, n.list.w, NOTES_EMPTY),
            EMPTY,
            c.text2,
        );
    }

    /// One notification at `r`.
    fn paint_note(&self, p: &Painter, note: &Note, r: Rect, c: &Palette) {
        let hot = self.fade.hover();
        let px = (22.0 * self.window.scale()).round() as u32;
        p.fill(r, 8.0, band(c));
        hot.fill(p, Spot::Open(note.id), r, 8.0, c.hover);
        let x = r.x + 10.0;
        let head = Rect::new(x, r.y + 6.0, r.w - 14.0, 24.0);
        let logo = Rect::new(head.x, head.y + 1.0, 22.0, 22.0);
        let app_x = match self.icon(note, px) {
            Some(pixels) => {
                p.picture(&pixels, logo);
                logo.x + 30.0
            }
            None => head.x,
        };
        let close = Rect::new(head.x + head.w - 24.0, head.y, 24.0, 24.0);
        hot.fill(p, Spot::Dismiss(note.id), close, 4.0, c.hover);
        p.glyph('\u{E711}', close, 10.0, c.text);
        let time = notifications::time_text(note.time);
        let time_w = p.gfx.measure(&time, NOTE_TIME);
        let time_r = Rect::new(close.x - 6.0 - time_w, head.y, time_w, head.h);
        p.text(&time, time_r, NOTE_TIME, c.text3);
        let app = Rect::new(app_x, head.y, time_r.x - 6.0 - app_x, head.h);
        p.text(&note.app, app, NOTE_APP, c.text2);
        let mut y = head.y + head.h + 2.0;
        p.text(
            &note.title,
            Rect::new(x, y, r.w - 14.0, 18.0),
            NOTE_TITLE,
            c.text,
        );
        y += 20.0;
        if !note.text.is_empty() {
            let bottom = r.y + r.h - 8.0;
            let text = Rect::new(x, y, r.w - 14.0, (bottom - y).max(0.0));
            p.text_wrapped_cut(&note_text(note), text, NOTE_TEXT, c.text2);
        }
    }

    /// More notifications than fit: a thin scroll bar beside the list, as in the notification center of Windows (at
    /// 0, 0: the top of the list).
    fn paint_bar(&self, p: &Painter, n: &Notes, c: &Palette) {
        if n.total <= n.list.h + 1.0 {
            return;
        }
        let track = Rect::new(0.0, 2.0, SCROLL_BAR, n.list.h - 4.0);
        let thumb_h = (track.h * n.list.h / n.total).max(24.0).min(track.h);
        let most = (n.total - n.list.h).max(1.0);
        let y = track.y + (track.h - thumb_h) * (self.scroll.get() / most).clamp(0.0, 1.0);
        p.fill(track, SCROLL_BAR / 2.0, c.text3.with_alpha(40));
        p.fill(
            Rect::new(track.x, y, SCROLL_BAR, thumb_h),
            SCROLL_BAR / 2.0,
            c.text3,
        );
    }

    /// The labels of the month and the year: the year alone, or the twelve years, while picking.
    fn labels(&self) -> (String, String) {
        let v = self.view.get();
        match v.pick {
            Pick::Days => (format(v.month, "MMMM"), v.month.year.to_string()),
            Pick::Months => (v.month.year.to_string(), String::new()),
            Pick::Years => {
                let from = v.years_from();
                (format!("{from} – {}", from + 11), String::new())
            }
        }
    }

    fn frame(&self) -> Frame {
        let s = self.settings.borrow();
        let (month, year) = self.labels();
        let gfx = self.window.ui().gfx();
        let labels = (gfx.measure(&month, LABEL), gfx.measure(&year, LABEL));
        let width = s.calendar_width.clamp(340.0, 760.0) as f32;
        let pick = self.view.get().pick;
        let events = self.events_height();
        let shape = || Shape {
            folded: self.folded.get(),
            weeks: s.calendar_week_numbers,
            labels,
            pick,
            events,
            keep: self.keep_card.get(),
        };
        let most = self.notes_most(width, shape);
        frame(self.notes_frame(width, most), width, shape())
    }

    /// The bottom where it was, its height for what it shows. Shown, the window changes smoothly: the panel and every
    /// part move together, so what stays on the screen stands still.
    fn place(&self) -> Result<()> {
        let at = self.at.get();
        let (work, scale) = monitor_work_area(Some(at));
        let f = self.frame();
        self.placed.set(f.height);
        if f.body.is_some() {
            self.keep_card.set(f.card.h);
        }
        let (w, h) = (
            (f.width * scale).round() as i32,
            (f.height * scale).round() as i32,
        );
        let gap = (10.0 * scale) as i32;
        let rect = self.side.get().rect(at, w, h, work, gap);
        // the window: a column of the work area as wide as the panel with its shadow; the panel changes in it
        let m = panel_room(scale);
        let room = RECT {
            left: rect.left - m,
            top: work.top.min(rect.top - m),
            right: rect.right + m,
            bottom: work.bottom.max(rect.bottom),
        };
        let moved = self.room.replace(room) != room;
        if moved {
            self.window.place(room);
        }
        let fresh = self.make_parts(&f)?;
        let shown = self.window.visible() && !moved && !fresh;
        let length = if shown {
            MOVE_MS * self.window.ui().speed()
        } else {
            0.0
        };
        self.arrange(&f, length)?;
        let panel = RECT {
            left: rect.left - room.left,
            top: rect.top - room.top,
            right: rect.right - room.left,
            bottom: rect.bottom - room.top,
        };
        self.window.set_panel(panel, length)?;
        self.draw(true)
    }

    /// The parts for the width and the scale of the window, made again when they changed; true when made.
    fn make_parts(&self, f: &Frame) -> Result<bool> {
        let scale = self.window.scale();
        let same = self
            .parts
            .borrow()
            .as_ref()
            .is_some_and(|p| p.width == f.width && p.scale == scale);
        if same {
            return Ok(false);
        }
        let ui = self.window.ui();
        let (work, _) = monitor_work_area(Some(self.at.get()));
        // as tall as the monitor: another height only moves them
        let tall = ((work.bottom - work.top) as f32 / scale).max(f.height);
        let parts = Parts {
            width: f.width,
            scale,
            card: Plate::new(ui, 10.0, scale)?,
            head: Layer::new(ui, f.width, NOTES_HEAD + 14.0, scale)?,
            list: Group::new(ui, scale)?,
            empty: Layer::new(ui, f.notes.card.w, NOTES_EMPTY, scale)?,
            bar: Layer::new(ui, SCROLL_BAR, tall, scale)?,
            calendar: Layer::new(ui, f.width, tall, scale)?,
            grip: Layer::new(ui, 22.0, 22.0, scale)?,
            notes: HashMap::new(),
            leaving: vec![],
        };
        self.window.clear()?;
        for v in [
            parts.card.visual()?,
            parts.head.visual()?,
            parts.list.visual()?,
            parts.calendar.visual()?,
            parts.grip.visual()?,
        ] {
            self.window.add(&v)?;
        }
        parts.list.add(&parts.empty.visual()?)?;
        parts.list.add_fixed(&parts.bar.visual()?)?;
        *self.parts.borrow_mut() = Some(parts);
        Ok(true)
    }

    /// Every part to its place in `f`, for `length` ms (0: at once).
    fn arrange(&self, f: &Frame, length: f32) -> Result<()> {
        let mut parts = self.parts.borrow_mut();
        let Some(p) = parts.as_mut() else {
            return Ok(());
        };
        let n = &f.notes;
        p.card.set(n.card, length)?;
        p.head.go(0.0, n.card.y, length)?;
        p.list
            .set(Rect::new(n.card.x, n.list.y, n.card.w, n.list.h), length)?;
        p.list.scroll_to(self.scroll.get(), length)?;
        let empty = self.notes.borrow().is_empty();
        let middle = ((n.list.h - NOTES_EMPTY) / 2.0).max(0.0);
        p.empty.go(n.list.x - n.card.x, middle, length)?;
        p.empty.fade(if empty { 1.0 } else { 0.0 }, length)?;
        p.bar.place(n.list.x + n.list.w + 1.0 - n.card.x, 0.0)?;
        p.calendar.go(0.0, f.card.y, length)?;
        match self.grip(f.height) {
            Some(g) => {
                p.grip.go(g.x, g.y, length)?;
                p.grip.set_opacity(1.0)?;
            }
            None => p.grip.set_opacity(0.0)?,
        }
        // the notifications: a new one comes in from above, one dismissed slides away, the others move to their places
        let ui = self.window.ui();
        let x = n.list.x - n.card.x;
        let mut y = 0.0;
        let gfx = ui.gfx();
        let notes = self.notes.borrow();
        let mut places = vec![];
        for note in notes.iter() {
            let h = note_height(gfx, n.list.w - 14.0, note);
            places.push((note.id, y, h));
            y += h + NOTE_GAP;
        }
        let gone: Vec<u32> = p
            .notes
            .keys()
            .filter(|id| !places.iter().any(|(i, _, _)| i == *id))
            .copied()
            .collect();
        for id in gone {
            let Some(old) = p.notes.remove(&id) else {
                continue;
            };
            if length > 0.0 {
                // gone before the ones below are where it was
                old.layer.go(x + 64.0, old.y, length)?;
                old.layer.fade(0.0, length * 0.45)?;
                p.leaving.push(old.layer);
                self.window.timer(LEAVE_TIMER, length as u32 + 80);
            } else {
                p.list.remove(&old.layer.visual()?)?;
            }
        }
        for (id, y, h) in places {
            if let Some(part) = p.notes.get_mut(&id)
                && part.w == n.list.w
                && part.h == h
            {
                part.layer.go(x, y, length)?;
                part.y = y;
                continue;
            }
            let fresh = match p.notes.remove(&id) {
                Some(old) => {
                    p.list.remove(&old.layer.visual()?)?;
                    false
                }
                None => true,
            };
            let layer = Layer::new(ui, n.list.w, h, p.scale)?;
            p.list.add(&layer.visual()?)?;
            if fresh && length > 0.0 {
                layer.place(x, y - 16.0)?;
                layer.set_opacity(0.0)?;
                layer.go(x, y, length)?;
                layer.fade(1.0, length)?;
            } else {
                layer.place(x, y)?;
            }
            p.notes.insert(
                id,
                NotePart {
                    layer,
                    w: n.list.w,
                    h,
                    y,
                },
            );
        }
        Ok(())
    }

    /// The notifications dismissed faded out: their parts go.
    fn drop_leaving(&self) -> Result<()> {
        self.window.stop_timer(LEAVE_TIMER);
        if let Some(p) = self.parts.borrow_mut().as_mut() {
            for layer in p.leaving.drain(..) {
                p.list.remove(&layer.visual()?)?;
            }
        }
        Ok(())
    }

    fn redraw(&self) -> Result<()> {
        self.draw(false)
    }

    /// Draws the parts again; the notifications only with `all`, else those whose highlight changes.
    fn draw(&self, all: bool) -> Result<()> {
        let parts = self.parts.borrow();
        let Some(p) = parts.as_ref() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let (c, f) = (ui.palette(), self.frame());
        self.fade.follow(self.hot.get());
        let n = &f.notes;
        p.card.colors(card_fill(&c), card_stroke(&c))?;
        p.head.draw(ui, |q| {
            q.at(0.0, -n.card.y, |q| self.paint_notes_head(q, n, &c))
        })?;
        p.empty.draw(ui, |q| self.paint_empty(q, n, &c))?;
        p.bar.draw(ui, |q| self.paint_bar(q, n, &c))?;
        p.calendar.draw(ui, |q| {
            q.at(0.0, -f.card.y, |q| self.paint_calendar(q, &f, &c))
        })?;
        if let Some(g) = self.grip(f.height) {
            p.grip.draw(ui, |q| {
                q.at(-g.x, -g.y, |q| self.paint_grip(q, f.height, c.text2));
            })?;
        }
        let hot: HashSet<u32> = self
            .fade
            .hover()
            .parts()
            .filter_map(|(spot, _)| match spot {
                Spot::Dismiss(id) | Spot::Open(id) => Some(id),
                _ => None,
            })
            .collect();
        let before = self.drawn_hot.replace(hot.clone());
        for note in self.notes.borrow().iter() {
            let id = note.id;
            if !(all || hot.contains(&id) || before.contains(&id)) {
                continue;
            }
            if let Some(part) = p.notes.get(&id) {
                let r = Rect::new(n.list.x, 0.0, part.w, part.h);
                part.layer
                    .draw(ui, |q| q.at(-r.x, 0.0, |q| self.paint_note(q, note, r, &c)))?;
            }
        }
        // the highlight still changing: drawn again in a moment
        if self.fade.running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        Ok(())
    }

    /// A picture without showing the window, for comparing.
    #[cfg(test)]
    pub fn picture(
        &self,
        settings: &Settings,
        view: View,
        c: &Palette,
        back: Color,
    ) -> Result<Pixels> {
        *self.settings.borrow_mut() = settings.clone();
        *self.names.borrow_mut() = day_names();
        self.view.set(view);
        self.hot.set(Some(Spot::Day(view.today + 3)));
        self.fade.reset(self.hot.get());
        let day = view.selected.unwrap_or(view.today) * DAY;
        let event = |summary: &str, location: &str, from: i64, to: i64, all_day: bool| ics::Event {
            summary: summary.into(),
            location: location.into(),
            start: day + from * 3600,
            end: day + to * 3600,
            all_day,
        };
        let events = vec![
            event("Dovolená", "", 0, 24, true),
            event("Porada týmu", "Zasedačka 2", 14, 15, false),
            event("Plavání", "", 18, 19, false),
        ];
        *self.events.borrow_mut() = Some((view.first_shown(), Some(events)));
        let time = (1_796_472_000 + 11_644_473_600) * 10_000_000;
        *self.notes.borrow_mut() = vec![
            Note {
                id: 1,
                app: "Outlook".into(),
                aumid: String::new(),
                title: "Porada týmu".into(),
                text: vec!["Dnes 14:00 – 15:00, zasedačka 2".into()],
                logo: vec![],
                key: String::new(),
                time,
            },
            Note {
                id: 2,
                app: "Windows Update".into(),
                aumid: String::new(),
                title: "Restart je potřeba".into(),
                text: vec![],
                logo: vec![],
                key: String::new(),
                time,
            },
        ];
        let f = self.frame();
        let gfx = self.window.ui().gfx();
        gfx.off_screen(f.width, f.height, 1.5, back, |p| self.paint(p, &f, c))
    }

    /// The whole window in one picture (`picture`).
    #[cfg(test)]
    fn paint(&self, p: &Painter, f: &Frame, c: &Palette) {
        self.paint_notes(p, &f.notes, c);
        self.paint_calendar(p, f, c);
        self.paint_grip(p, f.height, c.text2);
    }

    /// The card of the calendar.
    fn paint_calendar(&self, p: &Painter, f: &Frame, c: &Palette) {
        let v = self.view.get();
        let hot = self.fade.hover();
        let lit = |spot: Spot, r: Rect, radius: f32| hot.fill(p, spot, r, radius, c.hover);
        p.fill(f.card, 10.0, card_fill(c));
        p.outline(f.card, 10.0, card_stroke(c));
        // today in the colour of the accent, with the sign of a calendar (the user, 2026-12-14)
        let text = today_text(v.today);
        let sign = 24.0;
        let w = p.gfx.measure(&text, HEADER).min(f.today.w - sign);
        let today = Rect::new(f.today.x, f.today.y, w + sign, f.today.h);
        lit(Spot::Today, today.inset(-3.0), 4.0);
        let glyph = Rect::new(today.x, today.y + (today.h - 18.0) / 2.0, 18.0, 18.0);
        p.glyph('\u{E787}', glyph, 14.0, c.accent);
        p.text(
            &text,
            Rect::new(today.x + sign, today.y, w, today.h),
            HEADER,
            c.accent,
        );
        lit(Spot::Fold, f.fold, 4.0);
        let fold = if self.folded.get() {
            '\u{E70E}'
        } else {
            '\u{E70D}'
        };
        p.glyph(fold, f.fold, 11.0, c.text);
        let Some(b) = &f.body else { return };
        if let Some(r) = b.events {
            self.paint_events(p, r, c);
        }
        let strip_line = Rect::new(f.card.x + 1.0, f.card.y + STRIP, f.card.w - 2.0, 1.0);
        p.fill(strip_line, 0.0, c.divider);
        let (month, year) = self.labels();
        lit(Spot::Month, b.month, 5.0);
        p.text(&month, b.month.inset(5.0), LABEL, c.text);
        if let Some(r) = b.year {
            lit(Spot::Year, r, 5.0);
            p.text(&year, r.inset(5.0), LABEL, c.text);
        }
        lit(Spot::Previous, b.previous, 4.0);
        p.glyph('\u{E70E}', b.previous, 12.0, c.text);
        lit(Spot::Next, b.next, 4.0);
        p.glyph('\u{E70D}', b.next, 12.0, c.text);
        match v.pick {
            Pick::Days => self.paint_days(p, b, &v, c),
            Pick::Months => {
                let today = Date::from_days(v.today);
                for m in 1..=12 {
                    let name = format(Date::new(v.month.year, m, 1), "MMMM");
                    let now = v.month.year == today.year && m == today.month;
                    let shown = m == v.month.month;
                    paint_pick(
                        p,
                        b.pick_cell(m as usize - 1),
                        &name,
                        now,
                        shown,
                        hot.tint(Spot::Pick(m), c.hover),
                        c,
                    );
                }
            }
            Pick::Years => {
                let from = v.years_from();
                let this = Date::from_days(v.today).year;
                for y in from..from + 12 {
                    let shown = y == v.month.year;
                    let r = b.pick_cell((y - from) as usize);
                    paint_pick(
                        p,
                        r,
                        &y.to_string(),
                        y == this,
                        shown,
                        hot.tint(Spot::Pick(y), c.hover),
                        c,
                    );
                }
            }
        }
    }

    fn paint_days(&self, p: &Painter, b: &Body, v: &View, c: &Palette) {
        let events = self.events.borrow();
        let dots: &[ics::Event] = match events.as_ref() {
            Some((page, Some(all))) if *page == v.first_shown() && self.events_on() => all,
            _ => &[],
        };
        let names = self.names.borrow();
        let cols = b.columns() as usize;
        for i in 0..7 {
            let name = names
                .get(((v.first_day + i) % 7) as usize)
                .cloned()
                .unwrap_or_default();
            let w = b.names.w / cols as f32;
            let x = b.names.x + (i as usize + cols - 7) as f32 * w;
            p.text(
                &name,
                Rect::new(x, b.names.y, w, b.names.h),
                DAY_NAME,
                c.text,
            );
        }
        let start = v.first_shown();
        let chosen = v.selected.unwrap_or(v.today);
        if (start..start + 42).contains(&chosen) {
            let row = ((chosen - start) / 7) as usize;
            let r = Rect::new(
                b.grid.x,
                b.grid.y + row as f32 * CELL + 2.0,
                b.grid.w,
                CELL - 4.0,
            );
            p.fill(r, 8.0, band(c));
        }
        for i in 0..42usize {
            let (row, col) = (i / 7, i % 7);
            let day = start + i as i64;
            if col == 0 && b.weeks {
                let w = b.grid.w / 8.0;
                let r = Rect::new(b.grid.x, b.grid.y + row as f32 * CELL, w, CELL);
                p.text(&iso_week(day).to_string(), r, WEEK, c.text3);
            }
            let cell = b.cell(row, col);
            let circle = Rect::new(cell.x + (cell.w - 36.0) / 2.0, cell.y + 2.0, 36.0, 36.0);
            let d = Date::from_days(day);
            let today = day == v.today;
            if today {
                p.fill(circle, 7.0, c.accent);
            } else if v.selected == Some(day) {
                p.outline(circle.inset(0.75), 7.0, c.text2);
            }
            self.fade
                .hover()
                .fill(p, Spot::Day(day), circle, 7.0, c.hover);
            let (style, ink) = match (today, d.month == v.month.month) {
                (true, _) => (TODAY, on_accent(c)),
                (false, true) => (DAY_TEXT, c.text),
                (false, false) => (DAY_TEXT, c.text3),
            };
            p.text(&d.day.to_string(), circle, style, ink);
            if dots.iter().any(|e| on_day(e, day)) {
                let color = match (today, d.month == v.month.month) {
                    (true, _) => on_accent(c),
                    (false, true) => c.accent,
                    (false, false) => c.text3,
                };
                let dot = Rect::new(circle.x + 16.0, cell.y + CELL - 9.0, 4.0, 4.0);
                p.fill(dot, 2.0, color);
            }
        }
    }

    fn under(&self, x: f32, y: f32) -> Option<Spot> {
        let f = self.frame();
        let v = self.view.get();
        let n = &f.notes;
        if n.clear.is_some_and(|r| r.contains(x, y)) {
            return Some(Spot::ClearAll);
        }
        if n.quiet.contains(x, y) {
            return Some(Spot::Quiet);
        }
        if n.list.contains(x, y) {
            let places = self.note_places(n);
            let close = |r: &Rect| Rect::new(r.x + r.w - 4.0 - 24.0, r.y + 6.0, 24.0, 24.0);
            return places
                .iter()
                .find(|(_, r)| r.contains(x, y))
                .map(|(id, r)| {
                    if close(r).contains(x, y) {
                        Spot::Dismiss(*id)
                    } else {
                        Spot::Open(*id)
                    }
                });
        }
        if f.today.contains(x, y) {
            return Some(Spot::Today);
        }
        if f.fold.contains(x, y) {
            return Some(Spot::Fold);
        }
        let b = f.body.as_ref()?;
        if let Some(r) = b.events
            && r.contains(x, y)
            && self.settings.borrow().calendar_source == 1
        {
            let top = r.y + 9.0 + 22.0;
            let n = ((y - top) / (EVENT + 2.0)).floor();
            let count = self.day_events().map_or(0, |l| l.len());
            return (n >= 0.0 && (n as usize) < count).then_some(Spot::Event(n as usize));
        }
        for (spot, r) in [
            (Spot::Month, Some(b.month)),
            (Spot::Year, b.year),
            (Spot::Previous, Some(b.previous)),
            (Spot::Next, Some(b.next)),
        ] {
            if r.is_some_and(|r| r.contains(x, y)) {
                return Some(spot);
            }
        }
        match v.pick {
            Pick::Days => (0..42).find_map(|i| {
                b.cell(i / 7, i % 7)
                    .contains(x, y)
                    .then_some(Spot::Day(v.first_shown() + i as i64))
            }),
            Pick::Months => (1..=12i64)
                .find(|&m| b.pick_cell(m as usize - 1).contains(x, y))
                .map(Spot::Pick),
            Pick::Years => {
                let from = v.years_from();
                (from..from + 12)
                    .find(|&year| b.pick_cell((year - from) as usize).contains(x, y))
                    .map(Spot::Pick)
            }
        }
    }

    fn click(&self, spot: Spot) -> Result<()> {
        let mut v = self.view.get();
        match spot {
            Spot::ClearAll => {
                let ids: Vec<u32> = self.notes.borrow().iter().map(|n| n.id).collect();
                notifications::clear();
                return self.dismiss(&ids);
            }
            Spot::Quiet => {
                let _ = system::quiet::set(!system::quiet::is_on());
                return self.redraw();
            }
            Spot::Dismiss(id) => return self.dismiss(&[id]),
            Spot::Open(id) => {
                let target = self.notes.borrow().iter().find(|n| n.id == id).map(|n| {
                    if n.aumid == shell::notify::APP_ID {
                        shell::notify::source(&n.title).unwrap_or_default()
                    } else if !n.aumid.is_empty() {
                        format!("shell:AppsFolder\\{}", n.aumid)
                    } else {
                        n.key.clone()
                    }
                });
                let Some(target) = target.filter(|t| !t.is_empty()) else {
                    return Ok(());
                };
                self.tip.hide();
                self.window.hide();
                shell::programs::open(&target, "", false);
                // Windows takes away a notification clicked on
                return self.dismiss(&[id]);
            }
            Spot::Event(n) => {
                self.tip.hide();
                let event = self.day_events().ok().and_then(|l| l.get(n).cloned());
                if let Some((id, store)) = event.as_ref().and_then(outlook_id) {
                    self.window.hide();
                    system::outlook::open(id, store);
                }
                return Ok(());
            }
            Spot::Today => v.back_to_today(),
            Spot::Fold => {
                self.folded.set(!self.folded.get());
                self.keep_card.set(0.0);
                return self.place();
            }
            Spot::Month => {
                v.pick = match v.pick {
                    Pick::Days => Pick::Months,
                    Pick::Months => Pick::Years,
                    Pick::Years => Pick::Days,
                };
                v.top = None;
            }
            Spot::Year => {
                v.pick = Pick::Years;
                v.top = None;
            }
            Spot::Previous => v.shift(-1),
            Spot::Next => v.shift(1),
            Spot::Day(day) => v.select(day),
            Spot::Pick(n) => match v.pick {
                Pick::Months => {
                    v.month = Date::new(v.month.year, n, 1);
                    v.pick = Pick::Days;
                }
                _ => {
                    v.month = Date::new(n, v.month.month, 1);
                    v.pick = Pick::Months;
                }
            },
        }
        self.view.set(v);
        self.refresh()
    }
}

/// `hot`: the highlight under the mouse, as much of it as the cell has now.
fn paint_pick(
    p: &Painter,
    r: Rect,
    text: &str,
    now: bool,
    shown: bool,
    hot: Option<Color>,
    c: &Palette,
) {
    if now {
        p.fill(r, 8.0, c.accent);
    } else if shown {
        p.outline(r.inset(0.75), 8.0, c.text2);
    }
    if let Some(hover) = hot {
        p.fill(r, 8.0, hover);
    }
    let (style, ink) = if now {
        (PICK_NOW, on_accent(c))
    } else {
        (PICK, c.text)
    };
    p.text(text, r, style, ink);
}

impl Calendar {
    fn over_notes(&self) -> bool {
        let (x, y) = self.mouse.get();
        self.frame().notes.card.contains(x, y)
    }
}

impl Handler for Calendar {
    fn event(&self, e: Event) {
        let result = match e {
            Event::Active(false) if self.window.focus_lost_early() => Ok(()),
            Event::Key(VK_ESCAPE, _) | Event::Close | Event::Active(false) => {
                self.opening.set(false);
                self.tip.hide();
                self.window.hide();
                Ok(())
            }
            Event::Timer(FADE_TIMER) => self.redraw(),
            Event::Timer(OPEN_TIMER) => self.open_now(),
            Event::Timer(LEAVE_TIMER) => self.drop_leaving(),
            Event::Wake => {
                let notes = self.take_notes();
                let events = self.take_events();
                if self.opening.get() {
                    if self.all_read() {
                        self.open_now()
                    } else {
                        Ok(())
                    }
                } else if !self.window.visible() {
                    Ok(())
                } else if notes {
                    self.place()
                } else if events {
                    self.refresh()
                } else {
                    Ok(())
                }
            }
            Event::Move(_, _) if self.sizing.get().is_some() => self.move_grip().map(|_| ()),
            Event::Down(Button::Left, x, y) if self.press_grip(x, y) => Ok(()),
            Event::Up(Button::Left, _, _) if self.release_grip() => Ok(()),
            Event::Move(x, y) => {
                self.grip_cursor(x, y, self.placed.get());
                self.mouse.set((x, y));
                let spot = self.under(x, y);
                if self.hot.replace(spot) == spot {
                    return;
                }
                self.tip_for(spot);
                self.redraw()
            }
            Event::Leave => {
                self.hot.set(None);
                self.tip.hide();
                self.redraw()
            }
            Event::Up(Button::Left, x, y) => match self.under(x, y) {
                Some(spot) => self.click(spot),
                None => Ok(()),
            },
            Event::Wheel(w) if self.over_notes() => {
                let n = self.frame().notes;
                let most = (n.total - n.list.h).max(0.0);
                self.scroll
                    .set((self.scroll.get() - w * 60.0).clamp(0.0, most));
                if let Some(p) = self.parts.borrow().as_ref() {
                    let _ = p
                        .list
                        .scroll_to(self.scroll.get(), SCROLL_MS * self.window.ui().speed());
                }
                self.redraw()
            }
            Event::Wheel(w) if !self.folded.get() => {
                let mut v = self.view.get();
                v.roll(if w > 0.0 { -1 } else { 1 });
                self.view.set(v);
                self.refresh()
            }
            Event::Theme => self.draw(true),
            _ => Ok(()),
        };
        if let Err(err) = result {
            crate::diag::error("calendar", &err.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_weeks_from_the_first_day() {
        // December 2026 begins on a Tuesday
        let today = Date::new(2026, 12, 5).days();
        let mut v = View::new(today, 0);
        assert_eq!(Date::from_days(v.first_shown()), Date::new(2026, 11, 30));
        v.first_day = 6;
        assert_eq!(Date::from_days(v.first_shown()), Date::new(2026, 11, 29));
        v.first_day = 0;
        v.shift(1);
        assert_eq!(v.month, Date::new(2027, 1, 1));
        assert_eq!(Date::from_days(v.first_shown()), Date::new(2026, 12, 28));
    }

    #[test]
    fn the_wheel_moves_by_weeks() {
        let today = Date::new(2026, 12, 5).days();
        let mut v = View::new(today, 0);
        let first = v.first_shown();
        for _ in 0..2 {
            v.roll(1);
        }
        assert_eq!(v.first_shown(), first + 14);
        assert_eq!(v.month, Date::new(2026, 12, 1));
        v.roll(1);
        assert_eq!(v.month, Date::new(2027, 1, 1));
        // a day of another month keeps the days where they are
        v.select(first + 30);
        assert_eq!(v.first_shown(), first + 21);
        v.back_to_today();
        assert_eq!(v, View::new(today, 0));
    }

    #[test]
    fn picking_months_and_years() {
        let mut v = View::new(Date::new(2026, 12, 5).days(), 0);
        v.pick = Pick::Months;
        v.shift(-1);
        assert_eq!(v.month, Date::new(2025, 12, 1));
        v.pick = Pick::Years;
        assert_eq!(v.years_from(), 2016);
        v.shift(1);
        assert_eq!(v.month.year, 2037);
        assert_eq!(v.years_from(), 2028);
    }

    #[test]
    fn iso_weeks() {
        assert_eq!(iso_week(Date::new(2026, 1, 1).days()), 1);
        assert_eq!(iso_week(Date::new(2027, 1, 1).days()), 53);
        assert_eq!(iso_week(Date::new(2026, 12, 5).days()), 49);
        assert_eq!(iso_week(Date::new(2024, 12, 30).days()), 1);
    }
}
