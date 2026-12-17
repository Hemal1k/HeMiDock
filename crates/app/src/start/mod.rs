//! Start in its three looks (`StartLayout`): two columns (the default: the pinned apps or all apps, the search on
//! top or at the bottom (`StartSearchPosition`), the side column with the user, places and power), Modern (the search at the top, the pinned apps as tiles,
//! all apps under them, the user and power at the bottom) and Full screen (the same over the whole monitor, dark, all
//! apps as one overview of tiles).

mod grip;
mod icons;
pub mod model;

use crate::items;
use config::Settings;
use logic::text::t;
use model::{Item, Look, Model, Page, Row, What};
use shell::catalog;
use shell::programs;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use ui::*;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::Result;

const WIDTH: f32 = 560.0;
const ICON: f32 = 28.0;
const ITEM: f32 = 46.0;
const LETTER: f32 = 39.0;
const HEADING: f32 = 30.0;
const NOTE: f32 = 34.0;
const SMALL: f32 = 40.0;
const SMALL_STYLE: Style = Style::new(Font::Text, 12.5, Align::Start);
const SUB_STYLE: Style = Style::new(Font::Text, 11.5, Align::Start);
const PLACE: f32 = 34.0;
const POWER: f32 = 36.0;
const FIELD: f32 = 32.0;
const SWITCH: f32 = 31.0;
const SMALL_POWER: f32 = 34.0;

const NAME: Style = Style::new(Font::Text, 13.0, Align::Start);
const LETTER_STYLE: Style = Style::new(Font::Semibold, 14.0, Align::Start);
const HEADING_STYLE: Style = Style::new(Font::Semibold, 14.0, Align::Start);
const CARD_TITLE: Style = Style::new(Font::Semibold, 20.0, Align::Middle);
const SWITCH_STYLE: Style = Style::new(Font::Semibold, 13.0, Align::Start);
const USER_STYLE: Style = Style::new(Font::Semibold, 13.5, Align::Start);
const TILE_NAME: Style = Style::new(Font::Text, 12.0, Align::Middle);
const FULL_TILE_NAME: Style = Style::new(Font::Text, 13.0, Align::Middle);

/// The tiles of the looks Modern and Full screen: in a row, their size and the size of their icon.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TileSize {
    columns: usize,
    w: f32,
    h: f32,
    icon: f32,
}

/// Modern as many tiles as fit (at least 3) with room for two lines of the name; Full screen bigger
/// tiles, whole ones, at most 10 in a row and 82 % of the width.
fn tile_size(s: &Settings, look: Look, width: f32) -> TileSize {
    let icon = s.start_icon_size as f32;
    if look == Look::FullScreen {
        let icon = (icon * 1.6).max(56.0);
        let w = (icon * 2.1).round() + 8.0;
        let columns = ((width * 0.82).min(w * 10.0) / w).floor().clamp(3.0, 10.0) as usize;
        TileSize {
            columns,
            w,
            h: (w * 0.85).round(),
            icon,
        }
    } else {
        let available = width - 40.0 - 8.0;
        let columns = ((available / (icon * 2.6)) as usize).max(3);
        TileSize {
            columns,
            w: (available / columns as f32).floor(),
            h: (icon + 6.0 + 2.0 * (12.0f32 * 1.34).ceil() + 14.0).ceil(),
            icon,
        }
    }
}

/// The width of Start in points: Modern as set, Two columns fixed; Full screen is the monitor.
fn start_width(s: &Settings) -> f32 {
    match Look::of(s.start_layout) {
        Look::Modern => (s.start_width as f32).clamp(460.0, 960.0),
        _ => WIDTH,
    }
}

fn side_fill(c: &Palette) -> Color {
    if c.light {
        Color(0x80FF_FFFF)
    } else {
        Color(0x4C3A_3A3A)
    }
}

struct Place {
    id: &'static str,
    glyph: char,
    open: &'static str,
}

/// The groups of the side column, a line between them.
const PLACES: [&[Place]; 2] = [
    &[
        Place {
            id: "Documents",
            glyph: '\u{E8A5}',
            open: "shell:Personal",
        },
        Place {
            id: "Pictures",
            glyph: '\u{EB9F}',
            open: "shell:My Pictures",
        },
        Place {
            id: "Music",
            glyph: '\u{EC4F}',
            open: "shell:My Music",
        },
        Place {
            id: "Videos",
            glyph: '\u{E714}',
            open: "shell:My Video",
        },
        Place {
            id: "Downloads",
            glyph: '\u{E896}',
            open: "shell:Downloads",
        },
        Place {
            id: "User folder",
            glyph: '\u{E77B}',
            open: "shell:Profile",
        },
        Place {
            id: "This PC",
            glyph: '\u{E7F4}',
            open: "shell:MyComputerFolder",
        },
        Place {
            id: "Network",
            glyph: '\u{E968}',
            open: "shell:NetworkPlacesFolder",
        },
        Place {
            id: "Recycle Bin",
            glyph: '\u{E74D}',
            open: "shell:RecycleBinFolder",
        },
    ],
    &[
        Place {
            id: "Settings",
            glyph: '\u{E713}',
            open: "ms-settings:",
        },
        Place {
            id: "Control Panel",
            glyph: '\u{E9E9}',
            open: "control.exe",
        },
        Place {
            id: "Devices and printers",
            glyph: '\u{E772}',
            open: "ms-settings:bluetooth",
        },
        Place {
            id: "Task Manager",
            glyph: '\u{E9D9}',
            open: "taskmgr.exe",
        },
        Place {
            id: "Run",
            glyph: '\u{E756}',
            open: "",
        },
    ],
];

/// The power items in their groups.
pub(crate) const POWER_ITEMS: [&[&str]; 2] = [
    &["Lock", "Sign out"],
    &["Sleep", "Hibernate", "Shut down", "Restart"],
];

/// The ids of the places in their default groups.
pub(crate) fn place_ids() -> Vec<Vec<&'static str>> {
    PLACES
        .iter()
        .map(|g| g.iter().map(|p| p.id).collect())
        .collect()
}

/// The places switched on, in the order set with the mouse, in groups without the empty ones.
fn shown_places(s: &Settings) -> Vec<Vec<&'static Place>> {
    let off = items::split(&s.classic_places_hidden);
    let ids = place_ids();
    let groups: Vec<&[&'static str]> = ids.iter().map(Vec::as_slice).collect();
    let place = |id: &str| PLACES.iter().flat_map(|g| g.iter()).find(|p| p.id == id);
    let groups = items::regrouped(&groups, &s.classic_places_order)
        .into_iter()
        .map(|g| {
            g.into_iter()
                .filter(|id| !off.contains(id))
                .filter_map(place)
                .collect::<Vec<_>>()
        });
    groups.filter(|g| !g.is_empty()).collect()
}

/// While updates wait for a restart, the power menus offer them next to the plain items, as Windows does.
pub const UPDATE_SHUT_DOWN: &str = "Update and shut down";
pub const UPDATE_RESTART: &str = "Update and restart";

/// The update items before "Shut down" and "Restart" while updates wait (each only when its plain item is shown).
fn with_updates(group: Vec<&'static str>, pending: bool) -> Vec<&'static str> {
    if !pending {
        return group;
    }
    let mut all = vec![];
    for id in group {
        match id {
            "Shut down" => all.push(UPDATE_SHUT_DOWN),
            "Restart" => all.push(UPDATE_RESTART),
            _ => {}
        }
        all.push(id);
    }
    all
}

/// The power items switched on, in the order of the settings (the same in Start and in the menu of the Start button).
pub fn shown_power(s: &Settings) -> Vec<Vec<&'static str>> {
    let pending = system::updates::update_pending();
    shown_power_plain(s)
        .into_iter()
        .map(|g| with_updates(g, pending))
        .collect()
}

fn shown_power_plain(s: &Settings) -> Vec<Vec<&'static str>> {
    let off = items::split(&s.start_power_hidden);
    let groups = items::ordered(&POWER_ITEMS, &s.start_power_order)
        .into_iter()
        .map(|g| {
            g.into_iter()
                .filter(|p| !off.contains(p))
                .collect::<Vec<_>>()
        });
    groups.filter(|g| !g.is_empty()).collect()
}

pub fn run_power(id: &str) {
    match id {
        UPDATE_SHUT_DOWN => system::updates::shut_down(false, true),
        UPDATE_RESTART => system::updates::shut_down(true, true),
        "Lock" => programs::run_hidden("rundll32.exe", "user32.dll,LockWorkStation"),
        "Sign out" => programs::run_hidden("shutdown.exe", "/l"),
        // straight to sleep, never to hibernation (the user, 2026-12-04)
        "Sleep" => system::power::sleep(),
        "Hibernate" => programs::run_hidden("shutdown.exe", "/h"),
        "Shut down" => programs::run_hidden("shutdown.exe", "/s /t 0"),
        "Restart" => programs::run_hidden("shutdown.exe", "/r /t 0"),
        _ => {}
    }
}

pub fn power_glyph(id: &str) -> char {
    match id {
        "Restart" | UPDATE_RESTART => '\u{E777}',
        "Sleep" => '\u{E708}',
        "Sign out" => '\u{F3B1}',
        "Lock" => '\u{E72E}',
        "Hibernate" => '\u{E823}',
        _ => '\u{E7E8}',
    }
}

/// The letter index: # and A to Z, then the letters of other alphabets that are there; with whether each is there.
fn index_letters(rows: &[Row]) -> Vec<(String, bool)> {
    let present: Vec<&str> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Letter(l) => Some(l.as_str()),
            _ => None,
        })
        .collect();
    let latin = std::iter::once("#".to_string()).chain(('A'..='Z').map(String::from));
    let mut letters: Vec<String> = latin.collect();
    let mut other: Vec<String> = present
        .iter()
        .filter(|l| !letters.iter().any(|k| k == *l))
        .map(|l| l.to_string())
        .collect();
    other.sort();
    letters.extend(other);
    letters
        .into_iter()
        .map(|l| {
            let on = present.contains(&l.as_str());
            (l, on)
        })
        .collect()
}

const INDEX_COLUMNS: usize = 5;

/// The timer of the pause in typing before files are looked for.
const FILES_TIMER: usize = 1;
/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 2;
/// A frame of the list gliding to where the wheel scrolled it.
const SCROLL_TIMER: usize = 3;
/// How quickly it glides: the rest of the way shrinks to a third in this time (ms).
const SCROLL_TAU_MS: f32 = 40.0;
/// The shortest time between two steps of the highlight under the mouse.
const FADE_STEP: Duration = Duration::from_millis(15);
const INDEX_CELL: (f32, f32) = (58.0, 50.0);
const INDEX_STYLE: Style = Style::new(Font::Semibold, 15.0, Align::Middle);

/// The buttons of the letter index, in the middle of the list.
fn index_places(list: Rect, count: usize) -> Vec<Rect> {
    let lines = count.div_ceil(INDEX_COLUMNS);
    let (w, h) = (
        INDEX_COLUMNS as f32 * INDEX_CELL.0,
        lines as f32 * INDEX_CELL.1,
    );
    let (x, y) = (
        list.x + (list.w - w) / 2.0,
        list.y + ((list.h - h) / 2.0).max(0.0),
    );
    (0..count)
        .map(|i| {
            let (col, line) = ((i % INDEX_COLUMNS) as f32, (i / INDEX_COLUMNS) as f32);
            Rect::new(
                x + col * INDEX_CELL.0 + 3.0,
                y + line * INDEX_CELL.1 + 3.0,
                52.0,
                44.0,
            )
        })
        .collect()
}

fn row_height(r: &Row) -> f32 {
    match r {
        Row::Tiles(_, h) => *h,
        Row::Item(_) => ITEM,
        Row::Letter(_) => LETTER,
        Row::Heading(_) => HEADING,
        Row::Note(_) => NOTE,
        Row::Small(_) => SMALL,
    }
}

/// What is under the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Row(usize),
    /// "View: Grid / List" in the heading of all apps (Modern).
    View,
    /// A tile in a row of tiles.
    Tile(usize, usize),
    /// A letter of the letter index.
    Index(usize),
    Switch,
    Field,
    User,
    Place(usize, usize),
    PowerMain,
    Lock,
    PowerMenu,
}

/// Where everything is, for the size of the window.
struct Frame {
    look: Look,
    width: f32,
    height: f32,
    /// The side column of the look with two columns.
    side: Option<Rect>,
    tile: TileSize,
    list: Rect,
    switch: Option<Rect>,
    field: Rect,
    user: Option<Rect>,
    /// The places: (group, item) and the place of each.
    places: Vec<((usize, usize), Rect)>,
    /// The lines between the groups.
    lines: Vec<Rect>,
    power: Vec<(Spot, Rect)>,
    /// Full screen: the card of an opened folder in the middle (the list is inside it).
    card: Option<Rect>,
    /// The cards behind the parts (two columns).
    cards: Vec<Rect>,
}

