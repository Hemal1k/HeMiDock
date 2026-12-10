//! The control center: the quick buttons in the order and choice of the settings, the sound with the microphone and the
//! battery, the apps using the microphone, camera or location on top, and the settings of Windows at the bottom.

mod bluetooth;
mod list;
pub(crate) mod wifi;

use config::Settings;
use logic::text::{t, t1};
use shell::programs;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use system::power::Mode as PowerMode;
use system::radios::Kind as Radio;
use system::{Status, Watch};
use ui::*;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

const WIDTH: f32 = 372.0;
const PAD: f32 = 14.0;
const GAP: f32 = 10.0;
const TILE: f32 = 52.0;
const TILE_GAP: f32 = 8.0;
const PRIVACY_ROW: f32 = 20.0;
const SOUND: f32 = 104.0;
const BATTERY: f32 = 84.0;
const LIGHT: f32 = 78.0;
const MEDIA: f32 = 122.0;
/// The card of the display with only its title and the switch.
const LIGHT_TITLE: f32 = 44.0;
/// The slider of the time and the times under it.
const TIMELINE: f32 = 38.0;
/// A row of small buttons of the players.
const PLAYERS: f32 = 36.0;
const TIME: Style = Style::new(Font::Text, 11.0, Align::Start);
const TIME_LEFT: Style = Style::new(Font::Text, 11.0, Align::End);
const PLAYER: Style = Style::new(Font::Text, 12.0, Align::Start);
const PLAYER_ON: Style = Style::new(Font::Semibold, 12.0, Align::Start);
const POWER: f32 = 104.0;
const COMBINED: f32 = 100.0;
const POWER_NAME: Style = Style::new(Font::Text, 11.5, Align::Middle);
const MEDIA_TITLE: Style = Style::new(Font::Semibold, 14.0, Align::Start);
const MEDIA_SUB: Style = Style::new(Font::Text, 12.5, Align::Start);
/// The brightness is set after the slider settles: the monitor is slow.
const LIGHT_TIMER: usize = 1;
/// Every second while the window is shown: the time left to a planned shutdown.
const SECOND_TIMER: usize = 3;
/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 4;
/// A frame of the window growing or shrinking to its new height.
const GROW_TIMER: usize = 5;
/// The height grows or shrinks in this many ms (× the speed of the animations), with a soft stop, as the quick
/// settings of Windows 11.
const GROW_MS: f32 = 250.0;
/// A page grows with its content up to this height (points), then it scrolls (the user, 2026-12-07: like the quick
/// settings of Windows, with a smallest and a biggest height).
const PAGE_MOST: f32 = 620.0;
const FOOTER: f32 = 32.0;
/// The head of a page: the arrow back and the title.
const PAGE_HEAD: f32 = 36.0;
const PAGE_ROW: f32 = 40.0;
const PAGE_TITLE: Style = Style::new(Font::Semibold, 16.0, Align::Start);
const ROW_ON: Style = Style::new(Font::Semibold, 12.5, Align::Start);

const TITLE: Style = Style::new(Font::Semibold, 14.0, Align::Start);
const TILE_NAME: Style = Style::new(Font::Semibold, 12.5, Align::Start);
const SMALL: Style = Style::new(Font::Text, 11.0, Align::Start);
const ROW: Style = Style::new(Font::Text, 12.5, Align::Start);
const VALUE: Style = Style::new(Font::Semibold, 14.0, Align::Start);
const LINK: Style = Style::new(Font::Text, 12.0, Align::End);

/// The parts in their default order.
const SECTIONS: [&str; 6] = ["tiles", "brightness", "sound", "media", "power", "battery"];
/// The quick buttons in their default order (two in a row).
const TILES: [&str; 14] = [
    "net", "cell", "dnd", "bt", "airplane", "night", "cast", "access", "vpn", "display", "awake",
    "keyboard", "sticky", "filter",
];
/// Quick buttons that came after 1.15.0: hidden where the buttons were chosen before.
const ADDED: [&str; 3] = ["keyboard", "sticky", "filter"];
/// The quick buttons of a new installation after the network and the radios, four in all.
const DEFAULT_FILL: [&str; 4] = ["dnd", "night", "awake", "cast"];
/// What can move to the top bar.
const MOVABLE: [&str; 7] = [
    "night",
    "cast",
    "access",
    "display",
    "awake",
    "brightness",
    "power",
];

fn split(s: &str) -> Vec<&str> {
    s.split('|').filter(|s| !s.is_empty()).collect()
}

/// The stored order; what is not stored at its default place at the end.
fn order<'a>(stored: &str, all: &[&'a str]) -> Vec<&'a str> {
    let mut order: Vec<&'a str> = vec![];
    for id in split(stored) {
        if let Some(&known) = all.iter().find(|&&a| a == id)
            && !order.contains(&known)
        {
            order.push(known);
        }
    }
    let rest: Vec<&'a str> = all.iter().copied().filter(|a| !order.contains(a)).collect();
    order.extend(rest);
    order
}

/// The hidden parts and quick buttons, as the original chooses them on a new installation (QuickLayout.ChooseDefault).
fn hidden(s: &Settings, bluetooth: bool, mobile: bool) -> Vec<String> {
    if s.quick_hidden == "*" {
        let mut shown = vec!["net"];
        if bluetooth {
            shown.push("bt");
        }
        if mobile {
            shown.push("cell");
        }
        shown.extend(DEFAULT_FILL);
        shown.truncate(4);
        return TILES
            .iter()
            .filter(|t| !shown.contains(t))
            .map(|t| t.to_string())
            .collect();
    }
    let mut hidden: Vec<String> = split(&s.quick_hidden)
        .iter()
        .map(|h| h.to_string())
        .collect();
    let stored = split(&s.quick_tiles);
    for added in ADDED {
        if !stored.contains(&added) && !hidden.iter().any(|h| h == added) {
            hidden.push(added.into());
        }
    }
    hidden
}

pub(crate) fn on_bar(s: &Settings, id: &str) -> bool {
    s.top_bar && MOVABLE.contains(&id) && split(&s.top_bar_widgets).contains(&id)
}

/// What is shown, in its order: the parts and the quick buttons.
#[cfg(test)]
fn shown(s: &Settings, now: &Status) -> (Vec<&'static str>, Vec<&'static str>) {
    shown_or_all(s, now, false)
}

/// While editing the hidden ones too.
fn shown_or_all(
    s: &Settings,
    now: &Status,
    editing: bool,
) -> (Vec<&'static str>, Vec<&'static str>) {
    let off = hidden(s, now.bluetooth_radio.is_some(), now.mobile_radio.is_some());
    let visible = |id: &&str| (editing || !off.iter().any(|h| h == id)) && !on_bar(s, id);
    let sections = order(&s.quick_sections, &SECTIONS);
    let tiles = order(&s.quick_tiles, &TILES);
    (
        sections.into_iter().filter(visible).collect(),
        tiles.into_iter().filter(visible).collect(),
    )
}

/// Shows or hides a quick button or a part; the hidden ones and the order of the buttons are stored (a new installation
/// gets its four buttons first).
fn set_shown(s: &mut Settings, id: &str, show: bool, bluetooth: bool, mobile: bool) {
    if s.quick_hidden == "*" && s.quick_tiles.is_empty() {
        let off = hidden(s, bluetooth, mobile);
        let on: Vec<&str> = TILES
            .iter()
            .copied()
            .filter(|t| !off.iter().any(|h| h == t))
            .collect();
        let rest = TILES.iter().copied().filter(|t| !on.contains(t));
        s.quick_tiles = on.iter().copied().chain(rest).collect::<Vec<_>>().join("|");
    }
    let mut off = hidden(s, bluetooth, mobile);
    off.retain(|h| h != id);
    if !show {
        off.push(id.into());
    }
    s.quick_hidden = off.join("|");
    s.quick_tiles = order(&s.quick_tiles, &TILES).join("|");
}

/// The names of the parts and the quick buttons, for the settings.
pub(crate) const NAMES: [(&str, &str); 20] = [
    ("tiles", "Quick buttons"),
    ("brightness", "Display"),
    ("sound", "Sound"),
    ("media", "Media playback"),
    ("power", "Power mode"),
    ("battery", "Battery"),
    ("net", "Network"),
    ("cell", "Mobile data"),
    ("dnd", "Do not disturb"),
    ("bt", "Bluetooth"),
    ("airplane", "Airplane mode"),
    ("night", "Night light"),
    ("cast", "Cast"),
    ("access", "Accessibility"),
    ("vpn", "VPN"),
    ("display", "Monitors"),
    ("awake", "Sleep and shutdown"),
    ("keyboard", "Touch keyboard"),
    ("sticky", "Sticky keys"),
    ("filter", "Filter keys"),
];

/// The parts (false) or the quick buttons in their order; mobile data only with a modem.
pub(crate) fn quick_order(s: &Settings, tiles: bool, mobile: bool) -> Vec<&'static str> {
    if tiles {
        let mut list = order(&s.quick_tiles, &TILES);
        list.retain(|id| *id != "cell" || mobile);
        list
    } else {
        order(&s.quick_sections, &SECTIONS)
    }
}

pub(crate) fn quick_shown(s: &Settings, id: &str, bluetooth: bool, mobile: bool) -> bool {
    !hidden(s, bluetooth, mobile).iter().any(|h| h == id)
}

pub(crate) fn set_quick_shown(
    s: &mut Settings,
    id: &str,
    show: bool,
    bluetooth: bool,
    mobile: bool,
) {
    set_shown(s, id, show, bluetooth, mobile);
}

