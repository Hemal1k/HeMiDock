//! The status icons of the dock: the network, the volume, the battery and the signs that come only sometimes.

use config::Settings;
use logic::text::t;
use system::{Battery, Status};
use ui::*;

/// Between the icons, and between an icon and its number.
const GAP: f32 = 10.0;
const NEAR: f32 = 5.0;
const PAD: f32 = 8.0;
const NUMBER: Style = Style::new(Font::Text, 12.0, Align::Start);

#[derive(Clone, Debug, PartialEq)]
enum Sign {
    Glyph {
        glyph: char,
        /// Its part of the size from the settings.
        size: f32,
        tone: Tone,
    },
    Battery(Battery),
    /// Belongs to the icon before it.
    Number(String),
    /// A cable and Wi-Fi at once, with the sign of the Wi-Fi.
    Both(char),
    /// Updates of Windows wait for a restart: the sign with a dot in the accent colour.
    Update,
    /// New versions of HeMi apps in HeMi Launcher: an "H" in a rounded square and an arrow down.
    AppUpdate,
    /// The shield of Windows Security: 0 all is well, 1 an action recommended, 2 an action needed, 3 no antivirus on.
    Shield(u8),
    /// Bluetooth switched on: bright with a device connected (a dot on each side), dim without one.
    Bluetooth(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tone {
    Normal,
    Dim,
    Caution,
}

/// A status sign with a menu of its own on the right button (the rest of the status opens the control center).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    /// New versions of HeMi apps (and of the dock itself).
    AppUpdate,
    /// Updates of Windows wait for a restart.
    Update,
    /// The shield of Windows Security.
    Shield,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Signs {
    all: Vec<Sign>,
    size: f32,
}

pub(crate) fn volume_glyph(volume: f32, muted: bool) -> char {
    match volume {
        v if muted || v <= 0.001 => '\u{E74F}',
        v if v < 0.34 => '\u{E993}',
        v if v < 0.67 => '\u{E994}',
        _ => '\u{E995}',
    }
}

pub(crate) fn wifi_glyph(bars: u8) -> char {
    match bars {
        0 | 1 => '\u{E872}',
        2 => '\u{E873}',
        3 => '\u{E874}',
        _ => '\u{E701}',
    }
}

impl Signs {
    pub fn new(s: &Settings, now: &Status) -> Signs {
        let mut all = vec![];
        // its temperature goes after its sign, once the signs are all there
        let mut weather = None;
        if !now.app_updates.is_empty() {
            all.push(Sign::AppUpdate);
        }
        if s.show_status_signs && now.update_restart {
            all.push(Sign::Update);
        }
        if let Some(state) = now.shield.filter(|_| s.show_security) {
            all.push(Sign::Shield(state));
        }
        let mut add = |glyph, size, tone| all.push(Sign::Glyph { glyph, size, tone });
        let listens = s.show_privacy && !now.listening.is_empty();
        let watches = s.show_camera_use && !now.watching.is_empty();
        if listens || watches {
            let glyph = if listens { '\u{E720}' } else { '\u{E714}' };
            add(glyph, 1.0, Tone::Caution);
        }
        if s.show_location_use && !now.locating.is_empty() {
            add('\u{E81D}', 1.0, Tone::Caution);
        }
        // with the clock of the dock shown the moon is at the clock (`dock::moon_at_clock`)
        if s.show_status_signs && now.quiet && !crate::dock::moon_at_clock(s) {
            add('\u{E708}', 1.0, Tone::Normal);
        }
        if s.show_status_signs && now.vpn.is_some() {
            add('\u{E705}', 1.0, Tone::Normal);
        }
        if s.show_status_signs && now.microphone.is_some_and(|m| m.muted) {
            add('\u{F781}', 1.0, Tone::Normal);
        }
        if let Some((glyph, text)) = now.weather.as_ref().filter(|_| s.weather_on) {
            add(*glyph, 1.0, Tone::Normal);
            weather = Some((*glyph, text.clone()));
        }
        let n = &now.network;
        if s.show_wifi {
            match (n.wifi, n.cable) {
                (Some(bars), true) => all.push(Sign::Both(wifi_glyph(bars))),
                (Some(bars), false) => add(wifi_glyph(bars), 1.1, Tone::Normal),
                (None, true) => add('\u{E839}', 1.0, Tone::Normal),
                (None, false) if n.has_wifi => add('\u{E701}', 1.0, Tone::Dim),
                (None, false) => add('\u{E839}', 1.0, Tone::Dim),
            }
        }
        // switched off: no icon at all
        if s.show_bluetooth && now.bluetooth_radio == Some(true) {
            all.push(Sign::Bluetooth(!now.bluetooth_devices.is_empty()));
            // the top bar can show the charge of the connected devices next to the icon ("80 % · 70 %")
            if s.show_bluetooth_battery && crate::settings::pages::top_bar_on(s) {
                let charges: Vec<String> = now
                    .bluetooth_devices
                    .iter()
                    .filter_map(|d| now.bluetooth_battery.iter().find(|(n, _)| n == d))
                    .map(|(_, b)| format!("{b} %"))
                    .collect();
                if !charges.is_empty() {
                    all.push(Sign::Number(charges.join(" · ")));
                }
            }
        }
        if let Some(v) = now.sound.filter(|_| s.show_volume) {
            all.push(Sign::Glyph {
                glyph: volume_glyph(v.volume, v.muted),
                size: 1.1,
                tone: Tone::Normal,
            });
            if s.show_volume_percent {
                all.push(Sign::Number(format!("{:.0}", v.volume * 100.0)));
            }
        }
        if let Some(b) = now.battery.filter(|_| s.show_battery) {
            all.push(Sign::Battery(b));
            if s.show_battery_percent {
                all.push(Sign::Number(format!("{} %", b.percent)));
            }
        }
        if let Some((glyph, text)) = weather {
            let at = all
                .iter()
                .position(|a| matches!(a, Sign::Glyph { glyph: g, .. } if *g == glyph));
            if let Some(at) = at {
                all.insert(at + 1, Sign::Number(text));
            }
        }
        Signs {
            all,
            size: s.status_icon_size as f32,
        }
    }

    fn width_of(&self, sign: &Sign, gfx: &Gfx) -> f32 {
        match sign {
            Sign::Glyph { size, .. } => (self.size * size).round(),
            Sign::Battery(_) => ((self.size + 1.0) * 1.5).round() + 2.5,
            Sign::Number(text) => gfx.measure(text, NUMBER).ceil(),
            Sign::Both(_) => self.size + (self.size * 0.45).round(),
            Sign::Bluetooth(_) | Sign::Update | Sign::Shield(_) => self.size.round(),
            Sign::AppUpdate => (self.size * 21.0 / 16.0).round(),
        }
    }

    /// 0 = nothing to show.
    pub fn width(&self, gfx: &Gfx) -> f32 {
        let end = self.places(gfx).last().map(|(x, w)| x + w);
        end.map_or(0.0, |end| end + PAD)
    }

    /// The sign with a menu of its own at the point (`x`, `y`) of the rect `r` the signs are drawn in.
    pub fn special_at(&self, gfx: &Gfx, r: Rect, x: f32, y: f32) -> Option<Special> {
        let standing = r.h > r.w;
        let spans: Vec<(f32, f32)> = if standing {
            self.column(gfx)
                .into_iter()
                .map(|(y, h, _)| (r.y + y, h))
                .collect()
        } else {
            self.places(gfx)
                .into_iter()
                .map(|(x, w)| (r.x + x, w))
                .collect()
        };
        let at = if standing { y } else { x };
        let i = spans
            .iter()
            .position(|&(from, length)| at >= from - GAP / 2.0 && at < from + length + GAP / 2.0)?;
        match self.all.get(i)? {
            Sign::AppUpdate => Some(Special::AppUpdate),
            Sign::Update => Some(Special::Update),
            Sign::Shield(_) => Some(Special::Shield),
            _ => None,
        }
    }

    /// Where each one begins, and its width.
    fn places(&self, gfx: &Gfx) -> Vec<(f32, f32)> {
        let mut x = PAD;
        let mut all = vec![];
        for (i, sign) in self.all.iter().enumerate() {
            if i > 0 {
                x += if matches!(sign, Sign::Number(_)) {
                    NEAR
                } else {
                    GAP
                };
            }
            let w = self.width_of(sign, gfx);
            all.push((x, w));
            x += w;
        }
        all
    }

    /// How tall a sign is when they stand one under another.
    fn height_of(&self, sign: &Sign, w: f32) -> f32 {
        match sign {
            Sign::Battery(_) => ((self.size + 1.0) * 0.72).round(),
            Sign::Number(_) => 14.0,
            _ => w,
        }
    }

    /// One under another (a side dock): where each one begins down, its height and its width.
    fn column(&self, gfx: &Gfx) -> Vec<(f32, f32, f32)> {
        let mut y = PAD;
        let mut all = vec![];
        for (i, sign) in self.all.iter().enumerate() {
            if i > 0 {
                y += if matches!(sign, Sign::Number(_)) {
                    NEAR
                } else {
                    GAP
                };
            }
            let w = self.width_of(sign, gfx);
            let h = self.height_of(sign, w);
            all.push((y, h, w));
            y += h;
        }
        all
    }

    /// One under another: their height, 0 = nothing to show.
    pub fn height(&self, gfx: &Gfx) -> f32 {
        let end = self.column(gfx).last().map(|(y, h, _)| y + h);
        end.map_or(0.0, |end| end + PAD)
    }

    /// One under another: the width of the widest one with room on its sides.
    pub fn thick(&self, gfx: &Gfx) -> f32 {
        let widest = self.column(gfx).iter().map(|c| c.2).fold(0.0, f32::max);
        widest + 2.0 * PAD
    }

    /// Side by side, or one under another in a rect taller than wide.
    pub fn paint(&self, p: &Painter, gfx: &Gfx, r: Rect, c: &Palette) {
        let standing = r.h > r.w;
        let spots: Vec<(f32, f32, f32)> = if standing {
            let column = self.column(gfx);
            column
                .into_iter()
                .map(|(y, h, w)| (r.x + (r.w - w) / 2.0, r.y + y + h / 2.0, w))
                .collect()
        } else {
            let places = self.places(gfx);
            places
                .into_iter()
                .map(|(x, w)| (r.x + x, r.y + r.h / 2.0, w))
                .collect()
        };
        for (sign, (x, middle, w)) in self.all.iter().zip(spots) {
            let square = Rect::new(x, middle - w / 2.0, w, w);
            match sign {
                Sign::Glyph { glyph, tone, .. } => {
                    let color = match tone {
                        Tone::Normal => c.text,
                        Tone::Dim => c.text3,
                        Tone::Caution => c.caution,
                    };
                    p.glyph(*glyph, square, w, color);
                }
                Sign::Number(text) => {
                    let line = Rect::new(x, middle - 10.0, w + 1.0, 20.0);
                    p.text(text, line, NUMBER, c.text);
                }
                Sign::Both(wifi) => {
                    let s = self.size;
                    p.glyph('\u{E839}', Rect::new(x, middle - s / 2.0, s, s), s, c.text);
                    let small = (s * 0.6).round();
                    let at = Rect::new(x + w - small, middle + s / 2.0 - small, small, small);
                    p.glyph(*wifi, at, small, c.text);
                }
                Sign::Battery(b) => self.battery(p, *b, x, middle, c),
                Sign::AppUpdate => {
                    // drawn as the original: 21 × 16 units
                    let u = self.size / 16.0;
                    let (left, top) = (x, middle - 8.0 * u);
                    let at = |px: f32, py: f32| (left + px * u, top + py * u);
                    let square = Rect::new(left + 0.7 * u, top + 0.7 * u, 14.6 * u, 14.6 * u);
                    p.outline_width(square, 3.8 * u, 1.3 * u, c.text);
                    for (a, b) in [
                        ((5.25, 4.25), (5.25, 11.75)),
                        ((10.75, 4.25), (10.75, 11.75)),
                        ((5.25, 8.0), (10.75, 8.0)),
                    ] {
                        p.line(at(a.0, a.1), at(b.0, b.1), 1.7 * u, c.text);
                    }
                    let (dx, dy) = at(11.55, 2.05);
                    p.fill(Rect::new(dx, dy, 2.4 * u, 2.4 * u), 1.2 * u, c.text);
                    for (a, b) in [
                        ((18.6, 7.0), (18.6, 14.6)),
                        ((16.6, 12.6), (18.6, 14.6)),
                        ((18.6, 14.6), (20.6, 12.6)),
                    ] {
                        p.line(at(a.0, a.1), at(b.0, b.1), 1.4 * u, c.text);
                    }
                }
                Sign::Update => {
                    p.glyph('\u{E72C}', square, w, c.text);
                    let dot = 5.0;
                    let at = Rect::new(x + w - dot + 1.0, middle + w / 2.0 - dot + 1.0, dot, dot);
                    p.fill(at, dot / 2.0, c.accent);
                }
                Sign::Shield(state) => {
                    let color = match state {
                        0 => c.text,
                        1 => c.caution,
                        _ => critical(c),
                    };
                    let shield = if matches!(state, 1 | 2) {
                        '\u{E730}'
                    } else {
                        '\u{EA18}'
                    };
                    p.glyph(shield, square, w, color);
                    // inside: a check when all is well, × when no antivirus is on
                    if *state == 0 {
                        // the check drawn as in the original (the check of the font was thinner than the shield and sat
                        // low): half the icon, half a point above the middle, with the line of the shield
                        let (h, cx, cy) = (w * 0.5, x + w / 2.0, middle - 0.5);
                        let points = [
                            (cx - h * 0.45, cy + h * 0.02),
                            (cx - h * 0.12, cy + h * 0.33),
                            (cx + h * 0.45, cy - h * 0.30),
                        ];
                        p.polyline(&points, (w * 0.075).max(1.0), color);
                    } else if *state == 3 {
                        let s = (w * 0.6).round();
                        let at = Rect::new(x + (w - s) / 2.0, middle - s / 2.0, s, s);
                        p.glyph('\u{E711}', at, s, color);
                    }
                }
                Sign::Bluetooth(linked) => {
                    let color = if *linked {
                        c.text
                    } else {
                        c.text.with_alpha(153)
                    };
                    p.glyph('\u{E702}', square, w, color);
                    if *linked {
                        let dot = (w * 0.14).max(2.5);
                        for dx in [0.0, w - dot] {
                            let r = Rect::new(x + dx, middle - dot / 2.0, dot, dot);
                            p.fill(r, dot / 2.0, c.text);
                        }
                    }
                }
            }
        }
    }

    fn battery(&self, p: &Painter, b: Battery, x: f32, middle: f32, c: &Palette) {
        paint_battery(p, b, x, middle, self.size, c);
    }
}

/// The battery as a picture: its charge inside, green while plugged in, red when low.
pub(crate) fn paint_battery(p: &Painter, b: Battery, x: f32, middle: f32, size: f32, c: &Palette) {
    {
        let size = size + 1.0;
        let (w, h) = ((size * 1.5).round(), (size * 0.72).round());
        let body = Rect::new(x, middle - h / 2.0, w, h);
        p.outline(body, 3.0, c.text);
        let cap = (h * 0.42).round();
        p.fill(
            Rect::new(x + w + 0.5, middle - cap / 2.0, 2.0, cap),
            1.0,
            c.text2,
        );
        let mut inner = body.inset(2.7);
        inner.w = (inner.w * b.percent as f32 / 100.0).max(1.5);
        let color = match (b.plugged, b.percent < 20, c.light) {
            (true, _, true) => Color(0xFF0F_7B0F),
            (true, _, false) => Color(0xFF6C_CB5F),
            (false, true, true) => Color(0xFFC4_2B1C),
            (false, true, false) => Color(0xFFFF_99A4),
            _ => c.text,
        };
        if b.percent > 0 {
            p.fill(inner, 1.5, color);
        }
    }
}

/// The keyboard language: shown only with more than one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Language {
    pub short: String,
    pub name: String,
}

impl Language {
    pub fn now(s: &Settings) -> Option<Language> {
        use system::keyboard;
        if !s.show_input_language || keyboard::all().len() < 2 {
            return None;
        }
        let l = keyboard::current();
        Some(Language {
            short: l.short(),
            name: l.name(),
        })
    }