fn frame(s: &Settings, width: f32, height: f32, searching: bool) -> Frame {
    let look = Look::of(s.start_layout);
    let tile = tile_size(s, look, width);
    match look {
        Look::TwoColumns => columns_frame(s, height, searching, tile),
        _ => wide_frame(s, look, width, height, searching, tile),
    }
}

/// Modern and Full screen: the search at the top, the list under it, the user and power along the bottom.
fn wide_frame(
    s: &Settings,
    look: Look,
    width: f32,
    height: f32,
    searching: bool,
    tile: TileSize,
) -> Frame {
    let full = look == Look::FullScreen;
    let (margin, bottom_margin, size) = if full {
        (48.0, 24.0, 44.0)
    } else {
        (12.0, 12.0, 40.0)
    };
    let field = if full {
        Rect::new((width - 460.0) / 2.0, 48.0, 460.0, FIELD)
    } else {
        Rect::new(12.0, 12.0, width - 24.0, FIELD)
    };
    let bar = s.start_show_user || s.start_show_power;
    let bar_y = height - bottom_margin - size;
    let top = field.y + FIELD + if full { 24.0 } else { 10.0 };
    let bottom = if bar {
        bar_y - 10.0
    } else {
        height - bottom_margin
    };
    // full screen: the tiles in the middle, the results 640 wide
    let list_w = match (full, searching) {
        (false, _) => width - 40.0,
        (true, true) => 640.0f32.min(width - 2.0 * margin),
        (true, false) => tile.columns as f32 * tile.w + 8.0,
    };
    // Modern: the list on a card, as the calendar (the user, 2026-12-17); full screen: the tiles on the glass
    let mut cards = vec![];
    let list = if full {
        Rect::new((width - list_w) / 2.0, top, list_w, bottom - top)
    } else {
        let card = Rect::new(12.0, top, width - 24.0, bottom - top);
        cards.push(card);
        card.inset(6.0)
    };
    // the user and the power button on cards of their own
    let user = s.start_show_user.then(|| {
        let r = Rect::new(margin, bar_y, 240.0, size);
        cards.push(r);
        r
    });
    let power = if s.start_show_power {
        let r = Rect::new(width - margin - size, bar_y, size, size);
        vec![(Spot::PowerMenu, r)]
    } else {
        vec![]
    };
    Frame {
        look,
        width,
        height,
        side: None,
        tile,
        list,
        switch: None,
        field,
        user,
        places: vec![],
        lines: vec![],
        power,
        card: None,
        cards,
    }
}

/// Two columns, each one card, as the calendar (the user, 2026-12-17): the side card holds the user and the groups of
/// places (lines between them), the power buttons under it; the main card holds the apps and "All apps", the search
/// above it or under it (settings).
fn columns_frame(s: &Settings, height: f32, searching: bool, tile: TileSize) -> Frame {
    const M: f32 = 12.0;
    const G: f32 = 10.0;
    let side_w = s.classic_side_width.clamp(160, 320) as f32;
    let (side, main) = if s.classic_side_left {
        (
            Rect::new(M, M, side_w - M - G / 2.0, height - 2.0 * M),
            Rect::new(
                side_w + G / 2.0,
                M,
                WIDTH - side_w - M - G / 2.0,
                height - 2.0 * M,
            ),
        )
    } else {
        (
            Rect::new(
                WIDTH - side_w + G / 2.0,
                M,
                side_w - M - G / 2.0,
                height - 2.0 * M,
            ),
            Rect::new(M, M, WIDTH - side_w - M - G / 2.0, height - 2.0 * M),
        )
    };
    let mut cards = vec![];
    let mut lines = vec![];
    // the search on top or at the bottom, as chosen in the settings (the user, 2026-12-17)
    let (field, apps) = if s.start_search_position == 1 {
        (
            Rect::new(main.x, main.y + main.h - FIELD, main.w, FIELD),
            Rect::new(main.x, main.y, main.w, main.h - FIELD - G),
        )
    } else {
        (
            Rect::new(main.x, main.y, main.w, FIELD),
            Rect::new(main.x, main.y + FIELD + G, main.w, main.h - FIELD - G),
        )
    };
    cards.push(apps);
    let inner = apps.inset(6.0);
    let switch =
        (!searching).then(|| Rect::new(inner.x, inner.y + inner.h - SWITCH, inner.w, SWITCH));
    let list = match switch {
        Some(sw) => {
            lines.push(Rect::new(apps.x + 12.0, sw.y - 6.0, apps.w - 24.0, 1.0));
            Rect::new(inner.x, inner.y, inner.w, sw.y - 12.0 - inner.y)
        }
        None => inner,
    };

    let mut power = vec![];
    let items: Vec<&str> = if s.start_show_power {
        shown_power(s).concat()
    } else {
        vec![]
    };
    let power_y = side.y + side.h - POWER;
    if !items.is_empty() {
        let main_item = items.iter().any(|&p| p != "Lock");
        let lock = items.contains(&"Lock");
        let more = items.len() > usize::from(main_item) + usize::from(lock);
        let mut right = side.x + side.w;
        if more {
            right -= SMALL_POWER;
            power.push((
                Spot::PowerMenu,
                Rect::new(right, power_y, SMALL_POWER, POWER),
            ));
            right -= 6.0;
        }
        if lock {
            right -= SMALL_POWER;
            power.push((Spot::Lock, Rect::new(right, power_y, SMALL_POWER, POWER)));
            right -= 6.0;
        }
        if main_item {
            power.push((
                Spot::PowerMain,
                Rect::new(side.x, power_y, right - side.x, POWER),
            ));
        }
    }
    // the side card: down to the power buttons (or the bottom), as tall as the main card beside it
    let side_bottom = if power.is_empty() {
        side.y + side.h
    } else {
        power_y - G
    };
    let mut y = side.y + 6.0;
    let mut parts = 0;
    let user = s.start_show_user.then(|| {
        let r = Rect::new(side.x + 6.0, y, side.w - 12.0, 56.0);
        y += r.h;
        parts += 1;
        r
    });
    let mut places = vec![];
    for (g, group) in shown_places(s).iter().enumerate() {
        if group.is_empty() {
            continue;
        }
        if parts > 0 {
            lines.push(Rect::new(side.x + 12.0, y + 6.0, side.w - 24.0, 1.0));
            y += 13.0;
        }
        parts += 1;
        for i in 0..group.len() {
            places.push(((g, i), Rect::new(side.x + 6.0, y, side.w - 12.0, PLACE)));
            y += PLACE;
        }
    }
    if parts > 0 {
        cards.push(Rect::new(side.x, side.y, side.w, side_bottom - side.y));
    }
    Frame {
        look: Look::TwoColumns,
        width: WIDTH,
        height,
        side: Some(side),
        tile,
        list,
        switch,
        field,
        user,
        places,
        lines,
        card: None,
        power,
        cards,
    }
}

/// The main power item: shut down, else the first one that is not the lock.
fn main_power(s: &Settings) -> Option<&'static str> {
    let items = shown_power(s).concat();
    items
        .iter()
        .copied()
        .find(|&p| p == "Shut down")
        .or_else(|| items.iter().copied().find(|&p| p != "Lock"))
}

/// The full name of the account, else the login name.
fn user_name() -> String {
    use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
    let mut b = [0u16; 256];
    let mut size = b.len() as u32;
    // SAFETY: the buffer passes its length.
    let ok = unsafe {
        GetUserNameExW(
            NameDisplay,
            Some(windows::core::PWSTR(b.as_mut_ptr())),
            &mut size,
        )
    };
    if ok && size > 0 {
        return String::from_utf16_lossy(&b[..size as usize]);
    }
    std::env::var("USERNAME").unwrap_or_default()
}

/// The account picture of Windows: its files are in the registry under the SID of the user.
fn user_picture(px: u32) -> Option<Pixels> {
    let sid = system::account::sid()?;
    let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{sid}");
    ["Image192", "Image208", "Image240", "Image96", "Image448"]
        .iter()
        .filter_map(|v| system::account::machine_text(&key, v))
        .find(|p| std::path::Path::new(p).is_file())
        .and_then(|p| shell_photo(&p, px).ok())
}

/// Pins a program or app of Start to the dock, or takes it away.
type SetPin = dyn Fn(&str, bool);

/// The name and picture of the account.
type User = (String, Option<Rc<Pixels>>);

/// The pins of the dock, for the menu of an app in Start: whether a program or app is there, and pinning it or not.
pub struct TaskbarPins {
    pub has: Box<dyn Fn(&str) -> bool>,
    pub set: Box<SetPin>,
}

/// Loads the apps on a thread of its own, the window learns it by its waker.
type Loaded = Arc<Mutex<Option<(Vec<catalog::App>, Vec<catalog::Folder>)>>>;

pub struct Start {
    me: RefCell<Weak<Start>>,
    window: Rc<Window>,
    /// The side of its point it opens to (the side of the dock).
    side: std::cell::Cell<ui::anchor::Side>,
    menu: Rc<Menu>,
    /// Opens the page of Start in the settings.
    on_settings: RefCell<Option<Box<dyn Fn()>>>,
    /// Changes a setting of the dock (the view of all apps).
    on_change: RefCell<Option<SettingsChange>>,
    /// Asks for the own name of a pin.
    prompt: Rc<crate::prompt::Prompt>,
    model: RefCell<Model>,
    loaded: Loaded,
    /// When the list of the apps was read last, and whether it is being read now (`read_apps_again`).
    apps_read: Cell<Instant>,
    apps_reading: Arc<std::sync::atomic::AtomicBool>,
    settings: RefCell<Settings>,
    field: RefCell<TextField>,
    back: RefCell<Option<Layer>>,
    caret: RefCell<Option<Layer>>,
    height: Cell<f32>,
    width: Cell<f32>,
    /// The point it opens at, pixels of the screen.
    at: Cell<POINT>,
    /// Edit mode: a grip held.
    sizing: Cell<Option<grip::Sizing>>,
    scroll: Cell<f32>,
    /// The mouse selects text in the search field (pressed on it and held).
    field_drag: Cell<bool>,
    /// The last press on the search field: a second one soon after selects a word.
    field_down: Cell<Option<Instant>>,
    /// Where the list glides to after the wheel, and when the last frame of it was.
    scroll_to: Cell<Option<f32>>,
    scroll_at: Cell<Instant>,
    hot: Cell<Option<Spot>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<Spot>,
    /// When the window was drawn last: the highlight fades in steps of `FADE_STEP` (the whole window is drawn for each).
    drawn_at: Cell<Instant>,
    /// The chosen result for Enter.
    selected: Cell<Option<usize>>,
    icons: RefCell<HashMap<String, Option<Rc<Pixels>>>>,
    /// The icons not in `icons` yet are read on a thread.
    loader: icons::Loader,
    /// The rows made last and the text they were made for (`rows`).
    rows_made: RefCell<Option<(String, Rc<Vec<Row>>)>>,
    /// The letter index is shown instead of the list.
    letters: Cell<bool>,
    /// Where the pins are written: only into the test copy.
    save: Option<std::path::PathBuf>,
    taskbar: RefCell<Option<Rc<TaskbarPins>>>,
    /// The name and picture of the account, read once.
    user: RefCell<Option<User>>,
    /// The exchange rates are older than 12 hours (or missing): downloaded once when the conversions are on.
    rates_old: Cell<bool>,
    rates_came: Arc<Mutex<Option<logic::convert::Rates>>>,
    /// The recent files read on a thread (reading the folder took a moment on a slow notebook, at each opening) and
    /// whether it reads now.
    recent_came: RecentCame,
    recent_reading: Arc<std::sync::atomic::AtomicBool>,
    /// The number of the clipboard last seen (the history starts when it is switched on).
    clipboard_seen: Cell<Option<u32>>,
    /// The text whose files were asked for last, what the thread brings, who else shows the results.
    files_asked: RefCell<String>,
    files_came: FilesCame,
    on_files: RefCell<Option<Box<dyn Fn()>>>,
    /// Finds the settings of the dock and opens one found (the settings window is the dock's).
    dock_settings: RefCell<Option<DockSettings>>,
    /// A slider of a control in the results being dragged (its row), or a press on a control that is no click.
    quick_drag: Cell<Option<usize>>,
    quick_pressed: Cell<bool>,
}

/// A setting of the dock found: its title, its place ("Page › Section"), its key.
pub type Found = (String, String, String);

