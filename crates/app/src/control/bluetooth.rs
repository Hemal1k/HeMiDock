//! The page of Bluetooth in the control center: the paired devices, connected ones on top with their battery, the radio.

use super::wifi::paint_switch;
use super::{FOOTER, LINK, PAD, PAGE_HEAD, PAGE_TITLE, WIDTH, card_fill, card_stroke, on_accent};
use logic::text::t;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use system::bluetooth::{Class, Device};
use ui::*;

const ROW: f32 = 46.0;
const HEADING: f32 = 26.0;
const NAME: Style = Style::new(Font::Text, 13.0, Align::Start);
const NAME_ON: Style = Style::new(Font::Semibold, 13.0, Align::Start);
const SUB: Style = Style::new(Font::Text, 11.5, Align::Start);
const SMALL_HEAD: Style = Style::new(Font::Semibold, 11.5, Align::Start);
const NOTE: Style = Style::new(Font::Text, 12.5, Align::Start);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Back,
    Switch,
    Device(usize),
    Add,
    Footer,
}

/// What a click asks of the control center.
pub(super) enum Ask {
    Nothing,
    Radio(bool),
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Heading(&'static str),
    Device(usize),
}

struct Frame {
    height: f32,
    switch: Rect,
    note: Option<Rect>,
    card: Option<Rect>,
    lines: Vec<(Line, Rect)>,
    add: Option<Rect>,
    footer: Rect,
}

pub(super) struct Page {
    came: Arc<Mutex<Option<Vec<Device>>>>,
    waker: Waker,
    pub radio: Option<bool>,
    devices: Vec<Device>,
    loaded: bool,
    /// The device being connected.
    connecting: Option<String>,
    switched_at: Option<Instant>,
}

/// The symbol of a device by what it is: headphones, a speaker, a display, a phone, a computer, a mouse, a keyboard, a
/// game controller, a printer; else the sign of Bluetooth.
pub(super) fn glyph(c: Class) -> char {
    match c.major {
        Some(1) => return '\u{E7F8}',
        Some(2) => return '\u{E8EA}',
        Some(4) => {
            return match c.minor {
                Some(14 | 15 | 9) => '\u{E7F4}',
                Some(5 | 10 | 8) => '\u{E7F5}',
                _ => '\u{E7F6}',
            };
        }
        Some(5) => {
            let m = c.minor.unwrap_or(0);
            return if m & 0x30 == 0x20 {
                '\u{E962}'
            } else if m & 0x30 != 0 {
                '\u{E765}'
            } else if matches!(m & 0x0F, 1 | 2) {
                '\u{E7FC}'
            } else {
                '\u{E702}'
            };
        }
        Some(6) => return '\u{E749}',
        _ => {}
    }
    match c.le_category {
        Some(1) => '\u{E8EA}',
        Some(2) => '\u{E7F8}',
        Some(15) => match c.le_sub {
            Some(1) => '\u{E765}',
            Some(2) => '\u{E962}',
            Some(3 | 4) => '\u{E7FC}',
            _ => '\u{E702}',
        },
        Some(65 | 66) => '\u{E7F6}',
        _ => '\u{E702}',
    }
}

/// The battery sign by its level, in ten steps.
fn battery_glyph(percent: u8) -> char {
    if percent >= 95 {
        return '\u{E83F}';
    }
    char::from_u32(0xE850 + ((percent as u32 + 5) / 10).min(9)).unwrap_or('\u{E850}')
}

impl Page {
    pub fn new(waker: Waker, radio: Option<bool>) -> Page {
        let page = Page {
            came: Arc::default(),
            waker,
            radio,
            devices: vec![],
            loaded: false,
            connecting: None,
            switched_at: None,
        };
        page.read(0);
        page
    }