/// One place up (-1) or down (+1) among its kind.
pub(crate) fn move_by(s: &mut Settings, id: &str, delta: isize) {
    let tile = TILES.contains(&id);
    let (stored, all): (&mut String, &[&'static str]) = if tile {
        (&mut s.quick_tiles, &TILES)
    } else {
        (&mut s.quick_sections, &SECTIONS)
    };
    let mut list = order(stored, all);
    let Some(i) = list.iter().position(|x| *x == id) else {
        return;
    };
    let j = i as isize + delta;
    if j < 0 || j as usize >= list.len() {
        return;
    }
    list.swap(i, j as usize);
    *stored = list.join("|");
}

/// A quick button or a part dropped on another of its kind takes its place.
fn move_to(s: &mut Settings, moved: &str, target: &str) {
    let tile = TILES.contains(&moved);
    if moved == target || tile != TILES.contains(&target) {
        return;
    }
    let (stored, all): (&mut String, &[&'static str]) = if tile {
        (&mut s.quick_tiles, &TILES)
    } else {
        (&mut s.quick_sections, &SECTIONS)
    };
    let mut list = order(stored, all);
    let Some(at) = list.iter().position(|x| *x == moved) else {
        return;
    };
    let moved = list.remove(at);
    let to = list.iter().position(|x| *x == target).unwrap_or(list.len());
    list.insert(to, moved);
    *stored = list.join("|");
}

/// The card of a part (CardBackgroundFillColorDefault and its stroke).
pub(crate) fn card_fill(c: &Palette) -> Color {
    if c.light {
        Color(0xB3FF_FFFF)
    } else {
        Color(0x0DFF_FFFF)
    }
}

pub(crate) fn card_stroke(c: &Palette) -> Color {
    if c.light {
        Color(0x0F00_0000)
    } else {
        Color(0x1900_0000)
    }
}

/// The circle of a quick button that is off (ControlAltFillColorSecondary).
fn circle_off(c: &Palette) -> Color {
    if c.light {
        Color(0x0600_0000)
    } else {
        Color(0x1900_0000)
    }
}

/// Text on the accent colour.
pub(crate) fn on_accent(c: &Palette) -> Color {
    if c.light {
        Color(0xFFFF_FFFF)
    } else {
        Color(0xFF00_0000)
    }
}

/// The empty part of a slider (ControlStrongFillColorDefault).
pub(crate) fn track(c: &Palette) -> Color {
    if c.light {
        Color(0x7200_0000)
    } else {
        Color(0x8BFF_FFFF)
    }
}

/// A quick button as drawn.
struct Tile {
    glyph: char,
    name: String,
    state: String,
    on: bool,
    /// Its own page in the original; here the page of the settings of Windows.
    arrow: Option<&'static str>,
}

fn on_off(on: bool) -> String {
    t(if on { "On" } else { "Off" }).into()
}

/// The name of the Wi-Fi from the name of the network ("Wi-Fi: name · cable").
fn wifi_name(now: &Status) -> Option<String> {
    let first = now.network.name.split(" · ").next()?;
    first.strip_prefix("Wi-Fi: ").map(str::to_string)
}

/// What the PC has and what is on, read when the window opens and when Windows tells a change.
#[derive(Clone, Default)]
struct State {
    status: Status,
    awake: bool,
    /// A planned shutdown.
    shutdown_at: Option<std::time::SystemTime>,
    /// Airplane mode and night light, None when Windows does not say.
    airplane: Option<bool>,
    night: Option<bool>,
    /// The VPN up now, and whether Windows has any.
    vpn: Option<String>,
    vpn_profiles: bool,
    sticky: bool,
    filter: bool,
    /// The brightness of the displays, when it can be set.
    light: Option<u8>,
    /// Automatic brightness, with a light sensor.
    auto_light: Option<bool>,
    /// The pencil: quick buttons and parts are shown, hidden and moved.
    editing: bool,
    /// What plays, with its picture and the name and icon of its app.
    media: Option<Playing>,
    /// The power mode, when this PC has the modes.
    power: Option<PowerMode>,
}

#[derive(Clone)]
struct Playing {
    media: system::media::Media,
    picture: Option<Rc<Pixels>>,
    /// The name of the app that plays.
    app: String,
    /// Its icon big (without a picture of what plays) and small.
    icons: (Option<Rc<Pixels>>, Option<Rc<Pixels>>),
    /// When it was read: the time goes on from then while it plays.
    read_at: std::time::Instant,
    /// With more players: the name and small icon of the app of each.
    players: Vec<(String, Option<Rc<Pixels>>)>,
}

impl Playing {
    /// Where it is now, in seconds, and its length.
    fn position(&self) -> Option<(f64, f64)> {
        let t = self.media.timeline?;
        let gone = if self.media.playing {
            self.read_at.elapsed().as_secs_f64()
        } else {
            0.0
        };
        Some(((t.position + gone).min(t.length), t.length))
    }

    fn height(&self) -> f32 {
        let mut h = MEDIA;
        if self.media.timeline.is_some() {
            h += TIMELINE;
        }
        if self.players.len() > 1 {
            h += PLAYERS;
        }
        h
    }
}

/// "3:07", "1:02:03".
fn clock_text(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// The app behind a media session by the id Windows gives it: a program ("Spotify.exe") or an app id.
fn media_app(id: &str) -> (String, Option<String>) {
    if id.to_lowercase().ends_with(".exe") {
        let stem = id[..id.len() - 4].to_string();
        let program = shell::programs::running_program(id);
        let name = program.as_deref().and_then(programs::name).unwrap_or(stem);
        return (name, program);
    }
    let key = format!(r"shell:AppsFolder\{id}");
    match programs::name(&key) {
        Some(name) => (name, Some(key)),
        None => {
            let name = match id {
                "MSEdge" => "Microsoft Edge".to_string(),
                "Chrome" => "Google Chrome".to_string(),
                _ => id
                    .split('!')
                    .next()
                    .unwrap_or(id)
                    .split('_')
                    .next()
                    .unwrap_or(id)
                    .to_string(),
            };
            (name, None)
        }
    }
}

type Save = Box<dyn Fn(String)>;
/// Changes the settings where they are kept.
type Change = Box<dyn Fn(&dyn Fn(&mut Settings))>;
/// The brightness and the automatic brightness, as read.
type LightNow = (Option<u8>, Option<bool>);

fn tile(id: &str, st: &State, s: &Settings) -> Option<Tile> {
    let now = &st.status;
    let simple = |glyph: char, name: &'static str, state: String, on: bool| Tile {
        glyph,
        name: t(name).into(),
        state,
        on,
        arrow: None,
    };
    Some(match id {
        "net" => match now.wifi_radio {
            Some(on) => Tile {
                glyph: '\u{E701}',
                name: "Wi-Fi".into(),
                state: if on {
                    wifi_name(now).unwrap_or_else(|| t("Not connected").into())
                } else {
                    t("Off").into()
                },
                on,
                arrow: Some("ms-settings:network-wifi"),
            },
            None => {
                let connected = now.network.connected();
                let state = if connected {
                    now.network.name.clone()
                } else {
                    t("Not connected").into()
                };
                let glyph = match now.network.wifi {
                    Some(bars) => crate::status::wifi_glyph(bars),
                    None => '\u{E839}',
                };
                simple(glyph, "Network", state, connected)
            }
        },
        "bt" if s.show_bluetooth => {
            let on = now.bluetooth_radio?;
            // the charge first: a long name is cut off on the tile
            let names: Vec<String> = now
                .bluetooth_devices
                .iter()
                .map(
                    |n| match now.bluetooth_battery.iter().find(|(b, _)| b == n) {
                        Some((_, p)) => format!("{p} % · {n}"),
                        None => n.clone(),
                    },
                )
                .collect();
            let state = if on && !names.is_empty() {
                names.join(", ")
            } else {
                on_off(on)
            };
            Tile {
                arrow: Some("ms-settings:bluetooth"),
                ..simple('\u{E702}', "Bluetooth", state, on)
            }
        }
        "airplane" => {
            let radios = [now.wifi_radio, now.bluetooth_radio, now.mobile_radio];
            if radios.iter().all(Option::is_none) {
                return None;
            }
            let on = st.airplane?;
            simple('\u{E709}', "Airplane mode", on_off(on), on)
        }
        "cell" => {
            let on = now.mobile_radio?;
            simple('\u{EC05}', "Mobile data", on_off(on), on)
        }
        "dnd" => simple('\u{E708}', "Do not disturb", on_off(now.quiet), now.quiet),
        // switched right here when its state can be read, else its page of Settings
        "night" => match st.night {
            Some(on) => simple('\u{E706}', "Night light", on_off(on), on),
            None => simple('\u{E706}', "Night light", t("Settings").into(), false),
        },
        "cast" => simple('\u{EC15}', "Cast", t("Wireless display").into(), false),
        "access" => simple('\u{E776}', "Accessibility", t("Settings").into(), false),
        "keyboard" => simple(
            '\u{E765}',
            "Touch keyboard",
            t("Show or hide").into(),
            false,
        ),
        "sticky" => simple('\u{E718}', "Sticky keys", on_off(st.sticky), st.sticky),
        "filter" => simple('\u{E71C}', "Filter keys", on_off(st.filter), st.filter),
        "vpn" => {
            let state = match (&st.vpn, st.vpn_profiles) {
                (Some(name), _) => name.clone(),
                (None, true) => t("Not connected").into(),
                (None, false) => t("Settings").into(),
            };
            Tile {
                name: "VPN".into(),
                ..simple('\u{E705}', "", state, st.vpn.is_some())
            }
        }
        "display" => simple('\u{E7F4}', "Monitors", t("Settings").into(), false),
        "awake" => {
            let state = match st.shutdown_at {
                Some(at) => t1("Shut down in {0}", list::left(at)),
                None => on_off(st.awake),
            };
            let on = st.awake || st.shutdown_at.is_some();
            simple('\u{E7E8}', "Sleep and shutdown", state, on)
        }
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Privacy,
    Tile(&'static str),
    Arrow(&'static str),
    SoundMore,
    Mute,
    Slider,
    Light,
    Media(system::media::Command),
    Seek,
    Player(usize),
    AutoLight,
    Edit,
    EditBadge(&'static str),
    EditItem(&'static str),
    Power(PowerMode),
    Device,
    /// On a page: back to the main page, a device (outputs first, then inputs).
    Back,
    Choose(usize),
    AppMute(usize),
    AppVolume(usize),
    MicVolume,
    Wifi(wifi::Spot),
    Bluetooth(bluetooth::Spot),
    List(list::Spot),
    Microphone,
    SoundSettings,
    BatterySettings,
    BatterySaver,
    Settings,
}

/// Where everything is.
struct Frame {
    height: f32,
    privacy: Option<Rect>,
    tiles: Vec<(&'static str, Tile, Rect)>,
    sound: Option<Rect>,
    light: Option<Rect>,
    media: Option<Rect>,
    power: Option<Rect>,
    battery: Option<Rect>,
    /// The power mode and the battery in one card, when both are shown.
    combined: Option<Rect>,
    /// While editing: every quick button and part with its place and whether it is shown; the card of the media when
    /// nothing plays.
    edits: Vec<(&'static str, Rect, bool)>,
    empty_media: Option<Rect>,
    /// The pencil, or "Done" while editing.
    edit: Rect,
    settings: Rect,
}

thread_local! {
    static FLOOR: Cell<f32> = const { Cell::new(0.0) };
}

/// The window growing or shrinking to a new height: from where, to where, since when (the control center and the
/// calendar).
#[derive(Clone, Copy)]
pub(crate) struct Grow {
    from: windows::Win32::Foundation::RECT,
    pub(crate) to: windows::Win32::Foundation::RECT,
    since: std::time::Instant,
}

impl Grow {
    pub(crate) fn new(
        from: windows::Win32::Foundation::RECT,
        to: windows::Win32::Foundation::RECT,
    ) -> Grow {
        Grow {
            from,
            to,
            since: std::time::Instant::now(),
        }
    }

    /// Where the window is now (`GROW_MS` × `speed` with a soft stop), and whether it is there.
    pub(crate) fn at(&self, speed: f32) -> (windows::Win32::Foundation::RECT, bool) {
        let length = GROW_MS * speed;
        let t = (self.since.elapsed().as_secs_f32() * 1000.0 / length.max(1.0)).min(1.0);
        let k = 1.0 - (1.0 - t).powi(3);
        let lerp = |a: i32, b: i32| a + ((b - a) as f32 * k).round() as i32;
        let r = windows::Win32::Foundation::RECT {
            left: lerp(self.from.left, self.to.left),
            top: lerp(self.from.top, self.to.top),
            right: lerp(self.from.right, self.to.right),
            bottom: lerp(self.from.bottom, self.to.bottom),
        };
        (r, t >= 1.0)
    }
}

/// The height a page keeps at least: that of the main view it replaced, so the window does not jump as if another one
/// opened; its footer goes to the bottom (HeMiDock `ShowPage`: `_pageView.MinHeight = _main.ActualHeight`).
pub(crate) fn floor() -> f32 {
    FLOOR.with(Cell::get)
}

/// The page of the sound: the devices to choose for the output and the input.
#[derive(Clone, Debug, Default)]
struct SoundPage {
    outputs: Vec<system::sound::Device>,
    inputs: Vec<system::sound::Device>,
    /// The volume mixer, with the icons of the apps.
    apps: Vec<system::sound::AppSound>,
    icons: Vec<Option<Arc<Pixels>>>,
}

/// Everything of the page, read on a thread of its own.
fn read_page() -> SoundPage {
    let (outputs, inputs) = system::sound::all_devices();
    SoundPage {
        outputs,
        inputs,
        apps: system::sound::apps(),
        icons: vec![],
    }
}

impl SoundPage {
    fn device(&self, n: usize) -> Option<&system::sound::Device> {
        self.outputs.iter().chain(&self.inputs).nth(n)
    }
}

/// Where everything of a page is.
struct PageFrame {
    height: f32,
    back: Rect,
    /// The volume on top: its card, the mute button, the slider and the value.
    master: (Rect, Rect, Rect, Rect),
    /// The titles and the cards under them.
    cards: Vec<(&'static str, Rect)>,
    /// The devices: the outputs first, then the inputs.
    rows: Vec<Rect>,
    /// The apps of the mixer, or the note that none plays.
    apps: Vec<AppParts>,
    empty: Option<Rect>,
    /// The mute button, the slider and the value of the microphone.
    microphone: Option<(Rect, Rect, Rect)>,
    footer: Rect,
}

const APP_ROW: f32 = 58.0;

/// One app in the mixer: its icon and name over its mute button, slider and value.
struct AppParts {
    icon: Rect,
    name: Rect,
    mute: Rect,
    slider: Rect,
    value: Rect,
}

/// A row with a slider: the mute button, the slider and the value.
fn slider_row(r: Rect) -> (Rect, Rect, Rect) {
    let right = r.x + r.w;
    (
        Rect::new(r.x, r.y + (r.h - 28.0) / 2.0, 28.0, 28.0),
        Rect::new(r.x + 34.0, r.y, r.w - 34.0 - 36.0, r.h),
        Rect::new(right - 28.0, r.y, 28.0, r.h),
    )
}

fn page_frame(page: &SoundPage) -> PageFrame {
    let inner_w = WIDTH - 2.0 * PAD;
    let back = Rect::new(PAD, PAD, 32.0, 32.0);
    let mut y = PAD + PAGE_HEAD + 8.0;
    let card = Rect::new(PAD, y, inner_w, 48.0);
    let (mute, slider, value) =
        slider_row(Rect::new(card.x + 10.0, card.y + 8.0, card.w - 22.0, 32.0));
    let master = (card, mute, slider, value);
    y += card.h + GAP;
    let (mut cards, mut rows, mut apps, mut empty) = (vec![], vec![], vec![], None);
    let devices = |title: &'static str,
                   top: f32,
                   count: usize,
                   y: &mut f32,
                   rows: &mut Vec<Rect>,
                   cards: &mut Vec<(&'static str, Rect)>| {
        if count == 0 {
            return;
        }
        *y += 24.0;
        let card = Rect::new(PAD, *y, inner_w, top + count as f32 * PAGE_ROW + 8.0);
        for n in 0..count {
            let at = card.y + top + 4.0 + n as f32 * PAGE_ROW;
            rows.push(Rect::new(card.x + 4.0, at, card.w - 8.0, PAGE_ROW));
        }
        cards.push((title, card));
        *y += card.h + GAP;
    };
    devices(
        "Output",
        0.0,
        page.outputs.len(),
        &mut y,
        &mut rows,
        &mut cards,
    );
    y += 24.0;
    let lines = page.apps.len().max(1) as f32;
    let row_h = if page.apps.is_empty() { 32.0 } else { APP_ROW };
    let mixer = Rect::new(PAD, y, inner_w, lines * row_h + 8.0);
    if page.apps.is_empty() {
        empty = Some(Rect::new(
            mixer.x + 12.0,
            mixer.y + 4.0,
            mixer.w - 24.0,
            32.0,
        ));
    }
    for n in 0..page.apps.len() {
        let r = Rect::new(
            mixer.x + 10.0,
            mixer.y + 4.0 + n as f32 * APP_ROW,
            mixer.w - 22.0,
            APP_ROW,
        );
        let (mute, slider, value) = slider_row(Rect::new(r.x, r.y + 22.0, r.w, 32.0));
        apps.push(AppParts {
            icon: Rect::new(r.x + 6.0, r.y + 5.0, 16.0, 16.0),
            name: Rect::new(r.x + 30.0, r.y + 2.0, r.w - 30.0, 22.0),
            mute,
            slider,
            value,
        });
    }
    cards.push(("Volume mixer", mixer));
    y += mixer.h + GAP;
    // the inputs after the mixer, as in the original
    // the level of the microphone on top of its devices
    let microphone = (!page.inputs.is_empty())
        .then(|| slider_row(Rect::new(PAD + 10.0, y + 24.0 + 8.0, inner_w - 22.0, 32.0)));
    let top = if microphone.is_some() { 40.0 } else { 0.0 };
    devices(
        "Input",
        top,
        page.inputs.len(),
        &mut y,
        &mut rows,
        &mut cards,
    );
    let y = y.max(floor() - FOOTER - PAD);
    let footer = Rect::new(PAD + inner_w - 200.0, y, 200.0, FOOTER);
    PageFrame {
        height: y + FOOTER + PAD,
        back,
        master,
        cards,
        rows,
        apps,
        empty,
        microphone,
        footer,
    }
}

/// The ink of the accent on a card: darker on the light theme, to be read.
fn accent_ink(c: &Palette) -> Color {
    if !c.light {
        return c.accent;
    }
    let darker = |shift: u32| (((c.accent.0 >> shift) & 0xFF) * 3 / 4) << shift;
    Color(0xFF00_0000 | darker(16) | darker(8) | darker(0))
}

/// The parts of the sound card.
struct SoundParts {
    more: Rect,
    mute: Rect,
    slider: Rect,
    value: Rect,
    device: Rect,
    microphone: Rect,
    settings: Rect,
}

fn sound_parts(card: Rect) -> SoundParts {
    let inner = Rect::new(card.x + 12.0, card.y + 8.0, card.w - 24.0, card.h - 18.0);
    let row = inner.y + 30.0;
    let bottom = row + 34.0;
    let right = inner.x + inner.w;
    SoundParts {
        more: Rect::new(right - 26.0, inner.y, 26.0, 26.0),
        mute: Rect::new(inner.x, row + 2.0, 28.0, 28.0),
        slider: Rect::new(inner.x + 34.0, row, inner.w - 34.0 - 36.0, 32.0),
        value: Rect::new(right - 28.0, row, 28.0, 32.0),
        device: Rect::new(inner.x + 26.0, bottom, inner.w - 26.0 - 64.0, 24.0),
        microphone: Rect::new(right - 56.0, bottom - 1.0, 26.0, 26.0),
        settings: Rect::new(right - 26.0, bottom - 1.0, 26.0, 26.0),
    }
}

/// The slider of the brightness card and its value.
/// The round − or + at the top right corner of a quick button or part while editing.
fn edit_badge(r: Rect) -> Rect {
    Rect::new(r.x + r.w - 15.0, r.y - 7.0, 22.0, 22.0)
}

/// The switch of the automatic brightness, in the head of the card.
fn auto_switch(card: Rect) -> Rect {
    Rect::new(card.x + card.w - 12.0 - 40.0, card.y + 12.0, 40.0, 20.0)
}

fn light_parts(card: Rect) -> (Rect, Rect, Rect) {
    let inner = Rect::new(card.x + 12.0, card.y + 8.0, card.w - 24.0, card.h - 16.0);
    let row = inner.y + 30.0;
    let right = inner.x + inner.w;
    (
        Rect::new(inner.x, row + 2.0, 28.0, 28.0),
        Rect::new(inner.x + 34.0, row, inner.w - 34.0 - 36.0, 32.0),
        Rect::new(right - 28.0, row, 28.0, 32.0),
    )
}

/// The picture, the texts, the icon of the app and the three buttons of the media card.
struct MediaParts {
    picture: Rect,
    text: Rect,
    app: Rect,
    /// The slider of the time and the row of the times under it.
    timeline: Option<(Rect, Rect)>,
    buttons: [(system::media::Command, Rect); 3],
    /// The row of the players.
    players: Option<Rect>,
}

fn media_parts(card: Rect, playing: &Playing) -> MediaParts {
    use system::media::Command;
    let inner = Rect::new(card.x + 12.0, card.y + 12.0, card.w - 24.0, card.h - 20.0);
    let picture = Rect::new(inner.x, inner.y, 52.0, 52.0);
    let text = Rect::new(picture.x + 64.0, inner.y, inner.w - 64.0 - 24.0, 52.0);
    let app = Rect::new(inner.x + inner.w - 18.0, inner.y + 2.0, 16.0, 16.0);
    let mut row = inner.y + 52.0 + 8.0;
    let timeline = playing.media.timeline.map(|_| {
        let slider = Rect::new(inner.x - 10.0, row - 4.0, inner.w + 20.0, 24.0);
        let times = Rect::new(inner.x, row + 18.0, inner.w, 14.0);
        row += TIMELINE;
        (slider, times)
    });
    let players =
        (playing.players.len() > 1).then(|| Rect::new(inner.x, row + 40.0, inner.w, 28.0));
    let third = inner.w / 3.0;
    let button = |i: f32| Rect::new(inner.x + third * i + (third - 40.0) / 2.0, row, 40.0, 34.0);
    MediaParts {
        picture,
        text,
        app,
        timeline,
        players,
        buttons: [
            (Command::Previous, button(0.0)),
            (Command::PlayPause, button(1.0)),
            (Command::Next, button(2.0)),
        ],
    }
}

/// The small buttons of the players, side by side: the icon and the name of each app.
fn player_buttons(gfx: &Gfx, row: Rect, players: &[(String, Option<Rc<Pixels>>)]) -> Vec<Rect> {
    let mut x = row.x;
    let mut all = vec![];
    for (name, icon) in players {
        let text = gfx.measure(name, PLAYER_ON).min(120.0);
        let w = 16.0 + if icon.is_some() { 20.0 } else { 0.0 } + text + 18.0;
        all.push(Rect::new(x, row.y, w.min(row.x + row.w - x), row.h));
        x += w + 6.0;
        if x >= row.x + row.w {
            break;
        }
    }
    all
}

/// The three buttons of the power modes.
fn power_buttons(card: Rect) -> [(PowerMode, Rect); 3] {
    let inner = Rect::new(card.x + 12.0, card.y + 42.0, card.w - 24.0, 52.0);
    let w = (inner.w - 2.0 * 6.0) / 3.0;
    let at = |i: f32| Rect::new(inner.x + i * (w + 6.0), inner.y, w, inner.h);
    [
        (PowerMode::Efficiency, at(0.0)),
        (PowerMode::Balanced, at(1.0)),
        (PowerMode::Performance, at(2.0)),
    ]
}

/// "Charging", "1 h 30 min remaining" …
fn battery_state(b: &system::Battery) -> String {
    match (b.plugged, b.percent >= 100, b.seconds_left) {
        (true, true, _) => t("Fully charged").to_string(),
        (true, false, _) => t("Charging").to_string(),
        (false, _, Some(s)) if s > 0 => t("{0} h {1} min remaining")
            .replace("{0}", &(s / 3600).to_string())
            .replace("{1}", &(s / 60 % 60).to_string()),
        _ => t("On battery").to_string(),
    }
}

/// The button of the battery saver, with its name or only its sign; dim while it cannot be used (only on battery).
fn paint_saver(p: &Painter, r: Rect, saver: Option<bool>, named: bool, hot: bool, c: &Palette) {
    let saving = saver == Some(true);
    let (fill, ink) = if saving {
        (c.accent, on_accent(c))
    } else {
        (c.control, c.text)
    };
    p.fill(r, 4.0, fill);
    if !saving {
        p.outline(r, 4.0, c.control_stroke);
    }
    let ink = if saver.is_none() {
        ink.with_alpha(100)
    } else {
        ink
    };
    if hot && saver.is_some() {
        p.fill(r, 4.0, c.hover);
    }
    if !named {
        return p.glyph('\u{EBB4}', r, 14.0, ink);
    }
    p.glyph('\u{EBB4}', Rect::new(r.x + 6.0, r.y, 18.0, r.h), 13.0, ink);
    let name = Rect::new(r.x + 28.0, r.y, r.w - 32.0, r.h);
    p.text(t("Battery saver"), name, SMALL, ink);
}

/// The card of the power mode and the battery together: the saver and the settings at the right of the battery, the
/// modes in one row under it.
fn combined_parts(card: Rect) -> (Rect, Rect, [(PowerMode, Rect); 3]) {
    let right = card.x + card.w - 12.0;
    let gear = Rect::new(right - 28.0, card.y + 14.0, 28.0, 28.0);
    // as wide as high (the user, 2026-12-10: narrower)
    let saver = Rect::new(gear.x - 6.0 - 30.0, card.y + 13.0, 30.0, 30.0);
    let w = (card.w - 24.0 - 2.0 * 6.0) / 3.0;
    let at = |i: f32| Rect::new(card.x + 12.0 + i * (w + 6.0), card.y + 56.0, w, 32.0);
    let modes = [
        (PowerMode::Efficiency, at(0.0)),
        (PowerMode::Balanced, at(1.0)),
        (PowerMode::Performance, at(2.0)),
    ];
    (saver, gear, modes)
}

/// The button of the battery saver, at the right of the battery.
fn battery_saver(card: Rect) -> Rect {
    Rect::new(card.x + card.w - 12.0 - 132.0, card.y + 40.0, 132.0, 30.0)
}

fn battery_settings(card: Rect) -> Rect {
    Rect::new(card.x + card.w - 12.0 - 24.0, card.y + 6.0, 24.0, 24.0)
}

fn privacy_rows(now: &Status) -> Vec<(char, String)> {
    let row = |glyph: char, what: &'static str, apps: &[String]| {
        let mut apps = apps.to_vec();
        apps.dedup();
        (!apps.is_empty()).then(|| (glyph, format!("{}: {}", t(what), apps.join(", "))))
    };
    [
        row('\u{E720}', "Microphone", &now.listening),
        row('\u{E714}', "Camera", &now.watching),
        row('\u{E81D}', "Location", &now.locating),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn frame(s: &Settings, st: &State) -> Frame {
    let now = &st.status;
    let inner_w = WIDTH - 2.0 * PAD;
    let mut y = PAD;
    let mut next = |h: f32| {
        let r = Rect::new(PAD, y, inner_w, h);
        y += h + GAP;
        r
    };
    let editing = st.editing;
    let rows = if editing { 0 } else { privacy_rows(now).len() };
    let privacy =
        (rows > 0).then(|| next(18.0 + rows as f32 * PRIVACY_ROW + (rows - 1) as f32 * 4.0));
    let (sections, ids) = shown_or_all(s, now, editing);
    let off = hidden(s, now.bluetooth_radio.is_some(), now.mobile_radio.is_some());
    let is_shown = |id: &str| !off.iter().any(|h| h == id);
    let (mut edits, mut empty_media) = (vec![], None);
    let all: Vec<_> = ids
        .into_iter()
        .filter_map(|id| tile(id, st, s).map(|tile| (id, tile)))
        .collect();
    let (mut tiles, mut sound, mut light, mut battery) = (vec![], None, None, None);
    let (mut media, mut power, mut combined) = (None, None, None);
    let both = !editing
        && sections.contains(&"power")
        && sections.contains(&"battery")
        && st.power.is_some()
        && now.battery.is_some();
    for section in sections {
        match section {
            "tiles" if !all.is_empty() => {
                let lines = all.len().div_ceil(2) as f32;
                let r = next(lines * TILE + (lines - 1.0) * TILE_GAP);
                let w = (r.w - TILE_GAP) / 2.0;
                tiles.clear();
                for (n, (id, tile)) in all.iter().enumerate() {
                    let (col, line) = ((n % 2) as f32, (n / 2) as f32);
                    let at = Rect::new(
                        r.x + col * (w + TILE_GAP),
                        r.y + line * (TILE + TILE_GAP),
                        w,
                        TILE,
                    );
                    tiles.push((*id, tile.clone(), at));
                    if editing {
                        edits.push((*id, at, is_shown(id)));
                    }
                }
            }
            "power" | "battery" if both => {
                if combined.is_none() {
                    combined = Some(next(COMBINED));
                }
            }
            "sound" if now.sound.is_some() => sound = Some(next(SOUND)),
            "battery" if now.battery.is_some() => battery = Some(next(BATTERY)),
            "brightness" if !on_bar(s, "brightness") => match (st.light, st.auto_light) {
                (Some(_), _) => light = Some(next(LIGHT)),
                // only the switch of the automatic brightness
                (None, Some(_)) => light = Some(next(LIGHT_TITLE)),
                _ => {}
            },
            "media" if st.media.is_some() => {
                media = st.media.as_ref().map(|m| next(m.height()));
            }
            // nothing plays: an empty part to move or hide
            "media" if editing => empty_media = Some(next(48.0)),
            "power" if st.power.is_some() && !on_bar(s, "power") => power = Some(next(POWER)),
            _ => {}
        }
        let placed = match section {
            "sound" => sound,
            "battery" => battery,
            "brightness" => light,
            "media" => media.or(empty_media),
            "power" => power,
            _ => None,
        };
        if let (true, Some(r)) = (editing, placed) {
            edits.push((section, r, is_shown(section)));
        }
    }
    let settings = Rect::new(PAD + inner_w - 170.0, y, 170.0, FOOTER);
    let edit = Rect::new(PAD, y, if editing { 96.0 } else { 36.0 }, FOOTER);
    Frame {
        height: y + FOOTER + PAD,
        privacy,
        tiles,
        sound,
        light,
        media,
        power,
        battery,
        combined,
        edits,
        empty_media,
        edit,
        settings,
    }
}

impl Clone for Tile {
    fn clone(&self) -> Tile {
        Tile {
            name: self.name.clone(),
            state: self.state.clone(),
            ..*self
        }
    }
}

pub struct Control {
    me: RefCell<Weak<Control>>,
    window: Rc<Window>,
    /// The side of its point it opens to (the side of the dock).
    side: std::cell::Cell<ui::anchor::Side>,
    watch: Rc<Watch>,
    settings: RefCell<Settings>,
    state: RefCell<State>,
    back: RefCell<Option<Layer>>,
    /// The bottom middle of the window on the screen.
    at: Cell<POINT>,
    hot: Cell<Option<Spot>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<Spot>,
    editing: Cell<bool>,
    /// The quick button or part being dragged while editing.
    edit_drag: Cell<Option<&'static str>>,
    /// Writes a change of the settings (the dock owns them).
    on_change: RefCell<Option<Change>>,
    /// Taller than the monitor: how far it is scrolled, and how much of it is seen.
    scroll: Cell<f32>,
    visible: Cell<f32>,
    /// Where the window is now (also in the middle of growing), the growing itself, and the height and scale of the
    /// surface (made once as tall as the monitor allows, so another height only moves the window).
    shown: Cell<Option<windows::Win32::Foundation::RECT>>,
    growing: Cell<Option<Grow>>,
    surface: Cell<(f32, f32)>,
    /// The slider dragged now and its level.
    dragged: Cell<Option<(Spot, f32)>>,
    /// The brightness read on a thread of its own when the window opens.
    light_came: Arc<Mutex<Option<LightNow>>>,
    /// The brightness to set when the slider settles.
    light_wish: Cell<Option<u8>>,
    media_came: Arc<Mutex<Option<Option<system::media::Media>>>>,
    /// Seconds while the window is open, for reading what plays again.
    media_ticks: Cell<u32>,
    /// The app of the player the user picked; else the current one of Windows.
    chosen: RefCell<Option<String>>,
    power_came: Arc<Mutex<Option<Option<PowerMode>>>>,
    /// The page shown instead of the main one.
    page: RefCell<Option<SoundPage>>,
    wifi: RefCell<Option<wifi::Page>>,
    bluetooth: RefCell<Option<bluetooth::Page>>,
    devices_came: Arc<Mutex<Option<SoundPage>>>,
    awake: Cell<bool>,
    /// The level the battery saver started at before it was turned on here.
    saver_level: Arc<Mutex<u32>>,
    saver_done: Arc<std::sync::atomic::AtomicBool>,
    shutdown_at: Cell<Option<std::time::SystemTime>>,
    /// Writes `PlannedShutdown` into the settings (the dock owns them).
    on_planned: RefCell<Option<Save>>,
    list: RefCell<Option<list::Page>>,
    /// The last place of the mouse.
    mouse: Cell<(f32, f32)>,
}

impl Control {
    /// The side of its point it opens to: away from the dock.
    pub fn set_side(&self, side: ui::anchor::Side) {
        self.side.set(side);
    }

    /// Where `PlannedShutdown` goes, and the shutdown planned before the dock started (`PlannedShutdown`): one from
    /// before the start of Windows or already past is forgotten.
    pub fn restore_shutdown(&self, text: &str, save: impl Fn(String) + 'static) {
        use std::time::{Duration, SystemTime};
        // SAFETY: a plain call.
        let up = Duration::from_millis(unsafe {
            windows::Win32::System::SystemInformation::GetTickCount64()
        });
        let now = SystemTime::now();
        let at = list::planned(text, now, now - up);
        self.shutdown_at.set(at);
        if at.is_none() && !text.is_empty() {
            save(String::new());
        }
        *self.on_planned.borrow_mut() = Some(Box::new(save));
    }

    fn planned(&self, text: String) {
        if let Some(save) = &*self.on_planned.borrow() {
            save(text);
        }
    }

    pub fn new(ui: &Rc<Ui>, watch: Rc<Watch>) -> Result<Rc<Control>> {
        let control = Rc::new(Control {
            me: RefCell::default(),
            window: Window::new(ui, "Control center", WindowKind::Popup)?,
            side: Default::default(),
            watch,
            settings: RefCell::default(),
            state: RefCell::default(),
            back: RefCell::default(),
            at: Cell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            editing: Cell::default(),
            edit_drag: Cell::default(),
            on_change: RefCell::default(),
            scroll: Cell::default(),
            visible: Cell::default(),
            shown: Cell::default(),
            growing: Cell::default(),
            surface: Cell::default(),
            dragged: Cell::default(),
            light_came: Arc::default(),
            light_wish: Cell::default(),
            media_came: Arc::default(),
            media_ticks: Cell::default(),
            chosen: RefCell::default(),
            power_came: Arc::default(),
            page: RefCell::default(),
            wifi: RefCell::default(),
            bluetooth: RefCell::default(),
            devices_came: Arc::default(),
            awake: Cell::default(),
            saver_level: Arc::new(Mutex::new(20)),
            saver_done: Arc::default(),
            shutdown_at: Cell::default(),
            on_planned: RefCell::default(),
            list: RefCell::default(),
            mouse: Cell::default(),
        });
        *control.me.borrow_mut() = Rc::downgrade(&control);
        let weak: Weak<Control> = Rc::downgrade(&control);
        control.window.set_handler(weak);
        Ok(control)
    }

    fn read(&self) {
        let (light, auto_light, media, power) = {
            let st = self.state.borrow();
            (st.light, st.auto_light, st.media.clone(), st.power)
        };
        let vpn_profiles = system::vpn::profiles();
        *self.state.borrow_mut() = State {
            status: self.watch.last(),
            awake: self.awake.get(),
            shutdown_at: self.shutdown_at.get(),
            airplane: system::quick::airplane(),
            night: system::quick::night_light(),
            vpn: system::vpn::active(&vpn_profiles),
            vpn_profiles: !vpn_profiles.is_empty(),
            sticky: system::access::sticky_keys(),
            filter: system::access::filter_keys(),
            light,
            auto_light,
            media,
            power,
            editing: self.editing.get(),
        };
    }

    /// The power mode, about 100 ms to ask.
    fn read_power(&self) {
        let (into, waker) = (self.power_came.clone(), self.window.waker());
        std::thread::spawn(move || {
            let mode = system::power::mode();
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(mode);
            waker.wake();
        });
    }

    fn take_power(&self) -> bool {
        let came = self
            .power_came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(mode) = came else { return false };
        let mut st = self.state.borrow_mut();
        let changed = st.power != mode;
        st.power = mode;
        changed
    }

    /// What plays, slow to ask: the card comes when it is known.
    fn read_media(&self) {
        let (into, waker) = (self.media_came.clone(), self.window.waker());
        let chosen = self.chosen.borrow().clone();
        std::thread::spawn(move || {
            let media = system::media::now(chosen.as_deref());
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(media);
            waker.wake();
        });
    }

    fn take_media(&self) -> bool {
        let came = self
            .media_came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(media) = came else { return false };
        let scale = self.window.scale();
        let icon = |key: &Option<String>, size: f32| {
            let px = (size * scale).round() as u32;
            key.as_deref()
                .and_then(|k| shell_icon(k, px).ok())
                .map(Rc::new)
        };
        // the player picked ended: back to the current one of Windows
        let mut chosen = self.chosen.borrow_mut();
        let gone = |c: &String| !media.iter().flat_map(|m| &m.players).any(|p| p.app == *c);
        if chosen.as_ref().is_some_and(gone) {
            *chosen = None;
        }
        drop(chosen);
        let playing = media.map(|media| {
            let (app, key) = media_app(&media.app);
            let players = match media.players.len() {
                0 | 1 => vec![],
                _ => media
                    .players
                    .iter()
                    .map(|p| {
                        let (name, key) = media_app(&p.app);
                        (name, icon(&key, 16.0))
                    })
                    .collect(),
            };
            Playing {
                read_at: std::time::Instant::now(),
                players,
                picture: media
                    .picture
                    .as_deref()
                    .and_then(|b| Pixels::decode(b).ok())
                    .map(Rc::new),
                icons: (icon(&key, 32.0), icon(&key, 16.0)),
                app,
                media,
            }
        });
        let mut st = self.state.borrow_mut();
        // the position goes on by itself (drawn every second): a change is another song, picture or player
        let key = |m: &system::media::Media| {
            (
                m.title.clone(),
                m.artist.clone(),
                m.app.clone(),
                m.playing,
                m.picture.clone(),
                m.players.clone(),
                m.timeline.map(|t| (t.length.round() as i64, t.can_seek)),
            )
        };
        let changed =
            st.media.as_ref().map(|p| key(&p.media)) != playing.as_ref().map(|p| key(&p.media));
        st.media = playing;
        changed
    }

    /// The brightness, slow to read: the window comes at once, the card when it is known.
    fn read_light(&self) {
        let (into, waker) = (self.light_came.clone(), self.window.waker());
        std::thread::spawn(move || {
            let light = (system::brightness::get(), system::brightness::auto());
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(light);
            waker.wake();
        });
    }

    fn take_light(&self) -> bool {
        let came = self
            .light_came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some((light, auto)) = came else {
            return false;
        };
        let mut st = self.state.borrow_mut();
        let changed = (st.light, st.auto_light) != (light, auto);
        st.light = light;
        st.auto_light = auto;
        changed
    }

    /// A widget of the top bar: the control center opens at its own page (Monitors, Scheduled shutdown, Cast).
    pub fn toggle_with(&self, at: POINT, settings: &Settings, id: &str) -> Result<()> {
        self.toggle(at, settings)?;
        if self.window.visible() {
            match id {
                "display" => self.show_list(Some(list::Kind::Monitors)),
                "awake" => self.show_list(Some(list::Kind::Awake)),
                "cast" => self.show_list(Some(list::Kind::Cast)),
                _ => {}
            }
        }
        Ok(())
    }

    pub fn shown(&self) -> bool {
        self.window.visible()
    }

    /// Above the point of the screen (pixels).
    pub fn toggle(&self, at: POINT, settings: &Settings) -> Result<()> {
        self.scroll.set(0.0);
        if self.window.visible() {
            self.window.hide();
            return Ok(());
        }
        *self.settings.borrow_mut() = settings.clone();
        self.at.set(at);
        self.hot.set(None);
        self.dragged.set(None);
        *self.page.borrow_mut() = None;
        *self.wifi.borrow_mut() = None;
        *self.bluetooth.borrow_mut() = None;
        *self.list.borrow_mut() = None;
        FLOOR.set(0.0);
        self.fade.set_speed(self.window.ui().speed());
        self.fade.reset(None);
        self.window.timer(SECOND_TIMER, 1000);
        self.read();
        self.read_light();
        self.read_media();
        self.read_power();
        self.place()?;
        let ui = self.window.ui();
        let scale = self.window.scale();
        let from = self.side.get().come_from(24.0 * scale);
        // the whole window with its glass, frame and shadow, as the flyouts of Windows 11
        self.window
            .show_coming((from.X, from.Y), 220.0 * ui.speed(), false);
        self.window.activate();
        Ok(())
    }

    /// Windows told a change: the sound, the network, a radio.
    pub fn refresh(&self) -> Result<()> {
        if !self.window.visible() {
            return Ok(());
        }
        let before = self.height();
        self.read();
        // the radio switched elsewhere (a key of the keyboard, Settings)
        let radio = self.state.borrow().status.wifi_radio;
        if let Some(page) = self.wifi.borrow_mut().as_mut() {
            page.follow(radio);
        }
        let radio = self.state.borrow().status.bluetooth_radio;
        if let Some(page) = self.bluetooth.borrow_mut().as_mut() {
            page.follow(radio);
        }
        // not while a slider moves: each step of it is a change
        if self.page.borrow().is_some() && self.dragged.get().is_none() {
            self.read_devices();
        }
        if self.height() == before {
            self.redraw()
        } else {
            self.place()
        }
    }

    /// Its height for its content, the bottom where it was.
    fn place(&self) -> Result<()> {
        let at = self.at.get();
        let (work, scale) = monitor_work_area(Some(at));
        let gap = (10.0 * scale) as i32;
        let side = self.side.get();
        // taller than the monitor: it scrolls
        let room = (side.room(at, work, gap) as f32 / scale).max(120.0);
        // as the quick settings of Windows 11: a page is at least as tall as the main view it replaced and grows with
        // its content up to `PAGE_MOST`, then it scrolls; the window grows and shrinks smoothly from the edge it
        // stands on, the content going with its top (moved apart from the window it shook) (the user, 2026-12-07)
        let height = match floor() {
            f if f > 0.0 => {
                let most = room.min(PAGE_MOST.max(f));
                self.height().clamp(f.min(most), most)
            }
            _ => self.height().min(room),
        };
        self.visible.set(height);
        let most = (self.height() - height).max(0.0);
        self.scroll.set(self.scroll.get().clamp(0.0, most));
        let (w, h) = (
            (WIDTH * scale).round() as i32,
            (height * scale).round() as i32,
        );
        let rect = side.rect(at, w, h, work, gap);
        // one surface as tall as the room: another height only moves the window (a new surface each time blinked)
        let (tall, made_for) = self.surface.get();
        if self.back.borrow().is_none() || made_for != scale || tall < height {
            let ui = self.window.ui();
            let back = Layer::new(ui, WIDTH, room.max(height), scale)?;
            *self.back.borrow_mut() = Some(back);
            self.surface.set((room.max(height), scale));
            // drawn before it is shown
            self.redraw()?;
            self.window.clear()?;
            if let Some(back) = &*self.back.borrow() {
                self.window.add(&back.visual()?)?;
            }
        } else {
            self.redraw()?;
        }
        let shown = self.shown.get().filter(|_| self.window.visible());
        let speed = self.window.ui().speed();
        match shown {
            // the same place and size (a network unfolded the same height): nothing moves
            Some(now) if now == rect && self.growing.get().is_none() => Ok(()),
            // only the height changes: it grows or shrinks smoothly from the edge it stands on
            Some(now)
                if speed > 0.0
                    && now.left == rect.left
                    && now.right == rect.right
                    && (now.bottom == rect.bottom || now.top == rect.top) =>
            {
                if self.growing.get().is_some_and(|g| g.to == rect) {
                    return Ok(());
                }
                self.growing.set(Some(Grow::new(now, rect)));
                self.window.timer(GROW_TIMER, ui::fade::FRAME_MS);
                Ok(())
            }
            _ => {
                self.growing.set(None);
                self.window.stop_timer(GROW_TIMER);
                self.shown.set(Some(rect));
                self.window.place(rect);
                Ok(())
            }
        }
    }

    /// A frame of the window growing or shrinking: `GROW_MS` with a soft stop.
    fn grow_step(&self) -> Result<()> {
        let Some(g) = self.growing.get() else {
            self.window.stop_timer(GROW_TIMER);
            return Ok(());
        };
        let (r, done) = g.at(self.window.ui().speed());
        if self.shown.get() != Some(r) {
            self.shown.set(Some(r));
            self.window.place(r);
        }
        if done {
            self.growing.set(None);
            self.window.stop_timer(GROW_TIMER);
        }
        Ok(())
    }

    fn frame(&self) -> Frame {
        frame(&self.settings.borrow(), &self.state.borrow())
    }

    fn height(&self) -> f32 {
        if let Some(page) = &*self.list.borrow() {
            return page.height(self.window.ui().gfx());
        }
        if let Some(page) = &*self.bluetooth.borrow() {
            return page.height(self.window.ui().gfx());
        }
        if let Some(page) = &*self.wifi.borrow() {
            return page.height(self.window.ui().gfx());
        }
        match &*self.page.borrow() {
            Some(page) => page_frame(page).height,
            None => self.frame().height,
        }
    }

    /// The devices for the page of the sound.
    fn read_devices(&self) {
        let (into, waker) = (self.devices_came.clone(), self.window.waker());
        std::thread::spawn(move || {
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(read_page());
            waker.wake();
        });
    }

    fn take_devices(&self) -> bool {
        let came = self
            .devices_came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let mut page = self.page.borrow_mut();
        match (came, page.as_mut()) {
            (Some(mut came), Some(page)) => {
                let px = (16.0 * self.window.scale()).round() as u32;
                let icon = |a: &system::sound::AppSound| {
                    let program = a.program.as_deref()?;
                    shell_icon(program, px).ok().map(Arc::new)
                };
                came.icons = came.apps.iter().map(icon).collect();
                *page = came;
                true
            }
            _ => false,
        }
    }

    fn show_wifi(&self, on: bool) {
        self.scroll.set(0.0);
        let slide = self.leaving(on);
        let radio = self.state.borrow().status.wifi_radio;
        *self.wifi.borrow_mut() = on.then(|| wifi::Page::new(self.window.waker(), radio));
        self.hot.set(None);
        if let Err(err) = self.place() {
            crate::diag::error("control center", &err.to_string());
        }
        self.slide_in(slide);
    }

    /// The main view is shown (no page).
    fn on_main(&self) -> bool {
        self.page.borrow().is_none()
            && self.wifi.borrow().is_none()
            && self.bluetooth.borrow().is_none()
            && self.list.borrow().is_none()
    }

    /// Before a page opens (`to_page`) or the main view comes back: the floor of the page; the side to slide in from
    /// (true = from the right, a page; false = from the left, the main view), none when nothing slides.
    fn leaving(&self, to_page: bool) -> Option<bool> {
        if to_page {
            if !self.on_main() {
                return None;
            }
            FLOOR.set(self.frame().height);
            Some(true)
        } else {
            FLOOR.set(0.0);
            Some(false)
        }
    }

    /// The new view slides in from the side it comes from (HeMiDock `Motion.Slide`: 22 points, 170 ms).
    fn slide_in(&self, forward: Option<bool>) {
        let Some(forward) = forward else { return };
        if !self.window.visible() {
            return;
        }
        let ui = self.window.ui();
        let d = 22.0 * self.window.scale();
        let from = Vector2 {
            X: if forward { d } else { -d },
            Y: 0.0,
        };
        if let Ok(content) = self.window.content().cast() {
            let _ = motion::come_in(&content, from, Vector2::default(), 170.0 * ui.speed());
        }
    }

    fn list_now(&self) -> list::Now {
        list::Now {
            awake: self.awake.get(),
            shutdown_at: self.shutdown_at.get(),
            topology: system::display::topology(),
        }
    }

    fn show_list(&self, kind: Option<list::Kind>) {
        self.scroll.set(0.0);
        let slide = self.leaving(kind.is_some());
        let page = kind.map(|k| list::Page::new(k, self.list_now(), self.window.waker()));
        *self.list.borrow_mut() = page;
        self.hot.set(None);
        if let Err(err) = self.place() {
            crate::diag::error("control center", &err.to_string());
        }
        self.slide_in(slide);
    }

    fn list_click(&self, spot: list::Spot) {
        match spot {
            list::Spot::Back => return self.show_list(None),
            list::Spot::Footer => {
                let page = self
                    .list
                    .borrow()
                    .as_ref()
                    .and_then(list::Page::footer_page);
                if let Some(page) = page {
                    self.open(page);
                }
                return;
            }
            _ => {}
        }
        let ask = match self.list.borrow_mut().as_mut() {
            Some(page) => page.click(spot),
            None => return,
        };
        let act = match ask {
            list::Ask::Nothing => return,
            list::Ask::Again => return self.place().unwrap_or_default(),
            list::Ask::Act(act) => act,
        };
        match act {
            list::Act::Topology(top) => {
                system::display::set_topology(top);
                // the screens need a moment to switch
                let waker = self.window.waker();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(2500));
                    waker.wake();
                });
            }
            list::Act::Awake(on) => {
                self.awake.set(on);
                system::power::keep_awake(on);
            }
            list::Act::ShutdownIn(minutes) => {
                system::power::shutdown_in(u64::from(minutes) * 60);
                let at = std::time::SystemTime::now()
                    + std::time::Duration::from_secs(u64::from(minutes) * 60);
                self.shutdown_at.set(Some(at));
                self.planned(list::planned_text(std::time::SystemTime::now(), at));
            }
            list::Act::CancelShutdown => {
                system::power::cancel_shutdown();
                self.shutdown_at.set(None);
                self.planned(String::new());
            }
            list::Act::Cast => {
                self.close();
                shell::keys::tap(&[VK_LWIN, VK_K]);
                return;
            }
            list::Act::Custom => {}
        }
        self.read();
        let now = self.list_now();
        if let Some(page) = self.list.borrow_mut().as_mut() {
            page.set_now(now);
        }
        if let Err(err) = self.place() {
            crate::diag::error("control center", &err.to_string());
        }
    }

    fn show_bluetooth(&self, on: bool) {
        self.scroll.set(0.0);
        let slide = self.leaving(on);
        let radio = self.state.borrow().status.bluetooth_radio;
        *self.bluetooth.borrow_mut() = on.then(|| bluetooth::Page::new(self.window.waker(), radio));
        self.hot.set(None);
        if let Err(err) = self.place() {
            crate::diag::error("control center", &err.to_string());
        }
        self.slide_in(slide);
    }

    fn bluetooth_click(&self, spot: bluetooth::Spot) {
        if spot == bluetooth::Spot::Back {
            return self.show_bluetooth(false);
        }
        let ask = match self.bluetooth.borrow_mut().as_mut() {
            Some(page) => page.click(spot),
            None => return,
        };
        match ask {
            bluetooth::Ask::Nothing => {}
            bluetooth::Ask::Again => {
                if let Err(err) = self.place() {
                    crate::diag::error("control center", &err.to_string());
                }
            }
            bluetooth::Ask::Settings => self.open("ms-settings:bluetooth"),
            bluetooth::Ask::Radio(on) => {
                self.watch.set_radio(Radio::Bluetooth, on);
                if let Some(page) = self.bluetooth.borrow_mut().as_mut() {
                    page.switched(on, true);
                }
            }
        }
    }

    fn wifi_click(&self, spot: wifi::Spot) {
        match spot {
            wifi::Spot::Back => return self.show_wifi(false),
            wifi::Spot::Footer => return self.open("ms-settings:network-wifi"),
            wifi::Spot::Status => return self.open("ms-settings:privacy-location"),
            _ => {}
        }
        let before = self.height();
        {
            let mut page = self.wifi.borrow_mut();
            let Some(page) = page.as_mut() else { return };
            if page.click(spot) {
                let on = page.radio != Some(true);
                self.watch.set_radio(Radio::Wifi, on);
                page.switched(on);
                page.switched_here();
            }
        }
        let done = if self.height() == before {
            self.redraw()
        } else {
            self.place()
        };
        if let Err(err) = done {
            crate::diag::error("control center", &err.to_string());
        }
    }

    fn show_page(&self, page: Option<SoundPage>) {
        self.scroll.set(0.0);
        let going = page.is_some();
        let slide = self.leaving(going);
        *self.page.borrow_mut() = page;
        self.hot.set(None);
        if going {
            self.read_devices();
        }
        if let Err(err) = self.place() {
            crate::diag::error("control center", &err.to_string());
        }
        self.slide_in(slide);
    }

    fn paint_page(&self, p: &Painter, page: &SoundPage, c: &Palette) {
        let f = page_frame(page);
        let hot = self.fade.hover();
        let lit = |spot: Spot, r: Rect| {
            hot.fill(p, spot, r, 4.0, c.hover);
        };
        let dragged = self.dragged.get();
        lit(Spot::Back, f.back);
        p.glyph('\u{E72B}', f.back, 14.0, c.text);
        let title = Rect::new(f.back.x + f.back.w + 8.0, PAD, 200.0, 32.0);
        p.text(t("Sound"), title, PAGE_TITLE, c.text);
        let card = |r: Rect| {
            p.fill(r, 8.0, card_fill(c));
            p.outline(r, 8.0, card_stroke(c));
        };
        let slider = |mute: Rect,
                      mute_spot: Spot,
                      slider: Rect,
                      value: Rect,
                      spot: Spot,
                      level: f32,
                      muted: bool| {
            let level = match dragged {
                Some((s, v)) if s == spot => v,
                _ => level,
            };
            lit(mute_spot, mute);
            p.glyph(
                crate::status::volume_glyph(level, muted),
                mute,
                15.0,
                c.text,
            );
            paint_slider(p, slider, level, c);
            p.text(
                &format!("{}", (level * 100.0).round() as i32),
                value,
                VALUE,
                c.text,
            );
        };
        let (master, mute, bar, value) = f.master;
        card(master);
        if let Some(level) = self.state.borrow().status.sound {
            slider(
                mute,
                Spot::Mute,
                bar,
                value,
                Spot::Slider,
                level.volume,
                level.muted,
            );
        }
        for (name, r) in &f.cards {
            let head = Rect::new(r.x + 4.0, r.y - 24.0, r.w, 20.0);
            p.text(t(name), head, TILE_NAME, c.text);
            card(*r);
        }
        let inputs_from = page.outputs.len();
        for (n, row) in f.rows.iter().enumerate() {
            let Some(device) = page.device(n) else {
                continue;
            };
            lit(Spot::Choose(n), *row);
            let ink = if device.default {
                accent_ink(c)
            } else {
                c.text
            };
            let glyph = if n < inputs_from {
                '\u{E7F5}'
            } else {
                '\u{E720}'
            };
            p.glyph(glyph, Rect::new(row.x + 8.0, row.y, 26.0, row.h), 15.0, ink);
            let style = if device.default { ROW_ON } else { ROW };
            let text = Rect::new(row.x + 44.0, row.y, row.w - 44.0 - 30.0, row.h);
            p.text(&logic::sound::shown(&device.name), text, style, c.text);
            if device.default {
                let check = Rect::new(row.x + row.w - 28.0, row.y, 20.0, row.h);
                p.glyph('\u{E73E}', check, 12.0, accent_ink(c));
            }
        }
        if let (Some((mute, bar, value)), Some(level)) =
            (f.microphone, self.state.borrow().status.microphone)
        {
            let volume = match dragged {
                Some((Spot::MicVolume, v)) => v,
                _ => level.volume,
            };
            lit(Spot::Microphone, mute);
            let glyph = if level.muted { '\u{F781}' } else { '\u{E720}' };
            p.glyph(glyph, mute, 15.0, c.text);
            paint_slider(p, bar, volume, c);
            p.text(
                &format!("{}", (volume * 100.0).round() as i32),
                value,
                VALUE,
                c.text,
            );
        }
        if let Some(r) = f.empty {
            p.text(t("No app is playing sound"), r, ROW, c.text2);
        }
        for (n, (app, parts)) in page.apps.iter().zip(&f.apps).enumerate() {
            match page.icons.get(n).and_then(Option::as_ref) {
                Some(icon) => p.picture(icon, parts.icon),
                None => {
                    let glyph = if app.system() { '\u{E7F5}' } else { '\u{E8D6}' };
                    p.glyph(glyph, parts.icon, 13.0, c.text);
                }
            }
            let name = if app.system() {
                t("System sounds")
            } else {
                &app.name
            };
            p.text(name, parts.name, ROW, c.text);
            let (mute, bar, value) = (parts.mute, parts.slider, parts.value);
            slider(
                mute,
                Spot::AppMute(n),
                bar,
                value,
                Spot::AppVolume(n),
                app.volume,
                app.muted,
            );
        }
        lit(Spot::SoundSettings, f.footer);
        let link = Rect::new(f.footer.x, f.footer.y, f.footer.w - 30.0, f.footer.h);
        p.text(t("More sound settings"), link, LINK, c.text2);
        let gear = Rect::new(f.footer.x + f.footer.w - 26.0, f.footer.y, 20.0, f.footer.h);
        p.glyph('\u{E9E9}', gear, 14.0, c.text2);
    }

    fn under_page(&self, page: &SoundPage, x: f32, y: f32) -> Option<Spot> {
        let f = page_frame(page);
        let inside = |r: &Rect| r.contains(x, y);
        if inside(&f.back) {
            return Some(Spot::Back);
        }
        let (_, mute, slider, _) = f.master;
        if inside(&mute) {
            return Some(Spot::Mute);
        }
        if inside(&slider) {
            return Some(Spot::Slider);
        }
        if let Some(n) = f.rows.iter().position(inside) {
            return Some(Spot::Choose(n));
        }
        if let Some((mute, slider, _)) = f.microphone {
            if inside(&mute) {
                return Some(Spot::Microphone);
            }
            if inside(&slider) {
                return Some(Spot::MicVolume);
            }
        }
        for (n, parts) in f.apps.iter().enumerate() {
            if inside(&parts.mute) {
                return Some(Spot::AppMute(n));
            }
            if inside(&parts.slider) {
                return Some(Spot::AppVolume(n));
            }
        }
        inside(&f.footer).then_some(Spot::SoundSettings)
    }

    /// The apps of the mixer changed: a new volume or mute, at once on the page, a moment later in Windows.
    fn set_app(&self, n: usize, volume: Option<f32>, muted: Option<bool>) {
        let name = {
            let mut page = self.page.borrow_mut();
            let Some(app) = page.as_mut().and_then(|p| p.apps.get_mut(n)) else {
                return;
            };
            if let Some(volume) = volume {
                app.volume = volume;
            }
            if let Some(muted) = muted {
                app.muted = muted;
            }
            app.name.clone()
        };
        std::thread::spawn(move || system::sound::set_app(&name, volume, muted));
    }

    fn redraw(&self) -> Result<()> {
        let back = self.back.borrow();
        let Some(back) = back.as_ref() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let c = ui.palette();
        let scroll = self.scroll.get();
        self.fade.follow(self.hot.get());
        back.draw(ui, |p| p.at(0.0, -scroll, |p| self.paint_view(p, &c)))?;
        // the highlight still changing: drawn again in a moment
        if self.fade.running() || ui::fade::knobs_running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        Ok(())
    }

    /// The page shown or the main view, from its top.
    fn paint_view(&self, p: &Painter, c: &Palette) {
        let c = *c;
        let hover = self.fade.hover();
        if let Some(page) = &*self.list.borrow() {
            let hot = hover.map(|s| match s {
                Spot::List(s) => Some(s),
                _ => None,
            });
            let dragged = match self.dragged.get() {
                Some((Spot::List(_), v)) => Some(v),
                _ => None,
            };
            return page.paint(p, &c, hot, dragged);
        }
        if let Some(page) = &*self.bluetooth.borrow() {
            let hot = hover.map(|s| match s {
                Spot::Bluetooth(s) => Some(s),
                _ => None,
            });
            return page.paint(p, &c, hot);
        }
        if let Some(page) = &*self.wifi.borrow() {
            let hot = hover.map(|s| match s {
                Spot::Wifi(s) => Some(s),
                _ => None,
            });
            return page.paint(p, &c, hot);
        }
        if let Some(page) = self.page.borrow().clone() {
            return self.paint_page(p, &page, &c);
        }
        let f = self.frame();
        self.paint(p, &f, &c)
    }

    /// A picture without showing the window, for comparing.
    #[cfg(test)]
    pub fn picture(
        &self,
        settings: &Settings,
        status: Status,
        c: &Palette,
        back: Color,
    ) -> Result<Pixels> {
        *self.settings.borrow_mut() = settings.clone();
        *self.state.borrow_mut() = State {
            status,
            light: Some(70),
            auto_light: Some(false),
            editing: self.editing.get(),
            power: Some(PowerMode::Balanced),
            media: Some(Playing {
                media: system::media::Media {
                    title: "Bohemian Rhapsody".into(),
                    artist: "Queen".into(),
                    app: "Spotify.exe".into(),
                    playing: true,
                    picture: None,
                    timeline: Some(system::media::Timeline {
                        position: 125.0,
                        length: 354.0,
                        can_seek: true,
                    }),
                    players: vec![
                        system::media::Player {
                            app: "Spotify.exe".into(),
                            playing: true,
                        },
                        system::media::Player {
                            app: "Brave".into(),
                            playing: false,
                        },
                    ],
                },
                picture: None,
                app: "Spotify".into(),
                icons: (None, None),
                read_at: std::time::Instant::now(),
                players: vec![("Spotify".into(), None), ("YouTube".into(), None)],
            }),
            ..State::default()
        };
        self.hot.set(Some(Spot::Tile("net")));
        self.fade.reset(self.hot.get());
        let f = self.frame();
        let gfx = self.window.ui().gfx();
        gfx.off_screen(WIDTH, f.height, 1.5, back, |p| self.paint(p, &f, c))
    }

    /// The pictures show the editing with the pencil, or not.
    #[cfg(test)]
    pub fn set_editing(&self, on: bool) {
        self.editing.set(on);
    }

    /// A picture of the page of the Wi-Fi with sample networks, one unfolded with a wrong key.
    #[cfg(test)]
    pub fn wifi_picture(&self, c: &Palette, back: Color) -> Result<Pixels> {
        let mut page = wifi::Page::sample(self.window.waker());
        page.type_key("heslo123");
        let gfx = self.window.ui().gfx();
        let h = page.height(gfx);
        let hot = Hover::at(Some(wifi::Spot::Row(1)));
        gfx.off_screen(WIDTH, h, 1.5, back, |p| page.paint(p, c, hot))
    }

    /// A picture of a list page with a sample state.
    #[cfg(test)]
    pub fn list_picture(&self, awake: bool, c: &Palette, back: Color) -> Result<Pixels> {
        let kind = if awake {
            list::Kind::Awake
        } else {
            list::Kind::Monitors
        };
        let page = list::Page::sample(kind, self.window.waker());
        let gfx = self.window.ui().gfx();
        let h = page.height(gfx);
        let hot = Hover::at(Some(list::Spot::Row(2)));
        gfx.off_screen(WIDTH, h, 1.5, back, |p| page.paint(p, c, hot, None))
    }

    /// A picture of the page of Bluetooth with sample devices.
    #[cfg(test)]
    pub fn bluetooth_picture(&self, c: &Palette, back: Color) -> Result<Pixels> {
        let page = bluetooth::Page::sample(self.window.waker());
        let gfx = self.window.ui().gfx();
        let h = page.height(gfx);
        let hot = Hover::at(Some(bluetooth::Spot::Device(1)));
        gfx.off_screen(WIDTH, h, 1.5, back, |p| page.paint(p, c, hot))
    }

    /// The page of Bluetooth while a device found nearby asks to compare its PIN.
    #[cfg(test)]
    pub fn pairing_picture(&self, c: &Palette, back: Color) -> Result<Pixels> {
        let page = bluetooth::Page::sample_pairing(self.window.waker());
        let gfx = self.window.ui().gfx();
        let h = page.height(gfx);
        gfx.off_screen(WIDTH, h, 1.5, back, |p| page.paint(p, c, Hover::default()))
    }

    /// A picture of the page of the sound with sample devices.
    #[cfg(test)]
    pub fn page_picture(&self, c: &Palette, back: Color) -> Result<Pixels> {
        use system::sound::Device;
        let device = |name: &str, default: bool| Device {
            id: name.into(),
            name: name.into(),
            default,
        };
        let page = SoundPage {
            outputs: vec![
                device("4 - LG HDR 4K (AMD High Definition Audio Device)", true),
                device("Sluchátka (WH-1000XM4)", false),
            ],
            inputs: vec![device("Mikrofon (Realtek(R) Audio)", true)],
            apps: vec![
                system::sound::AppSound {
                    name: String::new(),
                    program: None,
                    volume: 1.0,
                    muted: false,
                },
                system::sound::AppSound {
                    name: "Spotify".into(),
                    program: None,
                    volume: 0.4,
                    muted: false,
                },
            ],
            icons: vec![],
        };
        self.hot.set(Some(Spot::Choose(1)));
        self.fade.reset(self.hot.get());
        let h = page_frame(&page).height;
        let gfx = self.window.ui().gfx();
        gfx.off_screen(WIDTH, h, 1.5, back, |p| self.paint_page(p, &page, c))
    }

    fn paint(&self, p: &Painter, f: &Frame, c: &Palette) {
        let st = self.state.borrow();
        let now = &st.status;
        let hot = self.fade.hover();
        let lit = |spot: Spot, r: Rect| {
            hot.fill(p, spot, r, 4.0, c.hover);
        };
        let card = |r: Rect| {
            p.fill(r, 8.0, card_fill(c));
            p.outline(r, 8.0, card_stroke(c));
        };
        if let Some(r) = f.privacy {
            card(r);
            lit(Spot::Privacy, r);
            let mut y = r.y + 8.0;
            for (glyph, text) in privacy_rows(now) {
                p.glyph(
                    glyph,
                    Rect::new(r.x + 12.0, y, 16.0, PRIVACY_ROW),
                    15.0,
                    c.caution,
                );
                p.text(
                    &text,
                    Rect::new(r.x + 38.0, y, r.w - 50.0, PRIVACY_ROW),
                    ROW,
                    c.text,
                );
                y += PRIVACY_ROW + 4.0;
            }
        }
        for (id, tile, r) in &f.tiles {
            p.fill(*r, 4.0, c.control);
            p.outline(*r, 4.0, c.control_stroke);
            lit(Spot::Tile(id), *r);
            let circle = Rect::new(r.x + 10.0, r.y + (r.h - 32.0) / 2.0, 32.0, 32.0);
            let (fill, ink) = if tile.on {
                (c.accent, on_accent(c))
            } else {
                (circle_off(c), c.text)
            };
            p.fill(circle, 16.0, fill);
            p.glyph(tile.glyph, circle, 14.0, ink);
            let arrow_w = if tile.arrow.is_some() { 26.0 } else { 0.0 };
            let text_x = circle.x + 42.0;
            let text_w = r.x + r.w - 10.0 - arrow_w - text_x;
            // a long name takes two lines (whole words), the block of both texts stays in the middle
            let state_y = if p.gfx.measure(&tile.name, TILE_NAME) > text_w {
                let name_h = p
                    .gfx
                    .wrapped_height(&tile.name, TILE_NAME, text_w)
                    .min(34.0);
                let top = r.y + ((r.h - name_h - 16.0) / 2.0).max(1.0);
                let name = Rect::new(text_x, top, text_w, name_h);
                p.clip(name, |p| {
                    p.text_wrapped(&tile.name, name, TILE_NAME, c.text)
                });
                top + name_h
            } else {
                let name = Rect::new(text_x, r.y + 8.0, text_w, 18.0);
                p.text(&tile.name, name, TILE_NAME, c.text);
                r.y + 26.0
            };
            p.text(
                &tile.state,
                Rect::new(text_x, state_y, text_w, 16.0),
                SMALL,
                c.text2,
            );
            if tile.arrow.is_some() {
                let a = Rect::new(r.x + r.w - 6.0 - 26.0, r.y + 13.0, 26.0, 26.0);
                lit(Spot::Arrow(id), a);
                p.glyph('\u{E76C}', a, 10.0, c.text);
            }
        }
        if let (Some(r), Some(level)) = (f.sound, now.sound) {
            card(r);
            let s = sound_parts(r);
            p.text(
                t("Sound"),
                Rect::new(r.x + 12.0, s.more.y, 200.0, s.more.h),
                TITLE,
                c.text,
            );
            lit(Spot::SoundMore, s.more);
            p.glyph('\u{E76C}', s.more, 14.0, c.text);
            lit(Spot::Mute, s.mute);
            let volume = match self.dragged.get() {
                Some((Spot::Slider, v)) => v,
                _ => level.volume,
            };
            p.glyph(
                crate::status::volume_glyph(volume, level.muted),
                s.mute,
                15.0,
                c.text,
            );
            paint_slider(p, s.slider, volume, c);
            let shown = format!("{}", (volume * 100.0).round() as i32);
            p.text(&shown, s.value, VALUE, c.text);
            lit(Spot::Device, s.device);
            let name = Rect::new(s.device.x + 4.0, s.device.y, s.device.w - 22.0, s.device.h);
            let output = logic::sound::shown(&now.output_name);
            p.text(&output, name, SMALL, c.text2);
            let w = p.gfx.measure(&output, SMALL).min(name.w);
            let chevron = Rect::new(name.x + w + 6.0, s.device.y, 10.0, s.device.h);
            p.glyph('\u{E70D}', chevron, 9.0, c.text2);
            if let Some(mic) = now.microphone {
                lit(Spot::Microphone, s.microphone);
                let glyph = if mic.muted { '\u{F781}' } else { '\u{E720}' };
                p.glyph(glyph, s.microphone, 14.0, c.text);
            }
            lit(Spot::SoundSettings, s.settings);
            p.glyph('\u{E9E9}', s.settings, 14.0, c.text);
        }
        let auto = self.state.borrow().auto_light;
        if let (Some(r), None) = (f.light, self.state.borrow().light) {
            card(r);
            let title = Rect::new(r.x + 12.0, r.y + 8.0, 200.0, 26.0);
            p.text(t("Display"), title, TITLE, c.text);
            if let Some(on) = auto {
                let switch = auto_switch(r);
                let name = Rect::new(switch.x - 160.0, switch.y - 4.0, 152.0, switch.h + 8.0);
                p.text(t("Automatic"), name, LINK, c.text2);
                wifi::paint_switch(p, switch, on, hot.is(Spot::AutoLight), c);
            }
        }
        if let (Some(r), Some(level)) = (f.light, self.state.borrow().light) {
            card(r);
            p.text(
                t("Display"),
                Rect::new(r.x + 12.0, r.y + 8.0, 200.0, 26.0),
                TITLE,
                c.text,
            );
            if let Some(on) = auto {
                let switch = auto_switch(r);
                let name = Rect::new(switch.x - 160.0, switch.y - 4.0, 152.0, switch.h + 8.0);
                p.text(t("Automatic"), name, LINK, c.text2);
                wifi::paint_switch(p, switch, on, hot.is(Spot::AutoLight), c);
            }
            let (sun, slider, value) = light_parts(r);
            let level = match self.dragged.get() {
                Some((Spot::Light, v)) => v,
                _ => f32::from(level) / 100.0,
            };
            p.glyph('\u{E706}', sun, 15.0, c.text);
            paint_slider(p, slider, level, c);
            p.text(
                &format!("{}", (level * 100.0).round() as i32),
                value,
                VALUE,
                c.text,
            );
        }
        if let (Some(r), Some(playing)) = (f.media, &self.state.borrow().media) {
            card(r);
            let m = media_parts(r, playing);
            match &playing.picture {
                Some(picture) => p.picture_round(picture, m.picture, 6.0),
                None => {
                    p.fill(m.picture, 6.0, c.control);
                    match &playing.icons.0 {
                        Some(icon) => p.picture(icon, m.picture.inset(10.0)),
                        None => p.glyph('\u{E8D6}', m.picture, 22.0, c.text2),
                    }
                }
            }
            let sub = if playing.media.artist.is_empty() {
                &playing.app
            } else {
                &playing.media.artist
            };
            let mid = m.text.y + m.text.h / 2.0;
            p.text(
                &playing.media.title,
                Rect::new(m.text.x, mid - 20.0, m.text.w, 20.0),
                MEDIA_TITLE,
                c.text,
            );
            p.text(
                sub,
                Rect::new(m.text.x, mid + 1.0, m.text.w, 18.0),
                MEDIA_SUB,
                c.text2,
            );
            if let Some(icon) = &playing.icons.1 {
                p.picture(icon, m.app);
            }
            for (command, b) in m.buttons {
                lit(Spot::Media(command), b);
                let glyph = match command {
                    system::media::Command::Previous => '\u{E892}',
                    system::media::Command::Next => '\u{E893}',
                    _ if playing.media.playing => '\u{E769}',
                    _ => '\u{E768}',
                };
                p.glyph(glyph, b, 16.0, c.text);
            }
            if let (Some((slider, times)), Some((at, length))) = (m.timeline, playing.position()) {
                let at = match self.dragged.get() {
                    Some((Spot::Seek, level)) => f64::from(level) * length,
                    _ => at,
                };
                paint_slider(p, slider, (at / length) as f32, c);
                p.text(&clock_text(at), times, TIME, c.text2);
                let left = format!("-{}", clock_text(length - at));
                p.text(&left, times, TIME_LEFT, c.text2);
            }
            if let Some(row) = m.players {
                let shown = playing
                    .media
                    .players
                    .iter()
                    .position(|pl| pl.app == playing.media.app);
                let buttons = player_buttons(p.gfx, row, &playing.players);
                for (n, (b, (name, icon))) in buttons.iter().zip(&playing.players).enumerate() {
                    if shown == Some(n) {
                        p.fill(*b, 4.0, c.control);
                    }
                    lit(Spot::Player(n), *b);
                    let mut x = b.x + 8.0;
                    if let Some(icon) = icon {
                        p.picture(icon, Rect::new(x, b.y + (b.h - 14.0) / 2.0, 14.0, 14.0));
                        x += 20.0;
                    }
                    let plays = playing.media.players.get(n).is_some_and(|pl| pl.playing);
                    let end = b.x + b.w - 8.0 - if plays { 14.0 } else { 0.0 };
                    let style = if shown == Some(n) { PLAYER_ON } else { PLAYER };
                    p.text(name, Rect::new(x, b.y, end - x, b.h), style, c.text);
                    if plays {
                        p.glyph(
                            '\u{E767}',
                            Rect::new(end + 2.0, b.y, 12.0, b.h),
                            11.0,
                            c.accent,
                        );
                    }
                }
            }
        }
        if let (Some(r), Some(b), Some(mode)) = (f.combined, now.battery, self.state.borrow().power)
        {
            card(r);
            let (saver, gear, modes) = combined_parts(r);
            crate::status::paint_battery(p, b, r.x + 12.0, r.y + 28.0, 15.0, c);
            let text_x = r.x + 12.0 + 40.0;
            let text_w = saver.x - text_x - 6.0;
            let percent = Rect::new(text_x, r.y + 10.0, text_w, 20.0);
            p.text(&format!("{} %", b.percent), percent, TILE_NAME, c.text);
            let state = Rect::new(text_x, r.y + 29.0, text_w, 16.0);
            p.text(&battery_state(&b), state, SMALL, c.text2);
            paint_saver(
                p,
                saver,
                now.battery_saver,
                false,
                hot.is(Spot::BatterySaver),
                c,
            );
            lit(Spot::BatterySettings, gear);
            p.glyph('\u{E9E9}', gear, 12.0, c.text);
            for (m, b) in modes {
                let on = m == mode;
                let (fill, ink) = if on {
                    (c.accent, on_accent(c))
                } else {
                    (c.control, c.text)
                };
                p.fill(b, 4.0, fill);
                if !on {
                    p.outline(b, 4.0, c.control_stroke);
                }
                lit(Spot::Power(m), b);
                let (glyph, name) = match m {
                    PowerMode::Efficiency => ('\u{EC0A}', "Efficiency"),
                    PowerMode::Balanced => ('\u{E945}', "Balanced"),
                    PowerMode::Performance => ('\u{EC4A}', "Performance"),
                };
                // the sign and the name in one line
                let w = p.gfx.measure(t(name), POWER_NAME).min(b.w - 30.0);
                let x = b.x + (b.w - 19.0 - w) / 2.0;
                p.glyph(glyph, Rect::new(x, b.y, 13.0, b.h), 13.0, ink);
                p.text(
                    t(name),
                    Rect::new(x + 19.0, b.y, w + 1.0, b.h),
                    POWER_NAME,
                    ink,
                );
            }
        }
        if let (Some(r), Some(mode)) = (f.power, self.state.borrow().power) {
            card(r);
            p.text(
                t("Power mode"),
                Rect::new(r.x + 12.0, r.y + 8.0, 200.0, 26.0),
                TITLE,
                c.text,
            );
            for (m, b) in power_buttons(r) {
                let on = m == mode;
                let (fill, ink) = if on {
                    (c.accent, on_accent(c))
                } else {
                    (c.control, c.text)
                };
                p.fill(b, 4.0, fill);
                if !on {
                    p.outline(b, 4.0, c.control_stroke);
                }
                lit(Spot::Power(m), b);
                let (glyph, name) = match m {
                    PowerMode::Efficiency => ('\u{EC0A}', "Efficiency"),
                    PowerMode::Balanced => ('\u{E945}', "Balanced"),
                    PowerMode::Performance => ('\u{EC4A}', "Performance"),
                };
                p.glyph(glyph, Rect::new(b.x, b.y + 8.0, b.w, 18.0), 15.0, ink);
                p.text(
                    t(name),
                    Rect::new(b.x + 2.0, b.y + 28.0, b.w - 4.0, 16.0),
                    POWER_NAME,
                    ink,
                );
            }
        }
        if let (Some(r), Some(b)) = (f.battery, now.battery) {
            card(r);
            p.text(
                t("Battery"),
                Rect::new(r.x + 12.0, r.y + 6.0, 200.0, 24.0),
                TITLE,
                c.text,
            );
            let gear = battery_settings(r);
            lit(Spot::BatterySettings, gear);
            p.glyph('\u{E9E9}', gear, 12.0, c.text);
            let row = r.y + 36.0;
            let state = battery_state(&b);
            let hot_saver = hot.is(Spot::BatterySaver);
            paint_saver(p, battery_saver(r), now.battery_saver, true, hot_saver, c);
            crate::status::paint_battery(p, b, r.x + 12.0, row + 18.0, 15.0, c);
            let text_x = r.x + 12.0 + 40.0;
            p.text(
                &format!("{} %", b.percent),
                Rect::new(text_x, row, 200.0, 20.0),
                TILE_NAME,
                c.text,
            );
            p.text(
                &state,
                Rect::new(text_x, row + 19.0, 200.0, 16.0),
                SMALL,
                c.text2,
            );
        }
        if let Some(r) = f.empty_media {
            card(r);
            let title = Rect::new(r.x + 12.0, r.y, r.w - 24.0, r.h);
            p.text(t("Media playback"), title, TITLE, c.text);
        }
        if st.editing {
            self.paint_edits(p, f, c);
        }
        let edit = f.edit;
        if st.editing {
            p.fill(edit, 4.0, c.accent);
            lit(Spot::Edit, edit);
            let ink = on_accent(c);
            p.glyph(
                '\u{E73E}',
                Rect::new(edit.x + 8.0, edit.y, 20.0, edit.h),
                14.0,
                ink,
            );
            let done = Rect::new(edit.x + 32.0, edit.y, edit.w - 36.0, edit.h);
            p.text(t("Done"), done, SMALL, ink);
            let hint = Rect::new(
                edit.x + edit.w + 10.0,
                edit.y,
                WIDTH - PAD - edit.x - edit.w - 10.0,
                edit.h,
            );
            p.text(t("Drag to move, − hides, + adds"), hint, SMALL, c.text2);
            return;
        }
        lit(Spot::Edit, edit);
        p.glyph('\u{E70F}', edit, 14.0, c.text);
        let link = f.settings;
        lit(Spot::Settings, link);
        p.text(
            t("Windows Settings"),
            Rect::new(link.x + 8.0, link.y, link.w - 40.0, link.h),
            LINK,
            c.text2,
        );
        p.glyph(
            '\u{E713}',
            Rect::new(link.x + link.w - 28.0, link.y, 20.0, link.h),
            14.0,
            c.text,
        );
    }

    /// While editing: the hidden ones dimmed, a round − or + on each, the place a dragged one goes outlined.
    fn paint_edits(&self, p: &Painter, f: &Frame, c: &Palette) {
        let hot = self.fade.hover();
        let dragged = self.edit_drag.get();
        for (id, r, shown) in &f.edits {
            if !shown {
                p.fill(*r, 8.0, c.solid.with_alpha(150));
            }
            let target =
                dragged.is_some_and(|d| d != *id && TILES.contains(&d) == TILES.contains(id));
            if target && hot.is(Spot::EditItem(id)) {
                p.outline(r.inset(-1.0), 8.0, c.accent);
            }
            let badge = edit_badge(*r);
            let fill = if *shown { Color(0xFFC4_2B1C) } else { c.accent };
            p.fill(badge, 11.0, fill);
            hot.fill(p, Spot::EditBadge(id), badge, 11.0, c.hover);
            let glyph = if *shown { '\u{E738}' } else { '\u{E710}' };
            p.glyph(glyph, badge, 10.0, Color(0xFFFF_FFFF));
        }
    }

    /// Where the changes of the settings go.
    pub fn set_on_change(&self, change: impl Fn(&dyn Fn(&mut Settings)) + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(change));
    }

    /// Changes the settings here and where they are kept, then shows them.
    fn change(&self, change: impl Fn(&mut Settings)) {
        change(&mut self.settings.borrow_mut());
        if let Some(keep) = &*self.on_change.borrow() {
            keep(&change);
        }
        if let Err(err) = self.place() {
            crate::diag::error("control center", &err.to_string());
        }
    }

    fn under(&self, x: f32, y: f32) -> Option<Spot> {
        let y = y + self.scroll.get();
        if let Some(page) = &*self.list.borrow() {
            return page.under(self.window.ui().gfx(), x, y).map(Spot::List);
        }
        if let Some(page) = &*self.bluetooth.borrow() {
            return page
                .under(self.window.ui().gfx(), x, y)
                .map(Spot::Bluetooth);
        }
        if let Some(page) = &*self.wifi.borrow() {
            return page.under(self.window.ui().gfx(), x, y).map(Spot::Wifi);
        }
        if let Some(page) = &*self.page.borrow() {
            return self.under_page(page, x, y);
        }
        let f = self.frame();
        let inside = |r: &Rect| r.contains(x, y);
        if inside(&f.edit) {
            return Some(Spot::Edit);
        }
        if self.editing.get() {
            if let Some((id, _, _)) = f.edits.iter().find(|(_, r, _)| inside(&edit_badge(*r))) {
                return Some(Spot::EditBadge(id));
            }
            let item = f.edits.iter().find(|(_, r, _)| inside(r));
            return item.map(|(id, _, _)| Spot::EditItem(id));
        }
        if f.privacy.as_ref().is_some_and(inside) {
            return Some(Spot::Privacy);
        }
        for (id, tile, r) in &f.tiles {
            if inside(r) {
                let arrow = Rect::new(r.x + r.w - 6.0 - 26.0, r.y + 13.0, 26.0, 26.0);
                if tile.arrow.is_some() && inside(&arrow) {
                    return Some(Spot::Arrow(id));
                }
                return Some(Spot::Tile(id));
            }
        }
        if let Some(r) = f.sound {
            let s = sound_parts(r);
            let has_mic = self.state.borrow().status.microphone.is_some();
            let spots = [
                (Spot::SoundMore, s.more),
                (Spot::Mute, s.mute),
                (Spot::Slider, s.slider),
                (Spot::Device, s.device),
                (Spot::SoundSettings, s.settings),
            ];
            if let Some((spot, _)) = spots.iter().find(|(_, r)| inside(r)) {
                return Some(*spot);
            }
            if has_mic && inside(&s.microphone) {
                return Some(Spot::Microphone);
            }
        }
        if let Some(r) = f.power
            && let Some((m, _)) = power_buttons(r).into_iter().find(|(_, b)| inside(b))
        {
            return Some(Spot::Power(m));
        }
        if let Some(r) = f.combined {
            let (saver, gear, modes) = combined_parts(r);
            if let Some((m, _)) = modes.into_iter().find(|(_, b)| inside(b)) {
                return Some(Spot::Power(m));
            }
            if inside(&gear) {
                return Some(Spot::BatterySettings);
            }
            if inside(&saver) && self.state.borrow().status.battery_saver.is_some() {
                return Some(Spot::BatterySaver);
            }
        }
        if let (Some(r), Some(playing)) = (f.media, &self.state.borrow().media) {
            let m = media_parts(r, playing);
            if let Some((slider, _)) = m.timeline
                && inside(&slider)
                && playing.media.timeline.is_some_and(|t| t.can_seek)
            {
                return Some(Spot::Seek);
            }
            if let Some(row) = m.players {
                let gfx = self.window.ui().gfx();
                let buttons = player_buttons(gfx, row, &playing.players);
                if let Some(n) = buttons.iter().position(&inside) {
                    return Some(Spot::Player(n));
                }
            }
            let at = m.buttons.into_iter().find(|(_, b)| inside(b));
            if let Some((command, _)) = at {
                return Some(Spot::Media(command));
            }
        }
        let auto = self.state.borrow().auto_light.is_some();
        if auto && f.light.is_some_and(|r| inside(&auto_switch(r).inset(-4.0))) {
            return Some(Spot::AutoLight);
        }
        if f.light.is_some_and(|r| inside(&light_parts(r).1)) {
            return Some(Spot::Light);
        }
        if f.battery.is_some_and(|r| inside(&battery_settings(r))) {
            return Some(Spot::BatterySettings);
        }
        let saver = self.state.borrow().status.battery_saver.is_some();
        if saver && f.battery.is_some_and(|r| inside(&battery_saver(r))) {
            return Some(Spot::BatterySaver);
        }
        inside(&f.settings).then_some(Spot::Settings)
    }

    /// Closed from outside: a press on the dock (the dock never takes the keyboard, so the window does not lose it).
    pub fn close_now(&self) {
        if self.window.visible() {
            self.close();
        }
    }

    fn close(&self) {
        self.window.stop_timer(SECOND_TIMER);
        self.window.stop_timer(GROW_TIMER);
        self.growing.set(None);
        self.shown.set(None);
        self.window.release_capture();
        self.dragged.set(None);
        self.window.hide();
    }

    fn open(&self, what: &str) {
        self.close();
        programs::open(what, "", false);
    }

    fn click(&self, spot: Spot) {
        let st = self.state.borrow().clone();
        let now = &st.status;
        match spot {
            Spot::Privacy => {
                let only_location = now.listening.is_empty() && now.watching.is_empty();
                self.open(if only_location {
                    "ms-settings:privacy-location"
                } else {
                    "ms-settings:privacy-microphone"
                });
            }
            Spot::Arrow("net") if now.wifi_radio.is_some() => self.show_wifi(true),
            Spot::Wifi(spot) => self.wifi_click(spot),
            Spot::Arrow("bt") if now.bluetooth_radio.is_some() => self.show_bluetooth(true),
            Spot::Bluetooth(spot) => self.bluetooth_click(spot),
            Spot::List(spot) => self.list_click(spot),
            Spot::Arrow(id) => {
                let s = self.settings.borrow().clone();
                if let Some(page) = tile(id, &st, &s).and_then(|t| t.arrow) {
                    self.open(page);
                }
            }
            Spot::Tile(id) => self.tile_click(id, &st),
            Spot::SoundMore | Spot::Device => self.show_page(Some(SoundPage::default())),
            Spot::SoundSettings => self.open("ms-settings:sound"),
            Spot::Back => self.show_page(None),
            Spot::AppMute(n) => {
                let muted = self
                    .page
                    .borrow()
                    .as_ref()
                    .and_then(|p| p.apps.get(n))
                    .map(|a| a.muted);
                if let Some(muted) = muted {
                    self.set_app(n, None, Some(!muted));
                }
            }
            Spot::AppVolume(_) | Spot::MicVolume => {}
            Spot::Choose(n) => {
                let page = self.page.borrow().clone();
                let Some(device) = page.as_ref().and_then(|p| p.device(n)) else {
                    return;
                };
                if device.default {
                    return;
                }
                let (id, into, waker) = (
                    device.id.clone(),
                    self.devices_came.clone(),
                    self.window.waker(),
                );
                std::thread::spawn(move || {
                    if let Err(err) = system::sound::set_default(&id) {
                        crate::diag::error("sound device", &err.to_string());
                    }
                    *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(read_page());
                    waker.wake();
                });
            }
            Spot::Mute => self.watch.toggle_mute(),
            Spot::Microphone => self.watch.toggle_microphone(),
            Spot::BatterySettings => self.open("ms-settings:powersleep"),
            Spot::BatterySaver => {
                let Some(on) = now.battery_saver else { return };
                self.set_saver(!on);
            }
            Spot::Settings => self.open("ms-settings:"),
            Spot::Media(command) => {
                self.media_then(move |chosen| system::media::command(command, chosen));
            }
            Spot::Player(n) => {
                let app = self
                    .state
                    .borrow()
                    .media
                    .as_ref()
                    .and_then(|m| m.media.players.get(n).map(|p| p.app.clone()));
                *self.chosen.borrow_mut() = app;
                self.read_media();
            }
            Spot::Seek | Spot::EditItem(_) => {}
            Spot::Edit => {
                self.editing.set(!self.editing.get());
                self.state.borrow_mut().editing = self.editing.get();
                self.hot.set(None);
                if let Err(err) = self.place() {
                    crate::diag::error("control center", &err.to_string());
                }
            }
            Spot::EditBadge(id) => {
                let (bt, mobile) = (now.bluetooth_radio.is_some(), now.mobile_radio.is_some());
                let s = self.settings.borrow().clone();
                let show = hidden(&s, bt, mobile).iter().any(|h| h == id);
                self.change(|s| set_shown(s, id, show, bt, mobile));
            }
            Spot::AutoLight => {
                let mut st = self.state.borrow_mut();
                let Some(on) = st.auto_light else { return };
                st.auto_light = Some(!on);
                std::thread::spawn(move || system::brightness::set_auto(!on));
            }
            Spot::Power(mode) => {
                self.state.borrow_mut().power = Some(mode);
                std::thread::spawn(move || system::power::set_mode(mode));
            }
            Spot::Slider | Spot::Light => {}
        }
    }

    /// The battery saver on or off, on a thread (Windows tells the new state then).
    fn set_saver(&self, on: bool) {
        let (level, done, waker) = (
            self.saver_level.clone(),
            self.saver_done.clone(),
            self.window.waker(),
        );
        std::thread::spawn(move || {
            let mut previous = *level.lock().unwrap_or_else(PoisonError::into_inner);
            system::quick::set_battery_saver(on, &mut previous);
            *level.lock().unwrap_or_else(PoisonError::into_inner) = previous;
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            waker.wake();
        });
    }

    /// The state of a switch of the search (`QuickControls`); None when it is not on this PC.
    pub fn quick_state(&self, id: &str) -> Option<bool> {
        let now = self.watch.last();
        match id {
            "mute" => now.sound.map(|s| s.muted),
            "mic" => now.microphone.map(|m| m.muted),
            "wifi" => now.wifi_radio,
            "bluetooth" => now.bluetooth_radio,
            "airplane" => system::quick::airplane(),
            "dnd" => Some(now.quiet),
            "dark" => Some(!system::theme::windows_light()),
            "awake" => Some(self.awake.get()),
            "saver" => now.battery_saver,
            _ => None,
        }
    }

    /// The slider or the choice of a control of the search with its value now; None when not on this PC.
    pub fn quick_widget(&self, id: &str) -> Option<crate::quick_row::Widget> {
        use crate::quick_row::Widget;
        use system::power::Mode;
        match id {
            "volume" => Some(Widget::Slider(self.watch.last().sound?.volume)),
            "brightness" => system::brightness::get().map(|b| Widget::Slider(f32::from(b) / 100.0)),
            "power" => {
                let now = match system::power::mode()? {
                    Mode::Efficiency => 0,
                    Mode::Balanced => 1,
                    Mode::Performance => 2,
                };
                let names = ["Best power efficiency", "Balanced", "Best performance"];
                let names = names.iter().map(|n| t(n).to_string()).collect();
                let signs = vec!['\u{EC0A}', '\u{E945}', '\u{EC4A}'];
                Some(Widget::Choice(names, signs, Some(now)))
            }
            "output" => {
                let all = system::sound::devices(system::sound::Kind::Output);
                if all.is_empty() {
                    return None;
                }
                let now = all.iter().position(|d| d.default);
                let names = all.iter().map(|d| logic::sound::shown(&d.name)).collect();
                Some(Widget::Choice(names, vec![], now))
            }
            _ => None,
        }
    }

    /// A press on the slider or a button of a choice of the search.
    pub fn quick_set(&self, id: &str, hit: crate::quick_row::Hit) {
        use crate::quick_row::Hit;
        use system::power::Mode;
        match (id, hit) {
            ("volume", Hit::Slider(level)) => self.watch.set_volume(level),
            ("brightness", Hit::Slider(level)) => {
                let level = (level * 100.0).round() as u8;
                self.state.borrow_mut().light = Some(level);
                std::thread::spawn(move || system::brightness::set(level));
            }
            ("power", Hit::Choice(i)) => {
                let mode = [Mode::Efficiency, Mode::Balanced, Mode::Performance][i.min(2)];
                self.state.borrow_mut().power = Some(mode);
                system::power::set_mode(mode);
            }
            ("output", Hit::Choice(i)) => {
                let all = system::sound::devices(system::sound::Kind::Output);
                if let Some(d) = all.get(i)
                    && let Err(e) = system::sound::set_default(&d.id)
                {
                    crate::diag::error("sound output", &e.to_string());
                }
                self.watch.read();
            }
            _ => {}
        }
    }

    /// Enter on a choice of the search: its next option, as the original does.
    fn quick_next(&self, id: &str) {
        use system::power::Mode;
        match id {
            "power" => {
                let next = match system::power::mode() {
                    Some(Mode::Efficiency) => Mode::Balanced,
                    Some(Mode::Balanced) => Mode::Performance,
                    _ => Mode::Efficiency,
                };
                self.state.borrow_mut().power = Some(next);
                system::power::set_mode(next);
            }
            "output" => {
                let all = system::sound::devices(system::sound::Kind::Output);
                if all.is_empty() {
                    return;
                }
                let now = all.iter().position(|d| d.default);
                let next = now.map_or(0, |i| (i + 1) % all.len());
                if let Err(e) = system::sound::set_default(&all[next].id) {
                    crate::diag::error("sound output", &e.to_string());
                }
                self.watch.read();
            }
            _ => {}
        }
    }

    /// A switch of the search flipped, as its tile here would; a choice goes to its next option.
    pub fn quick(&self, id: &str) {
        if matches!(id, "power" | "output") {
            self.quick_next(id);
            return;
        }
        let Some(on) = self.quick_state(id) else {
            return;
        };
        match id {
            "mute" => self.watch.toggle_mute(),
            "mic" => self.watch.toggle_microphone(),
            "wifi" => self.watch.set_radio(Radio::Wifi, !on),
            "bluetooth" => self.watch.set_radio(Radio::Bluetooth, !on),
            "airplane" => system::quick::set_airplane(!on),
            "dnd" => {
                let _ = system::quiet::set(!on);
                self.watch.read();
            }
            "dark" => {
                system::theme::set_windows(on);
            }
            "awake" => {
                self.awake.set(!on);
                system::power::keep_awake(!on);
            }
            "saver" => self.set_saver(!on),
            _ => {}
        }
    }

    fn tile_click(&self, id: &str, st: &State) {
        let now = &st.status;
        let radio = |kind: Radio, on: Option<bool>| {
            if let Some(on) = on {
                self.watch.set_radio(kind, !on);
            }
        };
        match id {
            "net" if now.wifi_radio.is_some() => radio(Radio::Wifi, now.wifi_radio),
            "net" => self.open("ms-settings:network"),
            "bt" => radio(Radio::Bluetooth, now.bluetooth_radio),
            "cell" => radio(Radio::Mobile, now.mobile_radio),
            "dnd" => {
                let _ = system::quiet::set(!now.quiet);
                self.watch.read();
            }
            "night" => match st.night {
                Some(on) if system::quick::set_night_light(!on) => {}
                _ => self.open("ms-settings:nightlight"),
            },
            "airplane" => {
                if let Some(on) = st.airplane {
                    system::quick::set_airplane(!on);
                }
            }
            "cast" => return self.show_list(Some(list::Kind::Cast)),
            "access" => self.open("ms-settings:easeofaccess"),
            "keyboard" => {
                self.close();
                system::quick::toggle_touch_keyboard();
            }
            "sticky" => system::access::set_sticky_keys(!st.sticky),
            "filter" => system::access::set_filter_keys(!st.filter),
            "vpn" => {
                if !system::vpn::toggle() {
                    self.open("ms-settings:network-vpn");
                } else if st.vpn.is_none() {
                    // the dialog of Windows comes
                    self.close();
                }
            }
            "display" => return self.show_list(Some(list::Kind::Monitors)),
            "awake" => return self.show_list(Some(list::Kind::Awake)),
            _ => {}
        }
        self.read();
    }

    /// What plays tells its time and goes on: the slider moves every second.
    fn timeline_runs(&self) -> bool {
        let shown = self.page.borrow().is_none() && self.wifi.borrow().is_none();
        let pages = self.bluetooth.borrow().is_none() && self.list.borrow().is_none();
        let st = self.state.borrow();
        let playing = st
            .media
            .as_ref()
            .is_some_and(|m| m.media.playing && m.media.timeline.is_some());
        shown && pages && playing && self.window.visible()
    }

    /// Asks the player, then reads it again: Windows tells the new state a moment later.
    fn media_then(&self, ask: impl FnOnce(Option<&str>) + Send + 'static) {
        let (into, waker) = (self.media_came.clone(), self.window.waker());
        let chosen = self.chosen.borrow().clone();
        std::thread::spawn(move || {
            ask(chosen.as_deref());
            std::thread::sleep(std::time::Duration::from_millis(300));
            let media = system::media::now(chosen.as_deref());
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(media);
            waker.wake();
        });
    }

    /// The level under `x` of the slider being dragged.
    fn slide(&self, spot: Spot, x: f32) {
        if spot == Spot::Seek {
            let st = self.state.borrow();
            let Some((slider, _)) = st
                .media
                .as_ref()
                .zip(self.frame().media)
                .and_then(|(m, r)| media_parts(r, m).timeline)
            else {
                return;
            };
            let bar = slider_bar(slider);
            self.dragged
                .set(Some((spot, ((x - bar.x) / bar.w).clamp(0.0, 1.0))));
            return;
        }
        if let Spot::List(_) = spot {
            let gfx = self.window.ui().gfx();
            let level = self
                .list
                .borrow_mut()
                .as_mut()
                .and_then(|p| p.slide(gfx, x));
            if let Some(level) = level {
                self.dragged.set(Some((spot, level)));
            }
            return;
        }
        let page = self.page.borrow().clone();
        let slider = match (&page, spot) {
            (Some(page), Spot::AppVolume(n)) => page_frame(page).apps.get(n).map(|a| a.slider),
            (Some(page), Spot::MicVolume) => page_frame(page).microphone.map(|m| m.1),
            (Some(page), _) => Some(page_frame(page).master.2),
            (None, Spot::Light) => self.frame().light.map(|r| light_parts(r).1),
            (None, _) => self.frame().sound.map(|r| sound_parts(r).slider),
        };
        let Some(slider) = slider else { return };
        let bar = slider_bar(slider);
        let level = ((x - bar.x) / bar.w).clamp(0.0, 1.0);
        self.dragged.set(Some((spot, level)));
        if spot == Spot::Light {
            self.light_wish.set(Some((level * 100.0).round() as u8));
            self.window.stop_timer(LIGHT_TIMER);
            self.window.timer(LIGHT_TIMER, 150);
        } else if spot == Spot::MicVolume {
            self.watch.set_microphone(level);
        } else if let Spot::AppVolume(n) = spot {
            // a muted app sounds again when it is moved up
            let muted = page
                .as_ref()
                .and_then(|p| p.apps.get(n))
                .is_some_and(|a| a.muted);
            self.set_app(n, Some(level), (muted && level > 0.0).then_some(false));
        } else {
            self.watch.set_volume(level);
        }
    }

    /// The slider settled: the displays get the brightness.
    fn set_light(&self) {
        self.window.stop_timer(LIGHT_TIMER);
        if let Some(level) = self.light_wish.take() {
            self.state.borrow_mut().light = Some(level);
            std::thread::spawn(move || system::brightness::set(level));
        }
    }
}

/// The track of a slider inside its place: room for the thumb at both ends.
pub(crate) fn slider_bar(r: Rect) -> Rect {
    Rect::new(r.x + 10.0, r.y + r.h / 2.0 - 2.0, r.w - 20.0, 4.0)
}

pub(crate) fn paint_slider(p: &Painter, r: Rect, level: f32, c: &Palette) {
    let bar = slider_bar(r);
    p.fill(bar, 2.0, track(c));
    let done = Rect::new(bar.x, bar.y, bar.w * level.clamp(0.0, 1.0), bar.h);
    p.fill(done, 2.0, c.accent);
    let x = bar.x + bar.w * level.clamp(0.0, 1.0);
    let thumb = Rect::new(x - 10.0, bar.y + 2.0 - 10.0, 20.0, 20.0);
    p.fill(thumb, 10.0, c.solid);
    p.outline(thumb, 10.0, c.control_stroke);
    p.fill(thumb.inset(5.0), 5.0, c.accent);
}

impl Handler for Control {
    fn event(&self, e: Event) {
        // what plays is read again every 2 s while the window is open: another song, or its picture that the player
        // sends a moment after the title (the original follows the events of the player)
        if matches!(e, Event::Timer(SECOND_TIMER)) {
            let tick = self.media_ticks.get().wrapping_add(1);
            self.media_ticks.set(tick);
            if tick.is_multiple_of(2) {
                self.read_media();
            }
        }
        match e {
            Event::Key(VK_ESCAPE, _) if self.editing.get() => {
                self.editing.set(false);
                self.state.borrow_mut().editing = false;
                return self.place().unwrap_or_default();
            }
            Event::Key(VK_ESCAPE, _) if self.list.borrow().is_some() => {
                return self.show_list(None);
            }
            Event::Key(VK_ESCAPE, _) if self.bluetooth.borrow().is_some() => {
                return self.show_bluetooth(false);
            }
            Event::Key(VK_ESCAPE, _) if self.wifi.borrow().is_some() => {
                return self.show_wifi(false);
            }
            Event::Key(VK_ESCAPE, _) if self.page.borrow().is_some() => {
                return self.show_page(None);
            }
            Event::Key(k, m) if self.wifi.borrow().is_some() => {
                let hwnd = self.window.hwnd();
                let typed = self
                    .wifi
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(|p| p.key(hwnd, k, m));
                if !typed {
                    return;
                }
            }
            Event::Char(ch) => {
                let typed = self.wifi.borrow_mut().as_mut().is_some_and(|p| p.char(ch));
                if !typed {
                    return;
                }
                // the page may grow (connecting): placed again below
                let _ = self.place();
                return;
            }
            Event::Key(VK_ESCAPE, _) | Event::Close => return self.close(),
            Event::Active(false) if self.window.focus_lost_early() => return,
            Event::Active(false) => return self.close(),
            Event::Move(x, y) => {
                self.mouse.set((x, y));
                if let Some((spot, _)) = self.dragged.get() {
                    self.slide(spot, x);
                } else {
                    let spot = self.under(x, y);
                    if self.hot.replace(spot) == spot {
                        return;
                    }
                }
            }
            Event::Leave => {
                if self.dragged.get().is_none() {
                    self.hot.set(None);
                }
            }
            Event::Down(Button::Left, x, y) => {
                let spot = self.under(x, y);
                let sliders = |s: &Spot| {
                    matches!(
                        s,
                        Spot::Slider
                            | Spot::Seek
                            | Spot::Light
                            | Spot::AppVolume(_)
                            | Spot::MicVolume
                            | Spot::List(list::Spot::Slider)
                    )
                };
                if let Some(Spot::EditItem(id)) = spot {
                    self.edit_drag.set(Some(id));
                    self.window.capture();
                    return;
                }
                let Some(spot) = spot.filter(sliders) else {
                    return;
                };
                self.window.capture();
                self.slide(spot, x);
            }
            Event::Up(Button::Left, x, y) if self.edit_drag.get().is_some() => {
                let moved = self.edit_drag.take();
                self.window.release_capture();
                if let (Some(moved), Some(Spot::EditItem(target))) = (moved, self.under(x, y)) {
                    return self.change(|s| move_to(s, moved, target));
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some((spot, level)) = self.dragged.take() {
                    self.window.release_capture();
                    // the player gets the place when the hand lets go
                    let length = self
                        .state
                        .borrow()
                        .media
                        .as_ref()
                        .and_then(Playing::position)
                        .map(|(_, l)| l);
                    if let (Spot::Seek, Some(length)) = (spot, length) {
                        let to = f64::from(level) * length;
                        self.media_then(move |chosen| system::media::seek(to, chosen));
                    }
                } else if let Some(spot) = self.under(x, y) {
                    self.click(spot);
                }
            }
            Event::Wheel(w) if self.wifi.borrow().is_some() => {
                let gfx = self.window.ui().gfx();
                let moved = self
                    .wifi
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(|p| p.wheel(gfx, w));
                if !moved {
                    return;
                }
            }
            Event::Wheel(w) if self.height() > self.visible.get() + 0.5 => {
                let most = self.height() - self.visible.get();
                let to = (self.scroll.get() - w * 48.0).clamp(0.0, most);
                if self.scroll.replace(to) == to {
                    return;
                }
                let (x, y) = self.mouse.get();
                self.hot.set(self.under(x, y));
            }
            Event::Wheel(w) => {
                let (x, y) = self.mouse.get();
                let main = self.page.borrow().is_none();
                if main && self.frame().sound.is_some_and(|r| r.contains(x, y)) {
                    self.watch.change_volume(w.signum() * 0.02);
                }
                return;
            }
            Event::Timer(LIGHT_TIMER) => self.set_light(),
            Event::Timer(GROW_TIMER) => {
                if let Err(e) = self.grow_step() {
                    crate::diag::error("control center", &e.to_string());
                }
            }
            Event::Timer(FADE_TIMER) => {
                if let Err(err) = self.redraw() {
                    crate::diag::error("control center", &err.to_string());
                }
                return;
            }
            Event::Timer(SECOND_TIMER) if self.timeline_runs() => {
                let _ = self.redraw();
                if self.shutdown_at.get().is_none() {
                    return;
                }
                self.read();
            }
            Event::Timer(SECOND_TIMER) => {
                let ended = self
                    .bluetooth
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(bluetooth::Page::tick);
                if ended {
                    let _ = self.place();
                    return;
                }
                if self.shutdown_at.get().is_none() {
                    return;
                }
                self.read();
            }
            Event::Wake => {
                let light = self.take_light();
                let media = self.take_media();
                let power = self.take_power();
                let devices = self.take_devices();
                let wifi = self
                    .wifi
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(wifi::Page::take);
                let listed = self
                    .list
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(list::Page::take);
                let now = self.list_now();
                if let Some(page) = self.list.borrow_mut().as_mut() {
                    page.set_now(now);
                }
                let bt = self
                    .bluetooth
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(bluetooth::Page::take);
                let any = light || media || power || devices || wifi || bt || listed;
                if (any || self.list.borrow().is_some()) && self.window.visible() {
                    let _ = self.place();
                }
                return;
            }
            Event::Theme => {}
            _ => return,
        }
        if self.window.visible()
            && let Err(err) = self.redraw()
        {
            crate::diag::error("control center", &err.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_hides_shows_and_moves() {
        let mut s = Settings {
            quick_hidden: "*".into(),
            quick_tiles: String::new(),
            ..Settings::default()
        };
        set_shown(&mut s, "vpn", true, false, false);
        let (_, tiles) = shown(&s, &Status::default());
        // the four of a new installation first, then the one added
        assert_eq!(tiles, ["net", "dnd", "night", "awake", "vpn"]);
        set_shown(&mut s, "night", false, false, false);
        assert!(!shown(&s, &Status::default()).1.contains(&"night"));
        move_to(&mut s, "vpn", "net");
        assert_eq!(shown(&s, &Status::default()).1[..2], ["vpn", "net"]);
        // a quick button does not go among the parts
        let before = s.quick_sections.clone();
        move_to(&mut s, "cast", "sound");
        assert_eq!(s.quick_sections, before);
        move_to(&mut s, "battery", "tiles");
        assert_eq!(order(&s.quick_sections, &SECTIONS)[0], "battery");
        move_by(&mut s, "battery", 1);
        assert_eq!(
            order(&s.quick_sections, &SECTIONS)[..2],
            ["tiles", "battery"]
        );
        move_by(&mut s, "tiles", -1);
        assert_eq!(order(&s.quick_sections, &SECTIONS)[0], "tiles");
    }

    #[test]
    fn a_new_installation_shows_four_buttons() {
        // the defaults are the user's layout (2026-12-07): a PC with no choice yet
        let s = Settings {
            quick_hidden: "*".into(),
            quick_tiles: String::new(),
            ..Settings::default()
        };
        let mut now = Status {
            bluetooth_radio: Some(true),
            ..Status::default()
        };
        let (sections, tiles) = shown(&s, &now);
        assert_eq!(tiles, ["net", "dnd", "bt", "night"]);
        assert!(sections.contains(&"sound"));
        now.bluetooth_radio = None;
        assert_eq!(shown(&s, &now).1, ["net", "dnd", "night", "awake"]);
    }

    #[test]
    fn the_stored_order_and_the_added_buttons() {
        let s = Settings {
            quick_tiles: "awake|net|nothing|net".into(),
            quick_hidden: "dnd|night".into(),
            ..Settings::default()
        };
        let (_, tiles) = shown(&s, &Status::default());
        // keyboard, sticky and filter were not chosen then: hidden
        assert_eq!(
            tiles,
            [
                "awake", "net", "cell", "bt", "airplane", "cast", "access", "vpn", "display"
            ]
        );
    }

    #[test]
    fn the_frame_grows_with_its_parts() {
        let s = Settings {
            quick_hidden: "*".into(),
            quick_tiles: String::new(),
            ..Settings::default()
        };
        let mut st = State::default();
        let small = frame(&s, &st);
        st.status.sound = Some(system::sound::Level {
            volume: 0.3,
            muted: false,
        });
        st.status.listening = vec!["Teams".into()];
        let big = frame(&s, &st);
        assert!(big.height > small.height + SOUND);
        assert!(big.privacy.is_some() && big.sound.is_some());
        assert_eq!(big.tiles.len(), 4);
    }
}