/// How Start finds the settings of the dock and opens one by its key.
#[allow(clippy::type_complexity)]
pub struct DockSettings {
    pub find: Box<dyn Fn(&str) -> Vec<Found>>,
    pub open: Box<dyn Fn(&str)>,
    /// The system controls the text finds.
    pub controls: Box<dyn Fn(&str) -> Vec<crate::quick_row::Found>>,
    /// Runs one; false when the search stays (a switch flipped, or waiting for a second Enter).
    pub run: Box<dyn Fn(&str) -> bool>,
    /// A press on the slider or a button of a choice of one.
    pub set: Box<dyn Fn(&str, crate::quick_row::Hit)>,
}

type SettingsChange = Box<dyn Fn(&dyn Fn(&mut Settings))>;

/// The style of the button "View: Grid / List".
const VIEW_STYLE: Style = Style::new(Font::Text, 12.0, Align::Middle);

/// The files found for each text asked (a search for an earlier text may come after the one for the last).
type FilesCame = Arc<Mutex<Vec<(String, Vec<shell::file_search::Found>)>>>;

/// The daily exchange rates of the European Central Bank, kept for the conversions.
const RATES_FILE: &str = "exchange-rates.xml";
const RATES_URL: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";

impl Start {
    /// The side of its point it opens to: away from the dock.
    pub fn set_side(&self, side: ui::anchor::Side) {
        self.side.set(side);
    }

    /// `folder` holds `startpins.json` and `app-usage.json`.
    pub fn new(
        ui: &Rc<Ui>,
        folder: &std::path::Path,
        save: Option<&std::path::Path>,
    ) -> Result<Rc<Start>> {
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
        let pins = config::tray::read(&read("startpins.json")).unwrap_or_default();
        let own = model::read_own(&read("startpins-own.json"));
        let usage: HashMap<String, u32> =
            serde_json::from_str(read("app-usage.json").trim_start_matches('\u{feff}'))
                .unwrap_or_default();
        let (decimal, group) = system::locale::number_signs();
        // the rates: the test copy first (written there), then the folder of the settings
        let rates_path = save
            .map(|s| s.join(RATES_FILE))
            .filter(|p| p.exists())
            .unwrap_or_else(|| folder.join(RATES_FILE));
        let rates = std::fs::read_to_string(&rates_path)
            .ok()
            .and_then(|xml| logic::convert::read_rates(&xml));
        let age = std::fs::metadata(&rates_path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok());
        let rates_old = age.is_none_or(|a| a > std::time::Duration::from_secs(12 * 3600));
        let window = Window::new(ui, "Start", WindowKind::Popup)?;
        let loaded: Loaded = Arc::default();
        let loader = icons::Loader::new(window.waker());
        let (into, waker) = (loaded.clone(), window.waker());
        std::thread::spawn(move || {
            let all = catalog::load();
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(all);
            waker.wake();
        });
        let start = Rc::new(Start {
            me: RefCell::default(),
            window,
            side: Default::default(),
            menu: Menu::new(ui)?,
            on_settings: RefCell::default(),
            on_change: RefCell::default(),
            prompt: crate::prompt::Prompt::new(ui)?,
            model: RefCell::new(Model {
                pins,
                usage,
                numbers: Some(logic::number::Numbers { decimal, group }),
                own,
                rates,
                ..Model::default()
            }),
            loaded,
            apps_read: Cell::new(Instant::now()),
            apps_reading: Arc::default(),
            settings: RefCell::default(),
            field: RefCell::default(),
            back: RefCell::default(),
            caret: RefCell::default(),
            height: Cell::new(580.0),
            width: Cell::new(WIDTH),
            at: Cell::default(),
            sizing: Cell::default(),
            scroll: Cell::default(),
            field_drag: Cell::default(),
            field_down: Cell::default(),
            scroll_to: Cell::default(),
            scroll_at: Cell::new(Instant::now()),
            hot: Cell::default(),
            fade: Fade::default(),
            drawn_at: Cell::new(Instant::now()),
            selected: Cell::default(),
            icons: RefCell::default(),
            loader,
            rows_made: RefCell::default(),
            letters: Cell::default(),
            user: RefCell::default(),
            save: save.map(std::path::Path::to_path_buf),
            taskbar: RefCell::default(),
            rates_old: Cell::new(rates_old),
            rates_came: Arc::default(),
            recent_came: Arc::default(),
            recent_reading: Arc::default(),
            clipboard_seen: Cell::default(),
            files_asked: RefCell::default(),
            files_came: Arc::default(),
            on_files: RefCell::default(),
            dock_settings: RefCell::default(),
            quick_drag: Cell::default(),
            quick_pressed: Cell::default(),
        });
        *start.me.borrow_mut() = Rc::downgrade(&start);
        let weak: Weak<Start> = Rc::downgrade(&start);
        start.window.set_handler(weak);
        Ok(start)
    }

    pub fn shown(&self) -> bool {
        self.window.visible()
    }

    pub fn set_taskbar(&self, pins: TaskbarPins) {
        *self.taskbar.borrow_mut() = Some(Rc::new(pins));
    }

    /// A file or folder pinned to Start from outside (the "Pin to Start" of Explorer).
    pub fn pin_path(&self, path: &str) {
        self.pin(path, true);
    }

    /// Pinned or not, written into `startpins.json` of the test copy.
    fn pin(&self, key: &str, on: bool) {
        let mut m = self.model_mut();
        if on {
            if !m.is_pinned(key) {
                m.pins.push(key.to_string());
            }
        } else {
            m.unpin(key);
        }
        drop(m);
        self.save_pins();
        // a group of one app is gone with the unpinned one
        self.save_own();
    }

    /// The keys of all pinned apps, also those in groups (for `programs::gone`).
    pub fn pin_keys(&self) -> Vec<String> {
        self.model.borrow().pin_keys()
    }

    /// Pins of apps that were uninstalled (or whose shortcut leads nowhere) go; not while Start is open. True when
    /// some went.
    pub fn remove_gone(&self, gone: &std::collections::HashSet<String>) -> bool {
        if self.shown() {
            return false;
        }
        let keys: Vec<String> = self
            .pin_keys()
            .into_iter()
            .filter(|k| gone.contains(&k.to_lowercase()))
            .collect();
        if keys.is_empty() {
            return false;
        }
        let mut m = self.model_mut();
        for k in &keys {
            crate::diag::write("Start", &format!("pin {k} leads nowhere: removed"));
            m.unpin(k);
        }
        drop(m);
        self.save_pins();
        self.save_own();
        true
    }

    /// `startpins.json` of the test copy.
    fn save_pins(&self) {
        if let Some(folder) = &self.save {
            let text = config::tray::write(&self.model.borrow().pins);
            if let Err(e) = std::fs::write(folder.join("startpins.json"), text) {
                crate::diag::error("startpins.json", &e.to_string());
            }
        }
    }

    /// The settings for the search (also of the quick search); old exchange rates are downloaded once.
    pub fn use_settings(&self, settings: &Settings) {
        *self.settings.borrow_mut() = settings.clone();
        self.model_mut().find = model::Finding::of(settings);
        if settings.search_conversions && self.rates_old.replace(false) {
            let (into, waker) = (self.rates_came.clone(), self.window.waker());
            let save = self.save.clone();
            std::thread::spawn(move || {
                let Ok(xml) = system::web::get_text(RATES_URL) else {
                    return;
                };
                let Some(rates) = logic::convert::read_rates(&xml) else {
                    return;
                };
                // kept only in the test copy
                if let Some(save) = save {
                    let _ = std::fs::write(save.join(RATES_FILE), &xml);
                }
                *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(rates);
                waker.wake();
            });
        }
    }

    /// Every second while `SearchClipboard` is on: a new text of the clipboard goes first into the history (30 at most,
    /// only in memory); off, the history is forgotten.
    pub fn watch_clipboard(&self, on: bool) {
        if !on {
            if self.clipboard_seen.take().is_some() {
                self.model_mut().clipboard.clear();
            }
            return;
        }
        let now = ui::clipboard_number();
        if self
            .clipboard_seen
            .replace(Some(now))
            .is_none_or(|seen| seen == now)
        {
            return;
        }
        // another app may have the clipboard open just now: nothing then
        let Some(text) = ui::clipboard_text(self.window.hwnd()) else {
            return;
        };
        let mut m = self.model_mut();
        m.clipboard.retain(|t| *t != text);
        m.clipboard.insert(0, text);
        m.clipboard.truncate(30);
    }

    /// Over the point of the screen (pixels), as a fresh Start: pinned apps, empty search.
    pub fn toggle(&self, at: POINT, settings: &Settings) -> Result<()> {
        if self.window.visible() {
            self.window.hide();
            return Ok(());
        }
        self.use_settings(settings);
        self.fresh();
        // the files read last time show at once; the new ones come a moment later
        self.read_recent(settings);
        self.take_loaded();
        self.read_apps_again();
        crate::diag::timed("Start", "drawing Start", 30, || self.place(at))?;
        // the whole window with its glass, frame and shadow, from further than the flyouts, as Start of Windows 11
        let from = self.side.get().come_from(40.0 * self.window.scale());
        let ui = self.window.ui();
        self.window
            .show_coming((from.X, from.Y), 260.0 * ui.speed(), false);
        self.window.activate();
        Ok(())
    }

    /// Drawn once in advance while hidden (after the dock started): the icons of the apps are read then, so the first
    /// opening of Start is as quick as the next ones. False while the list of the apps is not read yet.
    pub fn warm(&self, at: POINT, settings: &Settings) -> bool {
        if self.window.visible() {
            return true;
        }
        self.take_loaded();
        if !self.model.borrow().loaded {
            return false;
        }
        // the settings without `use_settings`: nothing is asked from the web before Start opens
        *self.settings.borrow_mut() = settings.clone();
        self.model_mut().find = model::Finding::of(settings);
        self.fresh();
        self.read_recent(settings);
        if let Err(e) =
            crate::diag::timed("Start", "drawing Start in advance", 0, || self.place(at))
        {
            crate::diag::write("Start", &format!("drawing in advance failed: {e}"));
        }
        true
    }

    /// A fresh Start: pinned apps, empty search, nothing selected.
    fn fresh(&self) {
        self.field.borrow_mut().clear();
        {
            let mut m = self.model_mut();
            m.page = Page::Pinned;
            m.open.clear();
            m.folder = None;
        }
        self.set_scroll(0.0);
        self.selected.set(None);
        self.hot.set(None);
        self.fade.set_speed(self.window.ui().speed());
        self.fade.reset(None);
        self.letters.set(false);
    }

    /// The size from the settings, the window over the point, fresh layers.
    fn place(&self, at: POINT) -> Result<()> {
        self.at.set(at);
        let settings = &self.settings.borrow().clone();
        let (work, scale) = monitor_work_area(Some(at));
        let (screen, _) = monitor_bounds(Some(at));
        let full = Look::of(settings.start_layout) == Look::FullScreen;
        let room = (work.bottom - work.top) as f32 / scale - 110.0;
        let (width, height) = if full {
            let size = |a: i32, b: i32| (b - a) as f32 / scale;
            (
                size(screen.left, screen.right),
                size(screen.top, screen.bottom),
            )
        } else {
            let height = (settings.start_height as f32).min(room).max(400.0);
            (start_width(settings), height)
        };
        self.height.set(height);
        self.width.set(width);
        self.apply_look();
        let (w, h) = (
            (width * scale).round() as i32,
            (height * scale).round() as i32,
        );
        let side = self.side.get();
        let away = (2.0 * scale) as i32;
        let at = match side {
            ui::anchor::Side::Above => POINT {
                x: at.x,
                y: at.y - away,
            },
            ui::anchor::Side::Below => POINT {
                x: at.x,
                y: at.y + away,
            },
            ui::anchor::Side::Right => POINT {
                x: at.x + away,
                y: at.y,
            },
            ui::anchor::Side::Left => POINT {
                x: at.x - away,
                y: at.y,
            },
        };
        // the whole monitor without rounded corners and a line, else a popup at the dock
        self.window.set_frame(if full { 0 } else { 2 }, !full);
        if full {
            self.window.place(screen);
        } else {
            self.window.place(side.rect(at, w, h, work, 0));
        }
        let ui = self.window.ui();
        self.window.clear()?;
        let back = Layer::new(ui, width, height, scale)?;
        let caret = Layer::new(ui, 1.0, 18.0, scale)?;
        self.window.add(&back.visual()?)?;
        self.window.add(&caret.visual()?)?;
        *self.back.borrow_mut() = Some(back);
        *self.caret.borrow_mut() = Some(caret);
        self.redraw()
    }

