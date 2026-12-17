//! The page of Bluetooth in the control center: the paired devices, connected ones on top with their battery, the radio,
//! and adding a device: "Add device" looks for devices nearby for a minute, a click pairs one. A PIN to compare is shown
//! in the row with Pair / Cancel, a PIN to type on the device is shown; a device that wants a PIN typed here goes to the
//! settings of Windows.

use super::wifi::paint_switch;
use super::{FOOTER, LINK, PAD, PAGE_HEAD, PAGE_TITLE, WIDTH, card_fill, card_stroke, on_accent};
use logic::text::t;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use system::bluetooth::{Class, Device, Found, Paired, Prompt, Search};
use ui::*;

const ROW: f32 = 46.0;
const HEADING: f32 = 26.0;
const NAME: Style = Style::new(Font::Text, 13.0, Align::Start);
const NAME_ON: Style = Style::new(Font::Semibold, 13.0, Align::Start);
const SUB: Style = Style::new(Font::Text, 11.5, Align::Start);
const SMALL_HEAD: Style = Style::new(Font::Semibold, 11.5, Align::Start);
const NOTE: Style = Style::new(Font::Text, 12.5, Align::Start);
const BUTTON: Style = Style::new(Font::Text, 12.5, Align::Middle);
/// An iPhone shows itself only while its Bluetooth settings are open: the search takes a minute.
const SEARCH: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Back,
    Switch,
    Device(usize),
    Add,
    Nearby(usize),
    Yes,
    No,
    Again,
    Footer,
}

/// What a click asks of the control center.
pub(super) enum Ask {
    Nothing,
    Radio(bool),
    Settings,
    /// The page changed its height.
    Again,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Heading(&'static str),
    Device(usize),
}

/// The parts of the card of the devices nearby.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Near {
    Heading,
    Searching,
    Device(usize),
    /// Under the device: does it show the same PIN?
    Confirm,
    Empty,
    Again,
}

/// From the thread that pairs.
enum News {
    Prompt(Prompt),
    Paired(String, Paired),
}

struct Frame {
    height: f32,
    switch: Rect,
    note: Option<Rect>,
    card: Option<Rect>,
    lines: Vec<(Line, Rect)>,
    add: Option<Rect>,
    nearby: Option<Rect>,
    near: Vec<(Near, Rect)>,
    footer: Rect,
}