    fn style(s: &Settings) -> Style {
        let size = (s.status_icon_size as f32 - 3.0).max(11.0);
        Style::new(Font::Semibold, size, Align::Middle)
    }

    pub fn width(&self, s: &Settings, gfx: &Gfx) -> f32 {
        gfx.measure(&self.short, Language::style(s)).ceil() + 16.0
    }

    pub fn paint(&self, p: &Painter, s: &Settings, r: Rect, c: &Palette) {
        p.text(&self.short, r, Language::style(s), c.text);
    }
}

/// What the icons mean, in lines.
pub fn explain(now: &Status) -> String {
    let n = &now.network;
    let mut lines = vec![match (n.connected(), n.has_wifi) {
        (true, _) => n.name.clone(),
        (false, true) => t("Wi-Fi: not connected").into(),
        (false, false) => t("No connection").into(),
    }];
    for (what, apps) in [
        ("Microphone", &now.listening),
        ("Camera", &now.watching),
        ("Location", &now.locating),
    ] {
        if !apps.is_empty() {
            lines.push(format!("{}: {}", t(what), apps.join(", ")));
        }
    }
    // as the original: a waiting restart first, the connected Bluetooth devices with their charge last
    if now.update_restart {
        lines.insert(0, t("Updates of Windows: restart to finish them").into());
    }
    if !now.bluetooth_devices.is_empty() {
        let with_battery =
            |name: &String| match now.bluetooth_battery.iter().find(|(n, _)| n == name) {
                Some((_, p)) => format!("{name} {p} %"),
                None => name.clone(),
            };
        let names: Vec<String> = now.bluetooth_devices.iter().map(with_battery).collect();
        lines.push(format!("Bluetooth: {}", names.join(", ")));
    }
    lines.retain(|l| !l.is_empty());
    lines.join("\n")
}

/// The system monitor and Caps / Num Lock in the dock.
pub const SMALL_TEXT: Style = Style::new(Font::Text, 11.0, Align::Middle);

/// The width of a text of the dock, as for its widest digits: the numbers change every second, the dock stays.
pub fn text_width(gfx: &Gfx, text: &str) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let template: String = text
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    // the widest line of a text one line under another
    let widest = template
        .lines()
        .map(|l| gfx.measure(l, SMALL_TEXT))
        .fold(0.0, f32::max);
    widest.ceil() + 8.0
}