    /// A picture of a page without showing the window, for comparing.
    #[cfg(test)]
    pub fn picture(
        &self,
        settings: &Settings,
        all: bool,
        query: &str,
        c: &Palette,
        back: Color,
    ) -> Result<Pixels> {
        *self.settings.borrow_mut() = settings.clone();
        self.model_mut().find = model::Finding::of(settings);
        let (apps, folders) = catalog::load();
        {
            let mut m = self.model_mut();
            (m.apps, m.folders, m.loaded) = (apps, folders, true);
            m.page = if all { Page::All } else { Page::Pinned };
        }
        let full = Look::of(settings.start_layout) == Look::FullScreen;
        let (width, height) = if full {
            (1280.0, 800.0)
        } else {
            (start_width(settings), settings.start_height as f32)
        };
        self.width.set(width);
        self.height.set(height);
        self.apply_look();
        self.read_recent_now(settings);
        // the Recent folder may be empty here
        let mut m = self.model_mut();
        if settings.start_show_recent && m.recent.is_empty() {
            let file = |n: &str, at: &str| (n.to_string(), n.to_string(), at.to_string());
            m.recent = vec![
                file("Zpráva.docx", "5. 12. 2026 14:05"),
                file("Plán.xlsx", "4. 12. 2026 9:12"),
            ];
        }
        drop(m);
        self.field.borrow_mut().clear();
        // \u{1}: the letter index
        let letters = query == "\u{1}";
        if !letters {
            self.field.borrow_mut().insert(query);
        }
        self.selected.set(None);
        self.typed();
        self.letters.set(letters);
        self.hot.set(Some(Spot::Row(1)));
        self.fade.reset(self.hot.get());
        let gfx = self.window.ui().gfx();
        let (f, rows) = (self.frame(), self.rows());
        gfx.off_screen(f.width, f.height, 1.5, back, |p| {
            self.paint(p, &f, &rows, 42, c)
        })
    }

    /// The quick search shows the results too: told when the files came.
    pub fn set_on_files(&self, f: impl Fn() + 'static) {
        *self.on_files.borrow_mut() = Some(Box::new(f));
    }

    pub fn set_dock_settings(&self, d: DockSettings) {
        *self.dock_settings.borrow_mut() = Some(d);
    }

    /// Runs a system control found by the search; false when the search stays open.
    pub fn run_control(&self, id: &str) -> bool {
        let done = self
            .dock_settings
            .borrow()
            .as_ref()
            .is_none_or(|d| (d.run)(id));
        // its state (on / off) changed
        self.model_mut().controls.0.clear();
        done
    }

    /// A press on the slider or a choice of a control: the system gets it (the brightness only when the slider is let
    /// go: every display takes a moment), the row shows it at once.
    pub fn set_control(&self, id: &str, hit: crate::quick_row::Hit, done: bool) {
        if let Some(f) = self
            .model
            .borrow_mut()
            .controls
            .1
            .iter_mut()
            .find(|f| f.id == id)
        {
            crate::quick_row::apply(&mut f.widget, hit);
        }
        if (id != "brightness" || done)
            && let Some(d) = &*self.dock_settings.borrow()
        {
            (d.set)(id, hit);
        }
    }

    /// The place of the slider or choice of the control in a row of the results, and the control.
    fn control_at(&self, i: usize) -> Option<(Rect, String, crate::quick_row::Widget)> {
        let f = self.frame();
        let rows = self.rows();
        let Some(Row::Item(item)) = rows.get(i) else {
            return None;
        };
        let What::Control(_, widget) = &item.what else {
            return None;
        };
        let top = f.list.y - self.scroll.get() + rows[..i].iter().map(row_height).sum::<f32>();
        let b = Rect::new(f.list.x, top, f.list.w, row_height(&rows[i]));
        let text_x = b.x + 8.0 + ICON + 11.0;
        let need = self.window.ui().gfx().measure(&item.name, NAME);
        let (area, _) = crate::quick_row::place(widget, b, text_x, need);
        Some((area?, item.key.clone(), widget.clone()))
    }

    /// A press on a row of the results: true when it landed on a slider or a choice (no click then).
    fn press_control(&self, i: usize, x: f32, y: f32, dragging: bool) -> bool {
        let Some((area, id, widget)) = self.control_at(i) else {
            return false;
        };
        // a dragged slider follows the pointer anywhere above or below its row
        let y = if dragging { area.y + area.h / 2.0 } else { y };
        let Some(hit) = crate::quick_row::hit(&widget, area, x, y) else {
            return false;
        };
        if matches!(hit, crate::quick_row::Hit::Slider(_)) && !dragging {
            self.quick_drag.set(Some(i));
            self.window.capture();
        }
        self.set_control(&id, hit, false);
        true
    }

    /// The slider let go: its last value, also for the brightness.
    fn release_control(&self) {
        let Some(i) = self.quick_drag.take() else {
            return;
        };
        self.window.release_capture();
        if let Some((_, id, crate::quick_row::Widget::Slider(level))) = self.control_at(i) {
            self.set_control(&id, crate::quick_row::Hit::Slider(level), true);
        }
    }

    /// The system controls of the text, read again (their state changes).
    fn ask_controls(&self, query: &str) {
        let query = query.trim();
        let found = self
            .dock_settings
            .borrow()
            .as_ref()
            .map_or(vec![], |d| (d.controls)(query));
        self.model_mut().controls = (query.to_string(), found);
    }

    /// Opens a setting of the dock found by the search.
    pub fn open_dock_setting(&self, key: &str) {
        if let Some(d) = &*self.dock_settings.borrow() {
            (d.open)(key);
        }
    }

    /// Files and folders of the index for the text, from a thread (once for each text); the settings of the dock at
    /// once.
    fn ask_files(&self, query: &str) {
        let query = query.trim();
        if self.model.borrow().controls.0 != query {
            self.ask_controls(query);
        }
        let dock = self.model.borrow().find.dock && self.model.borrow().dock.0 != query;
        if dock && let Some(d) = &*self.dock_settings.borrow() {
            let found = (d.find)(query);
            self.model_mut().dock = (query.to_string(), found);
        }
        if !self.model.borrow().find.files
            || query.chars().count() < 2
            || *self.files_asked.borrow() == query
        {
            return;
        }
        // after a short pause in typing: a search for each letter made the last one wait for the others
        *self.files_asked.borrow_mut() = query.to_string();
        self.window.timer(FILES_TIMER, 220);
    }

    /// The pause in typing is over: the index is asked for the text typed last.
    fn find_files(&self) {
        self.window.stop_timer(FILES_TIMER);
        let text = self.files_asked.borrow().clone();
        if text.is_empty() {
            return;
        }
        let (into, waker) = (self.files_came.clone(), self.window.waker());
        std::thread::spawn(move || {
            let found = shell::file_search::find(&text, 8);
            into.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((text, found));
            waker.wake();
        });
    }

    /// The files came: kept when they are for the text asked last.
    fn take_files(&self) -> bool {
        let came = std::mem::take(
            &mut *self
                .files_came
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        // only those for the text asked last; the others are late
        let asked = self.files_asked.borrow().clone();
        let Some((text, found)) = came.into_iter().rev().find(|(t, _)| *t == asked) else {
            return false;
        };
        self.model_mut().files = (text, found);
        if let Some(f) = &*self.on_files.borrow() {
            f();
        }
        true
    }

    /// The results of the search of Start, for the quick search.
    pub fn search(&self, query: &str) -> Vec<Row> {
        self.take_loaded();
        self.ask_files(query);
        self.model.borrow().rows(query)
    }

    pub fn icon_of(&self, key: &str, px: u32) -> Option<Rc<Pixels>> {
        self.icon(key, px)
    }

    /// The recent files of Windows, read each time Start opens (a few files only).
    /// The recent files read again on a thread; they come with `take_loaded`.
    fn read_recent(&self, s: &Settings) {
        use std::sync::atomic::Ordering;
        if !s.start_show_recent {
            self.model_mut().recent.clear();
            return;
        }
        if self.recent_reading.swap(true, Ordering::AcqRel) {
            return;
        }
        let (into, reading, waker) = (
            self.recent_came.clone(),
            self.recent_reading.clone(),
            self.window.waker(),
        );
        let started = std::thread::Builder::new()
            .name("recent files".into())
            .spawn(move || {
                let recent =
                    crate::diag::timed("Start", "reading the recent files", 30, recent_files);
                *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(recent);
                reading.store(false, Ordering::Release);
                waker.wake();
            });
        if started.is_err() {
            self.recent_reading.store(false, Ordering::Release);
        }
    }

    #[cfg(test)]
    fn read_recent_now(&self, s: &Settings) {
        self.model_mut().recent = if s.start_show_recent {
            recent_files()
        } else {
            vec![]
        };
    }

    /// The list of the apps read again on a thread when Start opens (at most every 20 s): apps installed or
    /// uninstalled since come and go (the user, 2026-12-14: Apple Devices stayed after it was uninstalled). It comes
    /// with `take_loaded`; the list known until then shows meanwhile.
    fn read_apps_again(&self) {
        use std::sync::atomic::Ordering;
        if self.apps_read.get().elapsed() < Duration::from_secs(20)
            || self.apps_reading.swap(true, Ordering::AcqRel)
        {
            return;
        }
        self.apps_read.set(Instant::now());
        let (into, waker, reading) = (
            self.loaded.clone(),
            self.window.waker(),
            self.apps_reading.clone(),
        );
        std::thread::spawn(move || {
            let all = catalog::load();
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(all);
            reading.store(false, Ordering::Release);
            waker.wake();
        });
    }

    fn take_loaded(&self) {
        let all = self
            .loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        // read again and the same: nothing to change
        let same = all.as_ref().is_some_and(|(apps, folders)| {
            let m = self.model.borrow();
            m.loaded && m.apps == *apps && m.folders == *folders
        });
        if let Some((apps, folders)) = all.filter(|_| !same) {
            let mut m = self.model_mut();
            m.apps = apps;
            m.folders = folders;
            m.loaded = true;
            if m.repair_stale(|k| shell::programs::name(k).is_some()) {
                drop(m);
                self.save_pins();
            }
        }
        let rates = self
            .rates_came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if rates.is_some() {
            self.model_mut().rates = rates;
        }
        let recent = self
            .recent_came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(recent) = recent
            && self.settings.borrow().start_show_recent
        {
            self.model_mut().recent = recent;
        }
    }

    fn frame(&self) -> Frame {
        let searching = !self.field.borrow().text().trim().is_empty();
        let mut f = frame(
            &self.settings.borrow(),
            self.width.get(),
            self.height.get(),
            searching,
        );
        let folder = self.model.borrow().folder.is_some();
        if f.look == Look::FullScreen && folder && !searching {
            // as wide as its tiles, as tall as it needs (at most 640 with its margins), in the middle
            let rows = self.rows();
            let columns = rows
                .iter()
                .filter_map(|r| match r {
                    Row::Tiles(items, _) => Some(items.len()),
                    _ => None,
                })
                .max()
                .unwrap_or(1);
            let content: f32 = rows.iter().map(row_height).sum();
            let w = columns as f32 * f.tile.w + 8.0;
            let h = content.min(640.0 - 48.0).min(f.list.h);
            let (x, y) = ((f.width - w) / 2.0, (f.height - h) / 2.0);
            f.list = Rect::new(x, y, w, h);
            f.card = Some(Rect::new(x - 24.0, y - 24.0, w + 48.0, h + 48.0));
        }
        f
    }

    /// The model learns the look of the settings and the size of the tiles at this width.
    fn apply_look(&self) {
        let s = self.settings.borrow();
        let look = Look::of(s.start_layout);
        let tile = tile_size(&s, look, self.width.get());
        let mut m = self.model_mut();
        (m.look, m.columns, m.tile, m.apps_grid) = (look, tile.columns, tile.h, s.start_apps_grid);
    }

    /// The item of a tile.
    fn tile_item(&self, row: usize, tile: usize) -> Option<Item> {
        match self.rows().get(row) {
            Some(Row::Tiles(items, _)) => items.get(tile).cloned(),
            _ => None,
        }
    }

    /// The rows for the text in the field, made again only after a change of the model or of the text: they are
    /// asked for with each drawing, each turn of the wheel and each move of the mouse (all apps of a work laptop took
    /// up to 1 s for one turn of the wheel, 2026-12-14).
    fn rows(&self) -> Rc<Vec<Row>> {
        let field = self.field.borrow();
        let text = field.text();
        if let Some((made_for, rows)) = &*self.rows_made.borrow()
            && made_for == text
        {
            return rows.clone();
        }
        let rows = Rc::new(self.model.borrow().rows(text));
        *self.rows_made.borrow_mut() = Some((text.to_string(), rows.clone()));
        rows
    }

    /// The model to change: the rows are made again.
    fn model_mut(&self) -> std::cell::RefMut<'_, Model> {
        self.rows_made.borrow_mut().take();
        self.model.borrow_mut()
    }