/// The buttons under the PIN to compare.
fn answers(r: Rect) -> (Rect, Rect) {
    let yes = Rect::new(r.x + r.w - 8.0 - 96.0, r.y + r.h - 8.0 - 30.0, 96.0, 30.0);
    let no = Rect::new(yes.x - 8.0 - 96.0, yes.y, 96.0, 30.0);
    (yes, no)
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
    /// Looking for devices nearby, and till when.
    search: Option<Search>,
    search_until: Option<Instant>,
    found_changed: Arc<AtomicBool>,
    /// The devices found nearby; None before "Add device".
    nearby: Option<Vec<Found>>,
    /// The device being paired, a note under a device, the PIN to compare.
    pairing: Option<String>,
    note: Option<(String, String)>,
    confirm: Option<(String, Sender<bool>)>,
    news: Arc<Mutex<Vec<News>>>,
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
            search: None,
            search_until: None,
            found_changed: Arc::default(),
            nearby: None,
            pairing: None,
            note: None,
            confirm: None,
            news: Arc::default(),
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
        let mut changed = self.take_news();
        if self.found_changed.swap(false, Ordering::Relaxed)
            && let Some(search) = &self.search
        {
            self.nearby = Some(search.found());
            changed = true;
        }
        let Some(devices) = came else { return changed };
        self.devices = devices;
        self.loaded = true;
        self.connecting = None;
        true
    }

    /// What the pairing told.
    fn take_news(&mut self) -> bool {
        let news = std::mem::take(&mut *self.news.lock().unwrap_or_else(PoisonError::into_inner));
        let changed = !news.is_empty();
        for n in news {
            let id = self.pairing.clone().unwrap_or_default();
            match n {
                News::Prompt(Prompt::Show(pin)) => {
                    self.note = Some((
                        id,
                        t("Type {0} on the device and press Enter").replace("{0}", &pin),
                    ));
                }
                News::Prompt(Prompt::Confirm(pin, answer)) => {
                    self.note = Some((
                        id,
                        t("Does the device show the PIN {0}?").replace("{0}", &pin),
                    ));
                    self.confirm = Some((pin, answer));
                }
                News::Paired(id, result) => {
                    self.pairing = None;
                    self.confirm = None;
                    let note = match result {
                        Paired::Done => {
                            // now among the paired devices (Windows connects it)
                            if let Some(s) = &self.search {
                                s.forget(&id);
                            }
                            if let Some(list) = &mut self.nearby {
                                list.retain(|f| f.id != id);
                            }
                            self.note = None;
                            self.read(0);
                            continue;
                        }
                        Paired::Cancelled => t("Pairing cancelled.").to_string(),
                        Paired::InSettings => {
                            t("This device pairs in the settings of Windows.").to_string()
                        }
                        Paired::Failed(why) => {
                            let text = "Could not pair ({0}). Put the device into pairing mode and try again.";
                            t(text).replace("{0}", &why)
                        }
                    };
                    self.note = Some((id, note));
                }
            }
        }
        changed
    }

    /// Once a second: the search ends after a minute. True when the page changed.
    pub fn tick(&mut self) -> bool {
        let over = self.search_until.is_some_and(|at| Instant::now() > at);
        if over {
            self.stop_search();
        }
        over
    }

    fn stop_search(&mut self) {
        if let Some(s) = &mut self.search {
            s.stop();
        }
        self.search_until = None;
    }

    fn start_search(&mut self) {
        self.stop_search();
        let (changed, waker) = (self.found_changed.clone(), self.waker);
        let search = Search::start(move || {
            changed.store(true, Ordering::Relaxed);
            waker.wake();
        });
        self.nearby = Some(search.found());
        self.search = Some(search);
        self.search_until = Some(Instant::now() + SEARCH);
        self.note = None;
    }

    fn searching(&self) -> bool {
        self.search.as_ref().is_some_and(Search::running)
    }

    fn pair(&mut self, n: usize) {
        let Some(f) = self.nearby.as_ref().and_then(|list| list.get(n)) else {
            return;
        };
        if self.pairing.is_some() {
            return;
        }
        let id = f.id.clone();
        self.pairing = Some(id.clone());
        self.note = None;
        // looking on while pairing slows it down
        self.stop_search();
        let (news, waker) = (self.news.clone(), self.waker);
        std::thread::spawn(move || {
            let tell = news.clone();
            let result = system::bluetooth::pair(&id, move |prompt| {
                tell.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(News::Prompt(prompt));
                waker.wake();
            });
            if result == Paired::InSettings {
                programs_open_settings();
            }
            news.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(News::Paired(id, result));
            waker.wake();
        });
    }

    fn answer(&mut self, yes: bool) {
        if let Some((_, answer)) = self.confirm.take() {
            let _ = answer.send(yes);
        }
        if !yes {
            self.note = None;
        }
    }

    /// The devices nearby, the one being paired first.
    fn nearby_order(&self) -> Vec<usize> {
        let Some(list) = &self.nearby else {
            return vec![];
        };
        let mut order: Vec<usize> = (0..list.len()).collect();
        order.sort_by_key(|&n| self.pairing.as_deref() != Some(list[n].id.as_str()));
        order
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
        let (mut nearby, mut near) = (None, vec![]);
        if self.radio == Some(true) && self.nearby.is_none() {
            add = Some(Rect::new(PAD, y, inner_w, ROW + 8.0));
            y += ROW + 8.0 + 10.0;
        } else if self.radio == Some(true) {
            let mut at = y + 4.0;
            let mut push = |part: Near, h: f32| {
                near.push((part, Rect::new(PAD + 4.0, at, inner_w - 8.0, h)));
                at += h;
            };
            push(Near::Heading, HEADING);
            if self.searching() {
                push(Near::Searching, 30.0);
            }
            let confirm_id = self.confirm.as_ref().and(self.pairing.as_deref());
            let list = self.nearby.as_deref().unwrap_or_default();
            for n in self.nearby_order() {
                push(Near::Device(n), ROW);
                if confirm_id == Some(list[n].id.as_str()) {
                    push(Near::Confirm, 70.0);
                }
            }
            if list.is_empty() && !self.searching() {
                let text = t(EMPTY);
                push(
                    Near::Empty,
                    gfx.wrapped_height(text, NOTE, inner_w - 24.0) + 12.0,
                );
            }
            if !self.searching() && self.pairing.is_none() {
                push(Near::Again, ROW);
            }
            let r = Rect::new(PAD, y, inner_w, at + 4.0 - y);
            y += r.h + 10.0;
            nearby = Some(r);
        }
        let y = y.max(super::floor() - FOOTER - PAD);
        Frame {
            height: y + FOOTER + PAD,
            switch,
            note,
            card,
            lines,
            add,
            nearby,
            near,
            footer: Rect::new(right - 220.0, y, 220.0, FOOTER),
        }
    }

    pub fn height(&self, gfx: &Gfx) -> f32 {
        self.frame(gfx).height
    }

    pub fn paint(&self, p: &Painter, c: &Palette, hot: Hover<Spot>) {
        let f = self.frame(p.gfx);
        let lit = |spot: Spot, r: Rect| {
            hot.fill(p, spot, r, CONTROL_RADIUS, c.hover);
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
            hot.is(Spot::Switch),
            c,
        );
        if let (Some(r), Some(text)) = (f.note, self.note()) {
            p.text_wrapped(t(text), r, NOTE, c.text2);
        }
        if let Some(card) = f.card {
            p.fill(card, CARD_RADIUS, card_fill(c));
            p.outline(card, CARD_RADIUS, card_stroke(c));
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
            p.fill(r, CARD_RADIUS, card_fill(c));
            p.outline(r, CARD_RADIUS, card_stroke(c));
            let row = r.inset(4.0);
            lit(Spot::Add, row);
            let sub = t("Looks for devices nearby that are ready to pair");
            paint_row(p, row, '\u{E710}', t("Add device"), sub, false, None, c);
        }
        if let Some(card) = f.nearby {
            p.fill(card, CARD_RADIUS, card_fill(c));
            p.outline(card, CARD_RADIUS, card_stroke(c));
        }
        self.paint_nearby(p, &f, c, hot);
        lit(Spot::Footer, f.footer);
        let link = Rect::new(f.footer.x, f.footer.y, f.footer.w - 30.0, f.footer.h);
        p.text(t("More Bluetooth settings"), link, LINK, c.text2);
        let gear = Rect::new(f.footer.x + f.footer.w - 26.0, f.footer.y, 20.0, f.footer.h);
        p.glyph('\u{E9E9}', gear, 14.0, c.text2);
    }

    fn paint_nearby(&self, p: &Painter, f: &Frame, c: &Palette, hot: Hover<Spot>) {
        let lit = |spot: Spot, r: Rect| {
            hot.fill(p, spot, r, CONTROL_RADIUS, c.hover);
        };
        let list = self.nearby.as_deref().unwrap_or_default();
        for (part, r) in &f.near {
            let r = *r;
            match *part {
                Near::Heading => {
                    let at = Rect::new(r.x + 10.0, r.y + 6.0, r.w - 20.0, r.h - 8.0);
                    p.text(t("Devices nearby"), at, SMALL_HEAD, c.text2);
                }
                Near::Searching => {
                    p.glyph(
                        '\u{E721}',
                        Rect::new(r.x + 14.0, r.y, 20.0, r.h),
                        13.0,
                        c.accent,
                    );
                    let at = Rect::new(r.x + 44.0, r.y, r.w - 52.0, r.h);
                    p.text(t("Searching for devices nearby…"), at, SUB, c.text2);
                }
                Near::Device(n) => {
                    let d = &list[n];
                    let pairing = self.pairing.as_deref() == Some(d.id.as_str());
                    if !pairing {
                        lit(Spot::Nearby(n), r);
                    }
                    let sub = match &self.note {
                        Some((id, note)) if *id == d.id && self.confirm.is_none() => note.clone(),
                        _ if pairing => t("Pairing…").to_string(),
                        _ if d.le => "Bluetooth LE".to_string(),
                        _ => "Bluetooth".to_string(),
                    };
                    let end = (!pairing).then_some('\u{E710}');
                    paint_row(p, r, glyph(d.class), &d.name, &sub, false, end, c);
                }
                Near::Confirm => {
                    let question = self.note.as_ref().map_or("", |(_, n)| n.as_str());
                    let text = Rect::new(r.x + 52.0, r.y, r.w - 60.0, 18.0);
                    p.text(question, text, NOTE, c.text);
                    let (yes, no) = answers(r);
                    p.fill(yes, CONTROL_RADIUS, c.accent);
                    lit(Spot::Yes, yes);
                    p.text(t("Pair"), yes, BUTTON, on_accent(c));
                    p.fill(no, CONTROL_RADIUS, c.control);
                    p.outline(no, CONTROL_RADIUS, c.control_stroke);
                    lit(Spot::No, no);
                    p.text(t("Cancel"), no, BUTTON, c.text);
                }
                Near::Empty => {
                    let at = Rect::new(r.x + 10.0, r.y + 6.0, r.w - 20.0, r.h - 6.0);
                    p.text_wrapped(t(EMPTY), at, NOTE, c.text2);
                }
                Near::Again => {
                    lit(Spot::Again, r);
                    paint_row(p, r, '\u{E72C}', t("Search again"), "", false, None, c);
                }
            }
        }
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
        for (part, r) in &f.near {
            let spot = match *part {
                Near::Device(n) if inside(r) => Some(Spot::Nearby(n)),
                Near::Again if inside(r) => Some(Spot::Again),
                Near::Confirm => {
                    let (yes, no) = answers(*r);
                    match () {
                        _ if inside(&yes) => Some(Spot::Yes),
                        _ if inside(&no) => Some(Spot::No),
                        _ => None,
                    }
                }
                _ => None,
            };
            if spot.is_some() {
                return spot;
            }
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
            Spot::Add | Spot::Again => {
                self.start_search();
                Ask::Again
            }
            Spot::Nearby(n) => {
                self.pair(n);
                Ask::Again
            }
            Spot::Yes | Spot::No => {
                self.answer(spot == Spot::Yes);
                Ask::Again
            }
            Spot::Back | Spot::Footer => Ask::Settings,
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
            search: None,
            search_until: None,
            found_changed: Arc::default(),
            nearby: None,
            pairing: None,
            note: None,
            confirm: None,
            news: Arc::default(),
        }
    }

    /// Devices found nearby, one of them asking to compare its PIN.
    #[cfg(test)]
    pub fn sample_pairing(waker: Waker) -> Page {
        let found = |name: &str, le: bool, major: Option<i32>| Found {
            id: name.into(),
            name: name.into(),
            le,
            signal: None,
            class: Class {
                major,
                minor: Some(6),
                ..Class::default()
            },
        };
        let mut page = Page::sample(waker);
        page.nearby = Some(vec![
            found("Galaxy Buds2", false, Some(4)),
            found("Keyboard K380", true, None),
        ]);
        page.pairing = Some("Galaxy Buds2".into());
        page.note = Some((
            "Galaxy Buds2".into(),
            t("Does the device show the PIN {0}?").replace("{0}", "482913"),
        ));
        page.confirm = Some(("482913".into(), std::sync::mpsc::channel().0));
        page
    }
}

const EMPTY: &str = "No devices found. Put the device into pairing mode (an iPhone: Settings → Bluetooth open) and search again.";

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