/// The height of a text of the dock with its lines one under another, 0 when empty.
pub fn text_height(text: &str) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    text.lines().count() as f32 * 15.0 + 8.0
}

/// Caps Lock and Num Lock while they are on.
pub fn keys_text(s: &Settings, between: &str) -> String {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK};
    // SAFETY: plain calls.
    let on = |key: u16| unsafe { GetKeyState(key.into()) } & 1 != 0;
    let mut keys = vec![];
    if s.show_caps_lock && on(VK_CAPITAL.0) {
        keys.push("CAPS");
    }
    if s.show_num_lock && on(VK_NUMLOCK.0) {
        keys.push("NUM");
    }
    keys.join(between)
}

/// The system monitor as one line: in the dock "CPU  42%  RAM  61%  ↓350 kB/s ↑12 kB/s", on the top bar with a space
/// before the % and more room between.
pub fn monitor_text(s: &Settings, m: &system::monitor::Sample, bar: bool) -> String {
    monitor_parts(s, m, bar).join(if bar { "   " } else { "  " })
}

/// The parts of the system monitor: CPU, RAM, GPU, VRAM and the network.
pub fn monitor_parts(s: &Settings, m: &system::monitor::Sample, bar: bool) -> Vec<String> {
    use system::monitor::{speed, vram_text};
    let comma = system::locale::number_signs().0 == ",";
    let percent = |name: &str, v: Option<f64>| match (v, bar) {
        (Some(v), true) => format!("{name} {v:.0} %"),
        (Some(v), false) => format!("{name} {v:>3.0}%"),
        (None, _) => format!("{name} –"),
    };
    let mut parts = vec![];
    if s.monitor_cpu {
        parts.push(percent("CPU", Some(m.cpu)));
    }
    if s.monitor_ram {
        parts.push(percent("RAM", Some(m.ram)));
    }
    if s.monitor_gpu {
        parts.push(percent("GPU", m.gpu));
    }
    if s.monitor_vram {
        parts.push(vram_text(m.vram, comma));
    }
    if s.monitor_net {
        let (down, up) = (speed(m.down, comma), speed(m.up, comma));
        if bar {
            parts.push(format!("↓ {down}"));
            parts.push(format!("↑ {up}"));
        } else {
            parts.push(format!("↓{down} ↑{up}"));
        }
    }
    parts
}