    /// The icon from the cache; one not read yet is asked for on the thread and comes with a wake (None till then).
    fn icon(&self, key: &str, px: u32) -> Option<Rc<Pixels>> {
        // by size too: the tiles have bigger icons than the rows
        let id = format!("{px}|{key}");
        if let Some(found) = self.icons.borrow().get(&id) {
            return found.clone();
        }
        self.loader.ask(&id, key, px);
        None
    }

    /// The icons read on the thread go into the cache; true when some came.
    fn take_icons(&self) -> bool {
        let came = self.loader.take();
        let some = !came.is_empty();
        let mut icons = self.icons.borrow_mut();
        for (id, pixels) in came {
            icons.insert(id, pixels.map(Rc::new));
        }
        some
    }

    fn redraw(&self) -> Result<()> {
        let back = self.back.borrow();
        let Some(back) = back.as_ref() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let (c, f) = (ui.palette(), self.frame());
        let rows = self.rows();
        let px = (ICON * self.window.scale()).round() as u32;
        self.fade.follow(self.hot.get());
        self.drawn_at.set(Instant::now());
        back.draw(ui, |p| {
            self.paint(p, &f, &rows, px, &c);
            self.paint_grips(p, c.accent);
        })?;
        // the highlight still changing: drawn again in a moment
        if self.fade.running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        let caret = self.caret.borrow();
        if let Some(caret) = caret.as_ref() {
            let line = Rect::new(0.0, 0.0, 1.0, 18.0);
            caret.draw(ui, |p| p.fill(line, 0.0, c.text))?;
            let text = field_text(f.field);
            let x = text.x + self.field.borrow().caret_x(ui.gfx()).min(text.w);
            let y = text.y + (text.h - 18.0) / 2.0;
            caret.place(x, y)?;
            self.window.caret(x, y);
            motion::blink(&caret.visual()?)?;
        }
        Ok(())
    }

    fn paint(&self, p: &Painter, f: &Frame, rows: &[Row], px: u32, c: &Palette) {
        // full screen is always dark: the apps stand out best on it
        let dark = Palette::new(false, c.accent);
        let c = if f.look == Look::FullScreen { &dark } else { c };
        let s = self.settings.borrow();
        let hot = self.fade.hover();
        let lit = |spot: Spot, r: Rect, fill: Option<Color>| {
            if let Some(fill) = fill {
                p.fill(r, CONTROL_RADIUS, fill);
            }
            hot.fill(p, spot, r, CONTROL_RADIUS, c.hover);
        };
        // a dark veil over the glass of the full screen
        if f.look == Look::FullScreen {
            let all = Rect::new(0.0, 0.0, f.width, f.height);
            p.fill(all, 0.0, Color(0x8C14_1418));
        }
        for card in &f.cards {
            p.fill(*card, CARD_RADIUS, card_fill(c));
            p.outline(*card, CARD_RADIUS, card_stroke(c));
        }
        // the side column
        if let Some(side) = f.side.filter(|_| f.cards.is_empty()) {
            p.fill(side, 0.0, side_fill(c));
            let edge = if s.classic_side_left {
                side.x + side.w - 1.0
            } else {
                side.x
            };
            p.fill(Rect::new(edge, 0.0, 1.0, f.height), 0.0, c.divider);
        }
        if let Some(r) = f.user {
            // a card of its own (the bottom of Modern and full screen) or a row on a card
            let radius = if f.cards.contains(&r) {
                CARD_RADIUS
            } else {
                CONTROL_RADIUS
            };
            hot.fill(p, Spot::User, r, radius, c.hover);
            // 40 in the side column, 32 and 36 at the bottom of the other looks
            let d = if r.h >= 56.0 { 40.0 } else { r.h - 8.0 };
            let circle = Rect::new(r.x + 8.0, r.y + (r.h - d) / 2.0, d, d);
            let mut user = self.user.borrow_mut();
            let (name, picture) = user.get_or_insert_with(|| {
                let px = (40.0 * p.scale).round() as u32;
                (user_name(), user_picture(px.max(96)).map(Rc::new))
            });
            match picture {
                Some(picture) => p.picture_round(picture, circle, d / 2.0),
                None => {
                    p.fill(circle, d / 2.0, c.control);
                    p.glyph('\u{E77B}', circle, d * 0.45, c.text);
                }
            }
            let at = Rect::new(circle.x + d + 11.0, r.y, r.w - d - 27.0, r.h);
            // a long name goes on two lines (cut with "…" after them), in the middle of the row (the user, 2026-12-09)
            let line = p.gfx.wrapped_height("A", USER_STYLE, at.w);
            let h = p.gfx.wrapped_height(name, USER_STYLE, at.w);
            if h <= line {
                p.text(name, at, USER_STYLE, c.text);
            } else {
                let h = h.min(line * 2.0).min(r.h);
                let lines = Rect::new(at.x, r.y + (r.h - h) / 2.0, at.w, h);
                p.text_wrapped_cut(name, lines, USER_STYLE, c.text);
            }
        }
        for line in &f.lines {
            p.fill(*line, 0.0, c.divider);
        }
        let groups = shown_places(&s);
        for &((g, i), r) in &f.places {
            let place = groups[g][i];
            lit(Spot::Place(g, i), r, None);
            p.glyph(
                place.glyph,
                Rect::new(r.x + 10.0, r.y, 22.0, r.h),
                15.0,
                c.text2,
            );
            p.text(
                t(place.id),
                Rect::new(r.x + 42.0, r.y, r.w - 52.0, r.h),
                NAME,
                c.text,
            );
        }
        // the power button of the other looks: a plain button with the sign of power
        let wide = f.side.is_none();
        for &(spot, r) in &f.power {
            p.fill(r, CARD_RADIUS, card_fill(c));
            p.outline(r, CARD_RADIUS, card_stroke(c));
            hot.fill(p, spot, r, CARD_RADIUS, c.hover);
            if wide {
                p.glyph('\u{E7E8}', r, 18.0, c.text);
                continue;
            }
            match spot {
                Spot::PowerMain => {
                    let id = main_power(&s).unwrap_or("Shut down");
                    p.glyph(
                        power_glyph(id),
                        Rect::new(r.x + 9.0, r.y, 16.0, r.h),
                        15.0,
                        c.text,
                    );
                    p.text(
                        t(id),
                        Rect::new(r.x + 32.0, r.y, r.w - 34.0, r.h),
                        NAME,
                        c.text,
                    );
                }
                Spot::Lock => p.glyph('\u{E72E}', r, 15.0, c.text),
                _ => p.glyph('\u{E70D}', r, 10.0, c.text),
            }
        }
        // the list, or the letter index in its place
        if self.letters.get() {
            let letters = index_letters(rows);
            let places = index_places(f.list, letters.len());
            for (i, ((l, on), r)) in letters.iter().zip(places).enumerate() {
                if *on {
                    hot.fill(p, Spot::Index(i), r, CONTROL_RADIUS, c.hover);
                }
                let ink = if *on { c.text } else { c.text.with_alpha(77) };
                p.text(l, r, INDEX_STYLE, ink);
            }
        } else {
            if let Some(card) = f.card {
                // the apps stay behind the card, quieter and without the mouse
                let home = self.model.borrow().home_rows();
                let base = frame(&s, f.width, f.height, false);
                p.clip(base.list, |p| {
                    let mut y = base.list.y;
                    for (i, row) in home.iter().enumerate() {
                        let h = row_height(row);
                        if y > base.list.y + base.list.h {
                            break;
                        }
                        let r = Rect::new(base.list.x, y, base.list.w, h);
                        self.paint_row(p, row, r, (Spot::Row(usize::MAX - i), base.tile), px, c);
                        y += h;
                    }
                });
                p.fill(
                    Rect::new(0.0, 0.0, f.width, f.height),
                    0.0,
                    Color(0x5A00_0000),
                );
                p.fill(card, CARD_RADIUS, Color(0xE62A_2A30));
                p.outline(card, CARD_RADIUS, c.divider);
            }
            self.paint_list(p, f, rows, px, c);
        }
        self.paint_field(p, f, c);
    }

    fn paint_list(&self, p: &Painter, f: &Frame, rows: &[Row], px: u32, c: &Palette) {
        p.clip(f.list, |p| {
            let mut y = f.list.y - self.scroll.get();
            for (i, row) in rows.iter().enumerate() {
                let h = row_height(row);
                if y + h >= f.list.y && y <= f.list.y + f.list.h {
                    let r = Rect::new(f.list.x, y, f.list.w, h);
                    self.paint_row(p, row, r, (Spot::Row(i), f.tile), px, c);
                }
                y += h;
            }
        });
    }

    fn paint_field(&self, p: &Painter, f: &Frame, c: &Palette) {
        let hot = self.fade.hover();
        if let Some(r) = f.switch {
            if f.cards.is_empty() {
                p.fill(Rect::new(r.x, r.y - 7.0, r.w, 1.0), 0.0, c.divider);
            }
            let all = self.model.borrow().page == Page::All;
            let (text, glyph) = if all {
                ("Back", '\u{E76B}')
            } else {
                ("All apps", '\u{E76C}')
            };
            let text_x = if all { r.x + 32.0 } else { r.x + 10.0 };
            p.text(
                t(text),
                Rect::new(text_x, r.y, r.w - 40.0, r.h),
                SWITCH_STYLE,
                c.text,
            );
            hot.fill(p, Spot::Switch, r, CONTROL_RADIUS, c.hover);
            let glyph_x = if all { r.x + 10.0 } else { r.x + r.w - 20.0 };
            p.glyph(glyph, Rect::new(glyph_x, r.y, 10.0, r.h), 10.0, c.text);
        }
        let field = f.field;
        p.fill(field, CONTROL_RADIUS, c.control);
        p.outline(field, CONTROL_RADIUS, c.control_stroke);
        // as in Windows: only while the field has the keyboard
        if self.window.active() {
            ui::field_line(p, field, c);
        }
        p.glyph(
            '\u{E721}',
            Rect::new(field.x + 8.0, field.y, 18.0, field.h),
            13.0,
            c.text2,
        );
        self.field
            .borrow()
            .paint(p, field_text(field), t("Search"), c);
    }

    /// A group of pins as a tile: the icons of its first four apps on a square, like a folder of a phone.
    fn paint_group(&self, p: &Painter, key: &str, r: Rect, c: &Palette) {
        p.fill(r, ITEM_RADIUS, c.control);
        let keys: Vec<String> = {
            let m = self.model.borrow();
            let items = m.own(key).map(|o| o.items.clone()).unwrap_or_default();
            items
                .iter()
                .take(4)
                .map(|k| m.icon_key(k).to_string())
                .collect()
        };
        let half = r.w / 2.0;
        let px = ((half - 8.0) * p.scale).round().max(16.0) as u32;
        for (n, k) in keys.iter().enumerate() {
            let (col, row) = ((n % 2) as f32, (n / 2) as f32);
            let cell = Rect::new(r.x + col * half, r.y + row * half, half, half).inset(4.0);
            if let Some(pixels) = self.icon(k, px) {
                p.picture(&pixels, cell);
            }
        }
    }

    /// The icon of an item: its sign, a group, the icon of the app (`px` pixels) or a sign in its place.
    fn paint_icon(&self, p: &Painter, item: &Item, icon: Rect, px: u32, c: &Palette) {
        let key = self.model.borrow().icon_key(&item.key).to_string();
        match item.what.sign() {
            Some(sign) => p.glyph(sign, icon, icon.w * 0.64, c.text),
            None if model::is_group(&key) => p.glyph('\u{E8B7}', icon, icon.w * 0.7, c.text),
            None => {
                let file = match &item.what {
                    What::Tool(file) => file,
                    _ => &key,
                };
                match self.icon(file, px) {
                    Some(pixels) => p.picture(&pixels, icon),
                    None => p.glyph(item.what.fallback(), icon, icon.w * 0.64, c.text),
                }
            }
        }
    }