    fn read(&self, after: u64) {
        if self.radio != Some(true) {
            return;
        }
        let (into, waker) = (self.came.clone(), self.waker);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(after));
            let devices = system::bluetooth::paired();
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(devices);
            waker.wake();
        });
    }

    pub fn take(&mut self) -> bool {
        let came = self
            .came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(devices) = came else { return false };
        self.devices = devices;
        self.loaded = true;
        self.connecting = None;
        true
    }

    fn order(&self) -> Vec<Line> {
        let mut lines = vec![];
        let connected = self.devices.iter().any(|d| d.connected);
        if connected {
            lines.push(Line::Heading("Connected"));
        }
        let mut paired_heading = connected;
        for (n, d) in self.devices.iter().enumerate() {
            if !d.connected && paired_heading {
                lines.push(Line::Heading("Paired"));
                paired_heading = false;
            }
            lines.push(Line::Device(n));
        }
        lines
    }

    fn note(&self) -> Option<&'static str> {
        match self.radio {
            None => Some("No Bluetooth adapter found."),
            Some(false) => Some("Bluetooth is turned off."),
            _ if !self.loaded => Some("Searching for devices…"),
            _ if self.devices.is_empty() => Some("No paired devices."),
            _ => None,
        }
    }

    fn frame(&self, gfx: &Gfx) -> Frame {
        let inner_w = WIDTH - 2.0 * PAD;
        let right = PAD + inner_w;
        let switch = Rect::new(right - 44.0, PAD + 6.0, 40.0, 20.0);
        let mut y = PAD + PAGE_HEAD + 8.0;
        let mut note = None;
        if let Some(text) = self.note() {
            let h = gfx.wrapped_height(t(text), NOTE, inner_w - 12.0).max(18.0);
            note = Some(Rect::new(PAD + 6.0, y, inner_w - 12.0, h));
            y += h + 8.0;
        }
        let (mut card, mut lines, mut add) = (None, vec![], None);
        if self.radio == Some(true) && !self.devices.is_empty() {
            let mut at = y + 4.0;
            for line in self.order() {
                let h = match line {
                    Line::Heading(_) => HEADING,
                    Line::Device(_) => ROW,
                };
                lines.push((line, Rect::new(PAD + 4.0, at, inner_w - 8.0, h)));
                at += h;
            }
            let r = Rect::new(PAD, y, inner_w, at + 4.0 - y);
            y += r.h + 10.0;
            card = Some(r);
        }
        if self.radio == Some(true) {
            add = Some(Rect::new(PAD, y, inner_w, ROW + 8.0));
            y += ROW + 8.0 + 10.0;
        }
        Frame {
            height: y + FOOTER + PAD,
            switch,
            note,
            card,
            lines,
            add,
            footer: Rect::new(right - 220.0, y, 220.0, FOOTER),
        }
    }

    pub fn height(&self, gfx: &Gfx) -> f32 {
        self.frame(gfx).height
    }

    pub fn paint(&self, p: &Painter, c: &Palette, hot: Option<Spot>) {
        let f = self.frame(p.gfx);
        let lit = |spot: Spot, r: Rect| {
            if hot == Some(spot) {
                p.fill(r, 4.0, c.hover);
            }
        };
        let back = Rect::new(PAD, PAD, 32.0, 32.0);
        lit(Spot::Back, back);
        p.glyph('\u{E72B}', back, 14.0, c.text);
        let title = Rect::new(back.x + back.w + 8.0, PAD, 200.0, 32.0);
        p.text("Bluetooth", title, PAGE_TITLE, c.text);
        paint_switch(
            p,
            f.switch,
            self.radio == Some(true),
            hot == Some(Spot::Switch),
            c,
        );
        if let (Some(r), Some(text)) = (f.note, self.note()) {
            p.text_wrapped(t(text), r, NOTE, c.text2);
        }
        if let Some(card) = f.card {
            p.fill(card, 8.0, card_fill(c));
            p.outline(card, 8.0, card_stroke(c));
        }
        for (line, r) in &f.lines {
            match *line {
                Line::Heading(text) => {
                    let at = Rect::new(r.x + 10.0, r.y + 6.0, r.w - 20.0, r.h - 8.0);
                    p.text(t(text), at, SMALL_HEAD, c.text2);
                }
                Line::Device(n) => {
                    let d = &self.devices[n];
                    lit(Spot::Device(n), *r);
                    let sub = if self.connecting.as_deref() == Some(d.id.as_str()) {
                        t("Connecting…").to_string()
                    } else if !d.connected {
                        t("Paired – click to connect").to_string()
                    } else if let Some(b) = d.battery {
                        format!("{} · {} {b} %", t("Connected"), t("Battery"))
                    } else {
                        t("Connected").to_string()
                    };
                    let end = d.battery.filter(|_| d.connected).map(battery_glyph);
                    paint_row(p, *r, glyph(d.class), &d.name, &sub, d.connected, end, c);
                }
            }
        }
        if let Some(r) = f.add {
            p.fill(r, 8.0, card_fill(c));
            p.outline(r, 8.0, card_stroke(c));
            let row = r.inset(4.0);
            lit(Spot::Add, row);
            let sub = t("Looks for devices nearby that are ready to pair");
            paint_row(p, row, '\u{E710}', t("Add device"), sub, false, None, c);
        }
        lit(Spot::Footer, f.footer);
        let link = Rect::new(f.footer.x, f.footer.y, f.footer.w - 30.0, f.footer.h);
        p.text(t("More Bluetooth settings"), link, LINK, c.text2);
        let gear = Rect::new(f.footer.x + f.footer.w - 26.0, f.footer.y, 20.0, f.footer.h);
        p.glyph('\u{E9E9}', gear, 14.0, c.text2);
    }

    pub fn under(&self, gfx: &Gfx, x: f32, y: f32) -> Option<Spot> {
        let f = self.frame(gfx);
        let inside = |r: &Rect| r.contains(x, y);
        if inside(&Rect::new(PAD, PAD, 32.0, 32.0)) {
            return Some(Spot::Back);
        }
        if inside(&f.switch.inset(-4.0)) {
            return Some(Spot::Switch);
        }
        if inside(&f.footer) {
            return Some(Spot::Footer);
        }
        if f.add.as_ref().is_some_and(inside) {
            return Some(Spot::Add);
        }
        f.lines.iter().find_map(|(line, r)| match line {
            Line::Device(n) if inside(r) => Some(Spot::Device(*n)),
            _ => None,
        })
    }

    pub fn click(&mut self, spot: Spot) -> Ask {
        match spot {
            Spot::Switch if self.radio.is_none() => Ask::Settings,
            Spot::Switch => Ask::Radio(self.radio != Some(true)),
            // pairing is done in the settings of Windows for now
            Spot::Add | Spot::Back | Spot::Footer => Ask::Settings,
            Spot::Device(n) => {
                let d = &self.devices[n];
                if d.connected || self.connecting.is_some() {
                    return if d.connected {
                        Ask::Settings
                    } else {
                        Ask::Nothing
                    };
                }
                let id = d.id.clone();
                self.connecting = Some(id.clone());
                let (into, waker) = (self.came.clone(), self.waker);
                std::thread::spawn(move || {
                    let linked = system::bluetooth::connect(&id);
                    if !linked {
                        // what does not connect this way goes to its settings
                        programs_open_settings();
                    }
                    let devices = system::bluetooth::paired();
                    *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(devices);
                    waker.wake();
                });
                Ask::Nothing
            }
        }
    }

    pub fn switched(&mut self, on: bool, here: bool) {
        self.radio = Some(on);
        if here {
            self.switched_at = Some(Instant::now());
        }
        self.devices.clear();
        self.loaded = false;
        // Windows lists the devices a moment after the radio comes on
        self.read(1500);
    }

    /// The radio as Windows tells it; for a moment after a switch here Windows still tells the old state.
    pub fn follow(&mut self, radio: Option<bool>) {
        let waiting = self
            .switched_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(4));
        if radio.is_some() && radio != self.radio && !waiting {
            self.switched(radio == Some(true), false);
        }
    }

    #[cfg(test)]
    pub fn sample(waker: Waker) -> Page {
        let device =
            |name: &str, connected: bool, battery: Option<u8>, major: i32, minor: i32| Device {
                id: name.into(),
                name: name.into(),
                connected,
                battery,
                class: Class {
                    major: Some(major),
                    minor: Some(minor),
                    ..Class::default()
                },
            };
        Page {
            came: Arc::default(),
            waker,
            radio: Some(true),
            devices: vec![
                device("WH-1000XM4", true, Some(70), 4, 6),
                device("MX Master 3", false, None, 5, 0x20),
                device("Pixel 8", false, None, 2, 3),
            ],
            loaded: true,
            connecting: None,
            switched_at: None,
        }
    }
}