/// The red of Windows for what needs an action (SystemFillColorCritical).
pub fn critical(c: &Palette) -> ui::Color {
    if c.light {
        ui::Color(0xFFC4_2B1C)
    } else {
        ui::Color(0xFFFF_99A4)
    }
}

/// The buttons of the virtual desktops: their numbers, the current one bold on a lighter surface, then the one adding a
/// desktop. `hot`: the button under the mouse.
pub fn paint_desks(
    p: &Painter,
    rects: &[Rect],
    desks: &shell::virtual_desktops::Desktops,
    hot: Hover<usize>,
    c: &Palette,
) {
    for (i, &r) in rects.iter().enumerate() {
        let current = i == desks.current;
        if current {
            p.fill(r, 4.0, c.control);
        }
        hot.fill(p, i, r, 4.0, c.hover);
        if i < desks.names.len() {
            let font = if current { Font::Semibold } else { Font::Text };
            p.text(
                &(i + 1).to_string(),
                r,
                Style::new(font, 12.0, Align::Middle),
                c.text,
            );
        } else {
            p.glyph('\u{E710}', r, 11.0, c.text);
        }
    }
}

/// What the button of a desktop says: its name, "Desktop 2", or "New desktop".
pub fn desk_tip(desks: &shell::virtual_desktops::Desktops, i: usize) -> String {
    match desks.names.get(i) {
        Some(Some(name)) => name.clone(),
        Some(None) => logic::text::t1("Desktop {0}", i + 1),
        None => t("New desktop").into(),
    }
}