    fn paint_row(
        &self,
        p: &Painter,
        row: &Row,
        r: Rect,
        (spot, tile): (Spot, TileSize),
        px: u32,
        c: &Palette,
    ) {
        let hover = self.fade.hover();
        let Spot::Row(i) = spot else { return };
        match row {
            Row::Tiles(items, _) => {
                let style = if tile.icon > 50.0 {
                    FULL_TILE_NAME
                } else {
                    TILE_NAME
                };
                for (j, item) in items.iter().enumerate() {
                    let b = Rect::new(r.x + 4.0 + j as f32 * tile.w, r.y, tile.w, r.h).inset(2.0);
                    hover.fill(p, Spot::Tile(i, j), b, CONTROL_RADIUS, c.hover);
                    let size = tile.icon;
                    let icon = Rect::new(b.x + (b.w - size) / 2.0, b.y + 8.0, size, size);
                    let px = (size * p.scale).round() as u32;
                    if model::is_group(&item.key) {
                        self.paint_group(p, &item.key, icon, c);
                    } else {
                        self.paint_icon(p, item, icon, px, c);
                    }
                    // the name in two lines at most
                    let width = b.w - 8.0;
                    let (first, second) =
                        two_lines(&item.name, |s| p.gfx.measure(s, style) <= width);
                    let line = style.size * 1.34;
                    let name = Rect::new(b.x + 4.0, icon.y + size + 6.0, width, line);
                    p.text(&first, name, style, c.text);
                    if let Some(second) = second {
                        let next = Rect::new(name.x, name.y + line, width, line);
                        p.text(&second, next, style, c.text);
                    }
                }
            }
            Row::Letter(l) => {
                let w = p.gfx.measure(l, LETTER_STYLE).ceil() + 16.0;
                let b = Rect::new(r.x + 4.0, r.y + 10.0, w, r.h - 12.0);
                hover.fill(p, spot, b, CONTROL_RADIUS, c.hover);
                p.text(l, Rect::new(b.x + 8.0, b.y, w, b.h), LETTER_STYLE, c.text);
            }
            Row::Heading(h) => {
                // the name over the card of a folder: bigger, in the middle
                let card = {
                    let m = self.model.borrow();
                    m.look == Look::FullScreen && m.folder.is_some()
                };
                let style = if card { CARD_TITLE } else { HEADING_STYLE };
                p.text(
                    h,
                    Rect::new(r.x + 4.0, r.y + 6.0, r.w - 8.0, r.h - 10.0),
                    style,
                    c.text,
                );
                if self.view_heading(row) {
                    let (b, text) = self.view_button(p.gfx, r);
                    hover.fill(p, Spot::View, b, CONTROL_RADIUS, c.hover);
                    p.text(text, b, VIEW_STYLE, c.text2);
                }
            }
            Row::Small(s) => {
                p.fill(
                    Rect::new(r.x + 8.0, r.y + 8.0, r.w - 16.0, 1.0),
                    0.0,
                    c.divider,
                );
                p.text(
                    s,
                    Rect::new(r.x + 10.0, r.y + 17.0, r.w - 10.0, 18.0),
                    SMALL_STYLE,
                    c.text2,
                );
            }
            Row::Note(n) => p.text(
                n,
                Rect::new(r.x + 12.0, r.y, r.w - 12.0, r.h),
                NAME,
                c.text3,
            ),
            Row::Item(item) => {
                let indent = if item.indent { 22.0 } else { 0.0 };
                let b = Rect::new(r.x + indent, r.y, r.w - indent, r.h);
                if self.selected.get() == Some(i) {
                    p.fill(b, CONTROL_RADIUS, c.hover);
                }
                hover.fill(p, spot, b, CONTROL_RADIUS, c.hover);
                let icon = Rect::new(b.x + 8.0, b.y + (b.h - ICON) / 2.0, ICON, ICON);
                self.paint_icon(p, item, icon, px, c);
                let chevron = if let What::Folder(open) = item.what {
                    let glyph = if open { '\u{E70E}' } else { '\u{E70D}' };
                    p.glyph(
                        glyph,
                        Rect::new(b.x + b.w - 26.0, b.y, 18.0, b.h),
                        10.0,
                        c.text2,
                    );
                    26.0
                } else {
                    0.0
                };
                let mut text =
                    Rect::new(icon.x + ICON + 11.0, b.y, b.w - ICON - 27.0 - chevron, b.h);
                // a control: its slider, switch or choice right of the name
                if let What::Control(_, widget) = &item.what {
                    let need = p.gfx.measure(&item.name, NAME);
                    let (area, name_w) = crate::quick_row::place(widget, b, text.x, need);
                    if let Some(area) = area {
                        text.w = name_w;
                        crate::quick_row::paint(p, widget, area, c);
                    }
                }
                match &item.sub {
                    Some(sub) => {
                        let mid = b.y + b.h / 2.0;
                        p.text(
                            &item.name,
                            Rect::new(text.x, mid - 18.0, text.w, 18.0),
                            NAME,
                            c.text,
                        );
                        p.text(
                            sub,
                            Rect::new(text.x, mid + 1.0, text.w, 16.0),
                            SUB_STYLE,
                            c.text2,
                        );
                    }
                    None => p.text(&item.name, text, NAME, c.text),
                }
            }
        }
    }

    fn under(&self, x: f32, y: f32) -> Option<Spot> {
        let f = self.frame();
        let inside = |r: &Rect| r.contains(x, y);
        if self.letters.get() && f.list.contains(x, y) {
            let letters = index_letters(&self.rows());
            let places = index_places(f.list, letters.len());
            let i = places.iter().position(|r| r.contains(x, y));
            // outside the letters: back to the list
            return Some(
                i.filter(|&i| letters[i].1)
                    .map_or(Spot::Index(usize::MAX), Spot::Index),
            );
        }
        if f.list.contains(x, y) {
            let mut top = f.list.y - self.scroll.get();
            for (i, row) in self.rows().iter().enumerate() {
                let h = row_height(row);
                let clickable = matches!(row, Row::Item(_) | Row::Letter(_));
                if y >= top && y < top + h {
                    if self.view_heading(row) {
                        let r = Rect::new(f.list.x, top, f.list.w, h);
                        let (b, _) = self.view_button(self.window.ui().gfx(), r);
                        return b.contains(x, y).then_some(Spot::View);
                    }
                    if let Row::Tiles(items, _) = row {
                        let j = ((x - f.list.x - 4.0) / f.tile.w).floor();
                        let on = j >= 0.0 && (j as usize) < items.len();
                        return on.then_some(Spot::Tile(i, j as usize));
                    }
                    return clickable.then_some(Spot::Row(i));
                }
                top += h;
            }
            return None;
        }
        if f.switch.as_ref().is_some_and(inside) {
            return Some(Spot::Switch);
        }
        if inside(&f.field) {
            return Some(Spot::Field);
        }
        if f.user.as_ref().is_some_and(inside) {
            return Some(Spot::User);
        }
        if let Some((at, _)) = f.places.iter().find(|(_, r)| inside(r)) {
            return Some(Spot::Place(at.0, at.1));
        }
        f.power.iter().find(|(_, r)| inside(r)).map(|(s, _)| *s)
    }

    /// The whole list fits, or the scroll stays within it.
    fn scroll_by(&self, by: f32) {
        self.set_scroll(self.within_list(self.scroll.get() + by));
    }

    /// A scroll the list allows.
    fn within_list(&self, scroll: f32) -> f32 {
        let f = self.frame();
        let total: f32 = self.rows().iter().map(row_height).sum();
        let most = (total - f.list.h).max(0.0);
        scroll.clamp(0.0, most)
    }

    /// Scrolled at once (a glide of the wheel ends).
    fn set_scroll(&self, scroll: f32) {
        self.scroll_to.set(None);
        self.window.stop_timer(SCROLL_TIMER);
        self.scroll.set(scroll);
    }

    /// The wheel: the list glides there smoothly; the next notch on the way adds to where it goes.
    fn glide_scroll(&self, by: f32) {
        let goal = self.within_list(self.scroll_to.get().unwrap_or(self.scroll.get()) + by);
        if self.window.ui().speed() <= 0.0 {
            return self.set_scroll(goal);
        }
        if self.scroll_to.replace(Some(goal)).is_none() {
            self.scroll_at.set(Instant::now());
        }
        self.window.timer(SCROLL_TIMER, ui::fade::FRAME_MS);
    }

    /// A frame of the glide: the rest of the way shrinks by the same part each moment (quick at first, softly at the
    /// end, about 150 ms in all).
    fn scroll_step(&self) {
        let Some(goal) = self.scroll_to.get() else {
            self.window.stop_timer(SCROLL_TIMER);
            return;
        };
        let dt = self
            .scroll_at
            .replace(Instant::now())
            .elapsed()
            .as_secs_f32()
            * 1000.0;
        let tau = SCROLL_TAU_MS * self.window.ui().speed().max(0.01);
        let now = self.scroll.get();
        let next = now + (goal - now) * (1.0 - (-dt.max(1.0) / tau).exp());
        if (goal - next).abs() < 0.5 {
            self.set_scroll(goal);
        } else {
            self.scroll.set(next);
        }
    }

    fn close(&self) {
        self.menu_hide();
        self.window.hide();
    }

    /// Closed from outside: a press on the dock (the dock never takes the keyboard, so the window does not lose it).
    pub fn close_now(&self) {
        if self.window.visible() {
            self.close();
        }
    }

    fn menu_hide(&self) {
        self.menu.hide();
    }

    fn launch(&self, i: usize, admin: bool) {
        let rows = self.rows();
        if let Some(item) = rows.get(i).and_then(Row::item) {
            self.launch_item(item, admin);
        }
    }

    fn launch_item(&self, item: &Item, admin: bool) {
        match item.what {
            What::Folder(_) if self.model.borrow().look != Look::TwoColumns => {
                // Modern and Full screen: a page of its own
                self.model_mut().folder = Some(item.key.clone());
                self.set_scroll(0.0);
                self.selected.set(None);
            }
            What::Back => {
                self.model_mut().folder = None;
                self.set_scroll(0.0);
                self.selected.set(None);
            }
            What::Folder(open) => {
                let mut m = self.model_mut();
                if open {
                    m.open.remove(&item.key);
                } else {
                    m.open.insert(item.key.clone());
                }
            }
            What::Copy(_) => {
                ui::copy_text(self.window.hwnd(), &item.key);
                self.close();
            }
            What::DockSetting => {
                self.close();
                self.open_dock_setting(&item.key);
            }
            What::Control(..) => {
                if self.run_control(&item.key) {
                    self.close();
                } else {
                    let text = self.field.borrow().text().to_string();
                    self.ask_controls(&text);
                }
            }
            What::App | What::Setting | What::Tool(_) => {
                self.close();
                programs::open(&item.key, "", admin);
            }
        }
    }

    fn click(&self, spot: Spot) {
        let s = self.settings.borrow().clone();
        match spot {
            Spot::View => {
                let f = self.frame();
                let mut top = f.list.y - self.scroll.get();
                for row in self.rows().iter() {
                    let h = row_height(row);
                    if self.view_heading(row) {
                        let r = Rect::new(f.list.x, top, f.list.w, h);
                        self.view_menu(self.view_button(self.window.ui().gfx(), r).0);
                        break;
                    }
                    top += h;
                }
            }
            Spot::Tile(i, j) => {
                if let Some(item) = self.tile_item(i, j) {
                    self.launch_item(&item, admin_keys());
                }
            }
            Spot::Row(i) => {
                // a letter opens the letter index
                if let Some(Row::Letter(_)) = self.rows().get(i) {
                    self.letters.set(true);
                    self.hot.set(None);
                    return;
                }
                self.launch(i, admin_keys());
            }
            Spot::Index(i) => {
                self.letters.set(false);
                self.hot.set(None);
                let rows = self.rows();
                let letters = index_letters(&rows);
                if let Some((l, true)) = letters.get(i) {
                    let at = rows
                        .iter()
                        .position(|r| matches!(r, Row::Letter(k) if k == l));
                    if let Some(at) = at {
                        let top: f32 = rows[..at].iter().map(row_height).sum();
                        self.set_scroll(0.0);
                        self.scroll_by(top);
                    }
                }
            }
            Spot::Switch => {
                self.letters.set(false);
                let mut m = self.model_mut();
                m.page = if m.page == Page::All {
                    Page::Pinned
                } else {
                    Page::All
                };
                drop(m);
                self.set_scroll(0.0);
            }
            // pressed already (`press_field`)
            Spot::Field => {}
            Spot::User => {
                self.close();
                programs::open("ms-settings:yourinfo", "", false);
            }
            Spot::Place(g, i) => {
                let place = shown_places(&s)[g][i];
                self.close();
                match place.open {
                    // Win+R
                    "" => shell::keys::tap(&[VK_LWIN, VK_R]),
                    open if open.starts_with("shell:") => {
                        programs::open("explorer.exe", open, false)
                    }
                    open => programs::open(open, "", false),
                }
            }
            Spot::PowerMain => {
                self.close();
                run_power(main_power(&s).unwrap_or("Shut down"));
            }
            Spot::Lock => {
                self.close();
                run_power("Lock");
            }
            Spot::PowerMenu => self.power_menu(),
        }
    }