fn programs_open_settings() {
    shell::programs::open("ms-settings:bluetooth", "", false);
}

/// A device: its symbol in a circle (filled with the accent when connected), its name and a line under it, a sign at the end.
#[allow(clippy::too_many_arguments)]
fn paint_row(
    p: &Painter,
    r: Rect,
    glyph: char,
    name: &str,
    sub: &str,
    on: bool,
    end: Option<char>,
    c: &Palette,
) {
    let circle = Rect::new(r.x + 8.0, r.y + (r.h - 32.0) / 2.0, 32.0, 32.0);
    let (fill, ink) = if on {
        (c.accent, on_accent(c))
    } else {
        (c.hover, c.text)
    };
    p.fill(circle, 16.0, fill);
    p.glyph(glyph, circle, 15.0, ink);
    let x = circle.x + 32.0 + 12.0;
    let w = r.x + r.w - x - 30.0;
    let style = if on { NAME_ON } else { NAME };
    p.text(name, Rect::new(x, r.y + 5.0, w, 20.0), style, c.text);
    p.text(sub, Rect::new(x, r.y + 24.0, w, 16.0), SUB, c.text2);
    if let Some(end) = end {
        p.glyph(
            end,
            Rect::new(r.x + r.w - 28.0, r.y, 18.0, r.h),
            12.0,
            c.text3,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signs_of_devices_and_batteries() {
        let headphones = Class {
            major: Some(4),
            minor: Some(6),
            ..Class::default()
        };
        assert_eq!(glyph(headphones), '\u{E7F6}');
        let mouse = Class {
            le_category: Some(15),
            le_sub: Some(2),
            ..Class::default()
        };
        assert_eq!(glyph(mouse), '\u{E962}');
        assert_eq!(glyph(Class::default()), '\u{E702}');
        assert_eq!(battery_glyph(100), '\u{E83F}');
        assert_eq!(battery_glyph(70), '\u{E857}');
        assert_eq!(battery_glyph(0), '\u{E850}');
    }
}