/// A click on the button of a desktop: there, or a new one; the middle button closes it.
pub fn desk_click(desks: &shell::virtual_desktops::Desktops, i: usize, middle: bool) {
    use shell::virtual_desktops as vd;
    match (i < desks.names.len(), middle) {
        (true, false) => vd::switch_to(i),
        (true, true) => vd::close(i),
        (false, false) => vd::add(),
        (false, true) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use system::Network;

    #[test]
    fn the_tip_tells_the_restart_and_bluetooth() {
        let now = Status {
            update_restart: true,
            bluetooth_devices: vec!["Sluchátka".into(), "Myš".into()],
            bluetooth_battery: vec![("Myš".into(), 80)],
            ..Default::default()
        };
        let tip = explain(&now);
        let lines: Vec<&str> = tip.lines().collect();
        assert_eq!(lines[0], t("Updates of Windows: restart to finish them"));
        assert_eq!(*lines.last().unwrap(), "Bluetooth: Sluchátka, Myš 80 %");
    }

    #[test]
    fn only_what_there_is() {
        let s = Settings::default();
        let gfx = Gfx::new().unwrap();
        // without a network there is still its dim sign
        assert_eq!(Signs::new(&s, &Status::default()).all.len(), 1);
        let now = Status {
            network: Network {
                wifi: Some(2),
                cable: true,
                ..Default::default()
            },
            battery: Some(Battery {
                percent: 50,
                plugged: false,
                seconds_left: Some(5400),
            }),
            quiet: true,
            ..Default::default()
        };
        // the moon is at the clock while the dock shows it; without the clock it is among the icons
        assert_eq!(Signs::new(&s, &now).all.len(), 3);
        let no_clock = Settings {
            show_clock: false,
            ..Settings::default()
        };
        let signs = Signs::new(&no_clock, &now);
        assert_eq!(signs.all.len(), 4);
        assert!(signs.width(&gfx) > 80.0);
        assert_eq!(Signs::default().width(&gfx), 0.0);
        assert_eq!(volume_glyph(0.5, true), volume_glyph(0.0, false));
    }

    #[test]
    fn monitor_texts() {
        let s = Settings {
            monitor_gpu: false,
            monitor_vram: false,
            ..Settings::default()
        };
        let m = system::monitor::Sample {
            cpu: 7.4,
            ram: 61.0,
            down: 350.0 * 1024.0,
            up: 2048.0,
            ..Default::default()
        };
        assert_eq!(
            monitor_text(&s, &m, false),
            "CPU   7%  RAM  61%  ↓350 kB/s ↑2 kB/s"
        );
        assert_eq!(
            monitor_text(&s, &m, true),
            "CPU 7 %   RAM 61 %   ↓ 350 kB/s   ↑ 2 kB/s"
        );
    }
}