    /// The caret where the mouse is in the search field; `select`: the text from the anchor to it is selected.
    fn place_caret(&self, x: f32, select: bool) {
        let gfx = self.window.ui().gfx();
        let text = field_text(self.frame().field);
        self.field.borrow_mut().click(gfx, x - text.x, select);
    }

    /// A press on the search field, as in a text box of Windows: the caret goes there (Shift: the selection grows to
    /// it), held and moved it selects, a double click selects the word.
    fn press_field(&self, x: f32) {
        // SAFETY: plain calls.
        let (shift, double) = unsafe {
            (
                GetKeyState(VK_SHIFT.0.into()) < 0,
                Duration::from_millis(GetDoubleClickTime().into()),
            )
        };
        let again = self
            .field_down
            .replace(Some(Instant::now()))
            .is_some_and(|t| t.elapsed() <= double);
        self.place_caret(x, shift);
        if again {
            self.field_down.set(None);
            self.field.borrow_mut().select_word();
            return;
        }
        self.field_drag.set(true);
        self.window.capture();
    }

    /// The menu of the search field: cut, copy, paste, select all.
    fn field_menu(&self) {
        let me = self.me.borrow().clone();
        let act = |key: VIRTUAL_KEY| {
            let me = me.clone();
            move || {
                if let Some(start) = me.upgrade() {
                    let ctrl = Mods {
                        ctrl: true,
                        shift: false,
                    };
                    let before = start.field.borrow().text().to_string();
                    start.field.borrow_mut().key(start.window.hwnd(), key, ctrl);
                    if start.field.borrow().text() != before {
                        start.typed();
                    }
                    let _ = start.redraw();
                }
            }
        };
        let selected = self.field.borrow().has_selection();
        let mut items = vec![];
        if selected {
            items.push(MenuItem::new('\u{E8C6}', t("Cut"), act(VK_X)));
            items.push(MenuItem::new('\u{E8C8}', t("Copy"), act(VK_C)));
        }
        items.push(MenuItem::new('\u{E77F}', t("Paste"), act(VK_V)));
        if !self.field.borrow().text().is_empty() {
            items.push(MenuItem::line());
            items.push(MenuItem::new('\u{E8B3}', t("Select all"), act(VK_A)));
        }
        let _ = self.menu.open(items, crate::tray::cursor());
    }

    fn power_menu(&self) {
        // the arrow pressed while its menu was open: the press closed it, as a toggle it stays closed
        if self.menu.closed_just_now() {
            return;
        }
        let s = self.settings.borrow().clone();
        let mut items = vec![];
        for group in shown_power(&s) {
            if !items.is_empty() {
                items.push(MenuItem::line());
            }
            for id in group {
                let me = self.me.borrow().clone();
                items.push(MenuItem::new(power_glyph(id), t(id), move || {
                    if let Some(start) = me.upgrade() {
                        start.window.hide();
                    }
                    run_power(id);
                }));
            }
        }
        let f = self.frame();
        if let Some((_, r)) = f.power.iter().find(|(s, _)| *s == Spot::PowerMenu) {
            let at = self.window.to_screen(*r);
            let point = POINT {
                x: (at.left + at.right) / 2,
                y: at.top,
            };
            let _ = self.menu.open(items, point);
        }
    }

    pub fn set_on_change(&self, change: impl Fn(&dyn Fn(&mut Settings)) + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(change));
    }

    /// The heading of all apps in the look Modern carries the button of the view.
    fn view_heading(&self, row: &Row) -> bool {
        matches!(row, Row::Heading(h) if h == logic::text::t("All apps"))
            && self.model.borrow().look == Look::Modern
    }

    /// The button "View: Grid / List" at the right of its heading row.
    fn view_button(&self, gfx: &Gfx, r: Rect) -> (Rect, &'static str) {
        let text = if self.settings.borrow().start_apps_grid {
            logic::text::t("View: Grid")
        } else {
            logic::text::t("View: List")
        };
        let w = gfx.measure(text, VIEW_STYLE).ceil() + 16.0;
        (
            Rect::new(r.x + r.w - w - 4.0, r.y + (r.h - 24.0) / 2.0 + 2.0, w, 24.0),
            text,
        )
    }

    /// Grid or list for all apps, the menu of the button.
    fn view_menu(&self, at: Rect) {
        let grid = self.settings.borrow().start_apps_grid;
        let me = self.me.borrow().clone();
        let items = [("Grid", true), ("List", false)]
            .into_iter()
            .map(|(text, on)| {
                let me = me.clone();
                let glyph = if on == grid { '\u{E73E}' } else { ' ' };
                MenuItem::new(glyph, logic::text::t(text), move || {
                    let Some(start) = me.upgrade() else { return };
                    start.settings.borrow_mut().start_apps_grid = on;
                    start.apply_look();
                    if let Some(change) = &*start.on_change.borrow() {
                        change(&|s: &mut Settings| s.start_apps_grid = on);
                    }
                    let _ = start.redraw();
                })
            })
            .collect();
        let screen = self.window.to_screen(at);
        let point = POINT {
            x: (screen.left + screen.right) / 2,
            y: screen.bottom,
        };
        let _ = self.menu.open(items, point);
    }

    pub fn set_on_settings(&self, open: impl Fn() + 'static) {
        *self.on_settings.borrow_mut() = Some(Box::new(open));
    }

    /// A right click on empty space: the settings of Start.
    fn settings_menu(&self) {
        let me = self.me.borrow().clone();
        let open = move || {
            if let Some(start) = me.upgrade() {
                start.window.hide();
                if let Some(open) = &*start.on_settings.borrow() {
                    open();
                }
            }
        };
        let items = vec![MenuItem::new('\u{E713}', t("Start menu settings"), open)];
        let mut at = POINT::default();
        // SAFETY: a local struct.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) };
        let _ = self.menu.open(items, at);
    }

    /// Rename…, Change icon… and Original icon of a pin.
    fn own_items(&self, key: &str, name: &str) -> Vec<MenuItem> {
        let (me, key_now, name) = (self.me.borrow().clone(), key.to_string(), name.to_string());
        let rename = move || {
            let Some(start) = me.upgrade() else {
                return;
            };
            start.window.hide();
            let (me, key) = (me.clone(), key_now.clone());
            let question = t("Name in Start (empty = the app's name)");
            let asked = start.prompt.ask(t("Rename"), question, &name, move |text| {
                if let Some(start) = me.upgrade() {
                    start.model_mut().rename(&key, &text);
                    start.save_own();
                }
            });
            if let Err(e) = asked {
                crate::diag::error("rename", &e.to_string());
            }
        };
        let (me, key_now) = (self.me.borrow().clone(), key.to_string());
        let change = move || {
            let Some(start) = me.upgrade() else {
                return;
            };
            start.window.hide();
            let Some(file) = crate::own_picture::ask(start.window.hwnd()) else {
                return;
            };
            match crate::own_picture::import_icon(&file, start.save.as_deref()) {
                Ok(path) if crate::own_picture::load(&path, 32).is_some() => {
                    start.model_mut().set_icon(&key_now, Some(path));
                    start.save_own();
                }
                Ok(_) => {}
                Err(e) => crate::diag::error("start icon", &e.to_string()),
            }
        };
        let mut items = vec![
            MenuItem::new('\u{E8AC}', t("Rename…"), rename),
            MenuItem::new('\u{E8B9}', t("Change icon…"), change),
        ];
        let own_icon = self
            .model
            .borrow()
            .own(key)
            .is_some_and(|o| o.icon.is_some());
        if own_icon {
            let (me, key) = (self.me.borrow().clone(), key.to_string());
            items.push(MenuItem::new('\u{E7A7}', t("Original icon"), move || {
                if let Some(start) = me.upgrade() {
                    start.model_mut().set_icon(&key, None);
                    start.save_own();
                    let _ = start.redraw();
                }
            }));
        }
        items
    }

    /// The pins of Start with their own names and pictures, for an export.
    pub fn pins_and_own(&self) -> (Vec<String>, HashMap<String, model::Own>) {
        let m = self.model.borrow();
        (m.pins.clone(), m.own.clone())
    }

    /// The pins of an import instead of the current ones.
    pub fn replace_pins(&self, pins: Option<Vec<String>>, own: HashMap<String, model::Own>) {
        let mut m = self.model_mut();
        if let Some(pins) = pins {
            m.pins = pins;
        }
        m.own = own;
        if let Some(folder) = &self.save {
            let text = config::tray::write(&m.pins);
            if let Err(e) = std::fs::write(folder.join("startpins.json"), text) {
                crate::diag::error("startpins.json", &e.to_string());
            }
        }
        drop(m);
        self.icons.borrow_mut().clear();
        self.loader.forget();
        self.save_own();
    }

    /// `startpins-own.json` into the test copy; gone when nothing is own.
    fn save_own(&self) {
        let Some(folder) = &self.save else {
            return;
        };
        let file = folder.join("startpins-own.json");
        let result = match model::write_own(&self.model.borrow().own) {
            Some(text) => std::fs::write(file, text),
            None if file.exists() => std::fs::remove_file(file),
            None => Ok(()),
        };
        if let Err(e) = result {
            crate::diag::error("startpins-own.json", &e.to_string());
        }
    }

    fn entry_menu(&self, i: usize) {
        let item = self.rows().get(i).and_then(Row::item).cloned();
        if let Some(item) = item {
            self.item_menu(&item);
        }
    }

    fn item_menu(&self, item: &Item) {
        if item.what != What::App {
            return;
        }
        let key = item.key.clone();
        let me = self.me.borrow().clone();
        let run = move |admin: bool| {
            let (me, key) = (me.clone(), key.clone());
            move || {
                if let Some(start) = me.upgrade() {
                    start.window.hide();
                }
                programs::open(&key, "", admin);
            }
        };
        let mut items = vec![
            MenuItem::new('\u{E8A7}', t("Open"), run(false)),
            MenuItem::new('\u{E7EF}', t("Run as administrator"), run(true)),
            MenuItem::line(),
        ];
        let model = self.model.borrow();
        let exe = model
            .apps
            .iter()
            .find(|a| a.key == item.key)
            .and_then(|a| a.exe.clone());
        // Start
        let pinned = model.is_pinned(&item.key);
        let (me, key) = (self.me.borrow().clone(), item.key.clone());
        let text = if pinned {
            "Unpin from Start"
        } else {
            "Pin to Start"
        };
        // own name and picture of a pinned app (edit mode, like the dock)
        if pinned && self.settings.borrow().dock_edit_mode {
            items.extend(self.own_items(&item.key, &item.name));
        }
        let glyph = if pinned { '\u{E77A}' } else { '\u{E718}' };
        let program = exe.clone();
        items.push(MenuItem::new(glyph, t(text), move || {
            if let Some(start) = me.upgrade() {
                start.pin(&key, !pinned);
                if let Some(p) = &program {
                    start.pin(p, !pinned);
                }
                let _ = start.redraw();
            }
        }));
        // the dock, by the program when there is one
        if let Some(taskbar) = self.taskbar.borrow().clone() {
            let key = exe.clone().unwrap_or_else(|| item.key.clone());
            let on = (taskbar.has)(&key);
            let text = if on {
                "Unpin from taskbar"
            } else {
                "Pin to taskbar"
            };
            let glyph = if on { '\u{E77A}' } else { '\u{E718}' };
            items.push(MenuItem::new(glyph, t(text), move || {
                (taskbar.set)(&key, !on)
            }));
        }
        // like the Start menu of Windows: a Store app is removed after a question, a program runs its own uninstaller
        let uninstall = exe.clone();
        let mut tail = vec![];
        let exe = exe.or_else(|| (!item.key.starts_with("shell:")).then(|| item.key.clone()));
        let key = item.key.clone();
        let (me, name) = (self.me.borrow().clone(), item.name.clone());
        if shell::uninstall::removable(&key) {
            tail.push(MenuItem::line());
            tail.push(MenuItem::new('\u{E74D}', t("Uninstall"), move || {
                let Some(start) = me.upgrade() else { return };
                let title = logic::text::t1("Uninstall {0}", &name);
                let text = t("This app and its data will be removed from this PC.");
                if crate::dialogs::confirm(start.window.hwnd(), &title, text) {
                    start.window.hide();
                    let key = key.clone();
                    std::thread::spawn(move || shell::uninstall::remove(&key));
                }
            }));
        } else if uninstall.is_some()
            || key.starts_with("shell:")
            || key.to_lowercase().ends_with(".lnk")
        {
            tail.push(MenuItem::line());
            let file = uninstall.or_else(|| exe.clone());
            tail.push(MenuItem::new('\u{E74D}', t("Uninstall"), move || {
                if let Some(start) = me.upgrade() {
                    start.window.hide();
                }
                shell::uninstall::run_uninstaller(file.as_deref());
            }));
        }
        if let Some(exe) = exe {
            items.push(MenuItem::new(
                '\u{ED43}',
                t("Open file location"),
                move || {
                    programs::open("explorer.exe", &format!("/select,\"{exe}\""), false);
                },
            ));
        }
        items.extend(tail);
        drop(model);
        let mut at = POINT::default();
        // SAFETY: a local struct.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) };
        let _ = self.menu.open(items, at);
    }

    fn first_item(&self) -> Option<usize> {
        self.rows().iter().position(|r| r.item().is_some())
    }

    /// The chosen result moves by `by` items and stays in view.
    fn select(&self, by: i32) {
        let rows = self.rows();
        let items: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.item().is_some())
            .map(|(i, _)| i)
            .collect();
        if items.is_empty() {
            return;
        }
        let now = self
            .selected
            .get()
            .and_then(|s| items.iter().position(|&i| i == s));
        let next = match now {
            Some(n) => (n as i32 + by).clamp(0, items.len() as i32 - 1) as usize,
            None => 0,
        };
        let row = items[next];
        self.selected.set(Some(row));
        let f = self.frame();
        let top: f32 = rows[..row].iter().map(row_height).sum();
        let h = row_height(&rows[row]);
        if top < self.scroll.get() {
            self.set_scroll(top);
        } else if top + h > self.scroll.get() + f.list.h {
            self.set_scroll(top + h - f.list.h);
        }
    }

    fn typed(&self) {
        self.letters.set(false);
        self.set_scroll(0.0);
        let text = self.field.borrow().text().to_string();
        self.ask_files(&text);
        let searching = !self.field.borrow().text().trim().is_empty();
        self.selected
            .set(if searching { self.first_item() } else { None });
    }

    fn key(&self, k: VIRTUAL_KEY, m: Mods) {
        let searching = !self.field.borrow().text().trim().is_empty();
        match k {
            VK_ESCAPE => {
                if self.letters.replace(false) {
                } else if !self.field.borrow().text().is_empty() {
                    self.field.borrow_mut().clear();
                    self.typed();
                } else if self.model.borrow().folder.is_some() {
                    self.model_mut().folder = None;
                    self.set_scroll(0.0);
                } else if self.model.borrow().page == Page::All {
                    self.model_mut().page = Page::Pinned;
                    self.set_scroll(0.0);
                } else {
                    self.close();
                }
            }
            VK_DOWN => self.select(1),
            VK_UP => self.select(-1),
            VK_NEXT => self.select(6),
            VK_PRIOR => self.select(-6),
            VK_TAB if searching => self.select(if m.shift { -1 } else { 1 }),
            VK_RETURN => {
                if let Some(i) = self.selected.get() {
                    self.launch(i, m.ctrl && m.shift);
                }
            }
            _ => {
                let before = self.field.borrow().text().to_string();
                if self.field.borrow_mut().key(self.window.hwnd(), k, m)
                    && self.field.borrow().text() != before
                {
                    self.typed();
                }
            }
        }
    }
}

/// A name in two lines at most: the words that fit on the first one, the rest on the second (cut with "…" when
/// drawn). One word longer than the line stays alone on the first one.
fn two_lines(name: &str, fits: impl Fn(&str) -> bool) -> (String, Option<String>) {
    if fits(name) {
        return (name.to_string(), None);
    }
    let words: Vec<&str> = name.split(' ').collect();
    let mut first = words[0].to_string();
    let mut used = 1;
    while used < words.len() {
        let longer = format!("{first} {}", words[used]);
        if !fits(&longer) {
            break;
        }
        first = longer;
        used += 1;
    }
    let rest = words[used..].join(" ");
    (first, (!rest.is_empty()).then_some(rest))
}

/// The place of the text in the search field.
fn field_text(field: Rect) -> Rect {
    Rect::new(field.x + 34.0, field.y, field.w - 42.0, field.h)
}

/// Ctrl+Shift with a click starts an app as administrator.
fn admin_keys() -> bool {
    // SAFETY: plain calls.
    unsafe { GetKeyState(VK_CONTROL.0.into()) < 0 && GetKeyState(VK_SHIFT.0.into()) < 0 }
}

impl Handler for Start {
    fn event(&self, e: Event) {
        match e {
            Event::Wake => {
                self.take_loaded();
                self.take_files();
                let icons = self.take_icons();
                if icons && let Some(f) = &*self.on_files.borrow() {
                    // the quick search shows the icons of Start too
                    f();
                }
                if !self.window.visible() {
                    return;
                }
            }
            // a step of the highlight about 60 times a second, not with each frame of the screen (240 here): the
            // window is large, the GPU drew it all on each frame while the mouse went over the icons (2026-12-09)
            Event::Timer(FADE_TIMER) if self.drawn_at.get().elapsed() < FADE_STEP => return,
            Event::Timer(FADE_TIMER) => {}
            Event::Timer(FILES_TIMER) => {
                self.find_files();
                return;
            }
            Event::Char(c) => {
                self.field.borrow_mut().insert(c.encode_utf8(&mut [0; 4]));
                self.typed();
            }
            Event::Key(k, m) => self.key(k, m),
            Event::Active(false) if self.window.focus_lost_early() => return,
            Event::Active(false) if !self.menu.shown() => return self.close(),
            // the line under the search: shown only while Start has the keyboard
            Event::Active(_) => {}
            Event::Close => return self.close(),
            Event::Down(Button::Left, x, y) if self.press_grip(x, y) => return,
            Event::Move(_, _) if self.sizing.get().is_some() => {
                if let Err(err) = self.move_grip() {
                    crate::diag::error("start", &err.to_string());
                }
                return;
            }
            Event::Up(Button::Left, _, _) if self.release_grip() => return,
            Event::Move(x, y) if self.grip_cursor(x, y) => {
                if self.hot.replace(None).is_none() {
                    return;
                }
            }
            Event::Down(Button::Left, x, y) if self.under(x, y) == Some(Spot::Field) => {
                self.press_field(x)
            }
            Event::Move(x, _) if self.field_drag.get() => self.place_caret(x, true),
            Event::Up(Button::Left, _, _) if self.field_drag.replace(false) => {
                self.window.release_capture();
            }
            Event::Up(Button::Right, x, y) if self.under(x, y) == Some(Spot::Field) => {
                self.field_menu();
                return;
            }
            Event::Down(Button::Left, x, y) => {
                let on = match self.under(x, y) {
                    Some(Spot::Row(i)) => self.press_control(i, x, y, false),
                    _ => false,
                };
                self.quick_pressed.set(on);
                if !on {
                    return;
                }
            }
            Event::Move(x, y) if self.quick_drag.get().is_some() => {
                if let Some(i) = self.quick_drag.get() {
                    self.press_control(i, x, y, true);
                }
            }
            Event::Move(x, y) => {
                let spot = self.under(x, y);
                if self.hot.replace(spot) == spot {
                    return;
                }
            }
            Event::Up(Button::Left, _, _) if self.quick_pressed.take() => self.release_control(),
            Event::Leave => self.hot.set(None),
            Event::Wheel(_) if self.letters.get() => return,
            Event::Wheel(w) => self.glide_scroll(-w * 100.0),
            // about 60 times a second, as the highlight: the window is large
            Event::Timer(SCROLL_TIMER) if self.drawn_at.get().elapsed() < FADE_STEP => return,
            Event::Timer(SCROLL_TIMER) => self.scroll_step(),
            Event::Up(Button::Left, x, y) => match self.under(x, y) {
                Some(spot) => self.click(spot),
                // full screen: a click beside the card of a folder closes the card, on empty space Start
                None if self.frame().card.is_some() => {
                    let card = self.frame().card.unwrap_or_default();
                    if !card.contains(x, y) {
                        self.model_mut().folder = None;
                        self.set_scroll(0.0);
                        let _ = self.redraw();
                    }
                    return;
                }
                None if self.frame().look == Look::FullScreen => return self.close(),
                None => {}
            },
            Event::Up(Button::Right, x, y) => {
                match self.under(x, y) {
                    Some(Spot::Row(i)) => self.entry_menu(i),
                    Some(Spot::Tile(i, j)) => {
                        if let Some(item) = self.tile_item(i, j) {
                            self.item_menu(&item);
                        }
                    }
                    None => self.settings_menu(),
                    _ => {}
                }
                return;
            }
            Event::Theme => {}
            _ => return,
        }
        if self.window.visible()
            && let Err(err) = self.redraw()
        {
            crate::diag::error("start", &err.to_string());
        }
    }
}

/// The newest recent files: their names, the paths of their links and when they were used.
fn recent_files() -> Vec<(String, String, String)> {
    shell::recent::newest(6)
        .into_iter()
        .map(|(link, at)| {
            let name = link.file_stem().map(|n| n.to_string_lossy().into_owned());
            let key = link.to_string_lossy().into_owned();
            (
                name.unwrap_or_default(),
                key,
                system::locale::short_date_time(at),
            )
        })
        .collect()
}

/// The recent files a thread read: name, link, when.
type RecentCame = Arc<Mutex<Option<Vec<(String, String, String)>>>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_letter_index() {
        let rows = vec![
            Row::Letter("#".into()),
            Row::Letter("C".into()),
            Row::Letter("Ж".into()),
        ];
        let letters = index_letters(&rows);
        assert_eq!(letters.len(), 28);
        assert_eq!(letters[0], ("#".to_string(), true));
        assert_eq!(letters[1], ("A".to_string(), false));
        assert_eq!(letters[3], ("C".to_string(), true));
        assert_eq!(letters[27], ("Ж".to_string(), true));
        let places = index_places(Rect::new(0.0, 0.0, 300.0, 400.0), 28);
        assert!(places[4].x + places[4].w <= 300.0 && places[5].y > places[0].y);
    }

    #[test]
    fn names_in_two_lines() {
        let fits = |s: &str| s.chars().count() <= 10;
        assert_eq!(two_lines("Claude", fits), ("Claude".into(), None));
        assert_eq!(
            two_lines("Visual Studio Code", fits),
            ("Visual".into(), Some("Studio Code".into()))
        );
        assert_eq!(
            two_lines("VMware Workstation Pro", fits),
            ("VMware".into(), Some("Workstation Pro".into()))
        );
        assert_eq!(
            two_lines("Abcdefghijklmn", fits),
            ("Abcdefghijklmn".into(), None)
        );
    }

    #[test]
    fn the_frame_fits() {
        let mut s = Settings::default();
        // the search on top (the default): the apps under it, "All apps" at the bottom of their card
        let f = frame(&s, WIDTH, 580.0, false);
        assert!(f.field.y >= 12.0);
        assert!(f.field.y + f.field.h < f.list.y);
        assert!(f.list.y + f.list.h < f.switch.unwrap().y);
        assert!(f.switch.unwrap().y + f.switch.unwrap().h <= 580.0 - 12.0);
        // the search at the bottom: under "All apps"
        s.start_search_position = 1;
        let f = frame(&s, WIDTH, 580.0, false);
        assert!(f.list.y + f.list.h < f.switch.unwrap().y);
        assert!(f.switch.unwrap().y + f.switch.unwrap().h < f.field.y);
        assert!(f.field.y + f.field.h <= 580.0 - 12.0);
        let last_place = f.places.last().unwrap().1;
        let power = f.power.iter().map(|(_, r)| r.y).fold(f32::MAX, f32::min);
        assert!(
            last_place.y + last_place.h <= power,
            "{last_place:?} {power}"
        );
        // shut down, lock and the arrow
        assert_eq!(f.power.len(), 3);
        assert_eq!(main_power(&s), Some("Shut down"));
        assert_eq!(shown_places(&s).concat().len(), 8);
        // while searching the list is longer
        assert!(frame(&s, WIDTH, 580.0, true).list.h > f.list.h);
        // the other looks: the search at the top, the list under it, the user and power at the bottom
        for (layout, width) in [(0, 570.0), (2, 1600.0)] {
            let s = Settings {
                start_layout: layout,
                start_show_user: true,
                ..Settings::default()
            };
            let f = frame(&s, width, 900.0, false);
            let (user, power) = (f.user.unwrap(), f.power[0].1);
            assert!(f.side.is_none() && f.switch.is_none());
            assert!(f.field.y + f.field.h < f.list.y);
            assert!(f.list.y + f.list.h < user.y && user.y == power.y);
            assert!(power.x + power.w <= width && f.list.x >= 0.0);
            assert!(f.list.x + f.list.w <= width);
            let tile = f.tile;
            assert!(tile.columns as f32 * tile.w <= f.list.w + 0.5, "{tile:?}");
        }
    }
}
