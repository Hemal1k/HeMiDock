//! The page of the Wi-Fi in the control center: the networks around, connecting with a key, disconnecting, the radio.

use super::{FOOTER, LINK, PAD, PAGE_HEAD, PAGE_TITLE, WIDTH, card_fill, card_stroke, on_accent};
use logic::text::{t, t1};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use system::wifi::{Network, Outcome, Problem};
use ui::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

const ROW: f32 = 46.0;
const HEADING: f32 = 26.0;
/// The list scrolls when it is longer.
const LIST_MOST: f32 = 340.0;
const NAME: Style = Style::new(Font::Text, 13.0, Align::Start);
const NAME_ON: Style = Style::new(Font::Semibold, 13.0, Align::Start);
const SUB: Style = Style::new(Font::Text, 11.5, Align::Start);
const SMALL_HEAD: Style = Style::new(Font::Semibold, 11.5, Align::Start);
const NOTE: Style = Style::new(Font::Text, 12.5, Align::Start);
const BUTTON: Style = Style::new(Font::Text, 12.5, Align::Middle);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Back,
    Refresh,
    Switch,
    /// The status line, when it leads to the settings of the location.
    Status,
    Row(usize),
    Field,
    Automatic,
    Connect,
    Disconnect,
    Footer,
}

/// What came from the threads.
enum Came {
    Networks(Result<Vec<Network>, Problem>, Option<String>, Vec<String>),
    ScanDone,
    /// The network found: the connection begins on the thread of the windows.
    Ready(String, system::wifi::Prepared),
    Done(String, Outcome),
}

/// A line of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Heading(&'static str),
    Network(usize),
    Details(usize),
}

/// The parts of an unfolded network.
#[derive(Default)]
struct Details {
    label: Option<Rect>,
    field: Option<Rect>,
    automatic: Option<Rect>,
    button: Option<Rect>,
    message: Option<Rect>,
}

struct Frame {
    height: f32,
    refresh: Rect,
    switch: Rect,
    status: Rect,
    /// The card of the list and the part of it shown.
    card: Option<Rect>,
    view: Rect,
    /// The lines, in the list without the scroll.
    lines: Vec<(Line, Rect)>,
    details: Details,
    footer: Rect,
}

pub(super) struct Page {
    came: Arc<Mutex<Vec<Came>>>,
    waker: Waker,
    /// The radio, as the status of Windows tells it.
    pub radio: Option<bool>,
    networks: Vec<Network>,
    connected: Option<String>,
    known: Vec<String>,
    problem: Option<Problem>,
    scanning: bool,
    scan_again: bool,
    /// Windows tells a new connection only a moment later: the network stays shown as connected for a few seconds.
    just_connected: Option<(String, Instant)>,
    /// The network unfolded: its key, the choice to connect automatically and what happened.
    open: Option<String>,
    field: TextField,
    key_shown: bool,
    automatic: bool,
    message: Option<String>,
    busy: bool,
    scroll: f32,
    /// When the radio was switched here.
    switched_at: Option<Instant>,
}

fn push(into: &Arc<Mutex<Vec<Came>>>, waker: Waker, came: Came) {
    into.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(came);
    waker.wake();
}

fn read(into: &Arc<Mutex<Vec<Came>>>, waker: Waker, fresh: bool) -> bool {
    let networks = system::wifi::networks(fresh);
    let found = networks.as_ref().is_ok_and(|n| !n.is_empty());
    let came = Came::Networks(networks, system::wifi::connected(), system::wifi::known());
    push(into, waker, came);
    found
}

impl Page {
    pub fn new(waker: Waker, radio: Option<bool>) -> Page {
        let mut page = Page {
            radio,
            ..Page::empty(waker)
        };
        page.scan();
        page
    }

    /// One scan at a time: asked again while one runs, one more follows it (two at once made the driver refuse the second).
    pub fn scan(&mut self) {
        if self.radio == Some(false) {
            self.networks.clear();
            self.open = None;
            return;
        }
        if self.scanning {
            self.scan_again = true;
            return;
        }
        self.scanning = true;
        let (into, waker) = (self.came.clone(), self.waker);
        std::thread::spawn(move || {
            // the last scan of Windows at once, then a new one
            read(&into, waker, false);
            if !read(&into, waker, true) {
                // right after Wi-Fi is switched on the first scan often finds nothing yet
                std::thread::sleep(Duration::from_millis(2500));
                read(&into, waker, true);
            }
            push(&into, waker, Came::ScanDone);
        });
    }

    /// What came from the threads; true when the page changed.
    pub fn take(&mut self) -> bool {
        let came = std::mem::take(&mut *self.came.lock().unwrap_or_else(PoisonError::into_inner));
        let changed = !came.is_empty();
        for c in came {
            match c {
                Came::Networks(networks, connected, known) => {
                    match networks {
                        Ok(list) => {
                            self.problem = None;
                            // a failed scan keeps the list
                            if !list.is_empty() || self.networks.is_empty() {
                                self.networks = list;
                            }
                        }
                        Err(problem) => {
                            if self.networks.is_empty() || problem != Problem::Failed {
                                self.problem = Some(problem);
                            }
                        }
                    }
                    self.connected = connected;
                    self.known = known;
                }
                Came::ScanDone => {
                    self.scanning = false;
                    if std::mem::take(&mut self.scan_again) {
                        self.scan();
                    }
                }
                Came::Ready(ssid, prepared) => self.begin(ssid, prepared),
                Came::Done(ssid, outcome) => self.connected_or_not(ssid, outcome),
            }
        }
        changed
    }

    fn connected_or_not(&mut self, ssid: String, outcome: Outcome) {
        self.busy = false;
        let secured = self.network(&ssid).is_some_and(|n| n.secured);
        let message = match outcome {
            Outcome::Connected => {
                self.just_connected = Some((ssid.clone(), Instant::now()));
                self.open = None;
                self.message = None;
                self.field.clear();
                self.read_again(0);
                return;
            }
            Outcome::BadKey if secured && !self.key_shown => {
                self.key_shown = true;
                t("The saved key no longer works. Enter the network security key.").to_string()
            }
            Outcome::BadKey if self.field.text().is_empty() => {
                t("Enter the network security key.").to_string()
            }
            Outcome::BadKey => t("The security key is not correct.").to_string(),
            Outcome::NoAnswer => t("The network did not respond. Try again.").to_string(),
            Outcome::NotAvailable => t("The network is no longer available.").to_string(),
            Outcome::Failed(why) => t1("Could not connect ({0}).", &why),
        };
        if self.open.as_deref() == Some(ssid.as_str()) {
            self.message = Some(message);
        }
    }

    fn read_again(&self, after: u64) {
        let (into, waker) = (self.came.clone(), self.waker);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(after));
            read(&into, waker, false);
        });
    }

    fn network(&self, ssid: &str) -> Option<&Network> {
        self.networks.iter().find(|n| n.ssid == ssid)
    }

    /// The network connected now, also one just connected that Windows does not tell yet.
    fn connected_now(&self) -> Option<&str> {
        if let Some(c) = &self.connected {
            return Some(c);
        }
        let (ssid, at) = self.just_connected.as_ref()?;
        (at.elapsed() < Duration::from_secs(10)).then_some(ssid.as_str())
    }

    /// The connected network on top under its own heading, the others under theirs.
    fn order(&self) -> Vec<Line> {
        let connected = self.connected_now();
        let mut lines = vec![];
        let on = self
            .networks
            .iter()
            .position(|n| Some(n.ssid.as_str()) == connected);
        let add = |lines: &mut Vec<Line>, n: usize| {
            lines.push(Line::Network(n));
            if self.open.as_deref() == Some(self.networks[n].ssid.as_str()) {
                lines.push(Line::Details(n));
            }
        };
        if let Some(on) = on {
            lines.push(Line::Heading("Connected"));
            add(&mut lines, on);
            if self.networks.len() > 1 {
                lines.push(Line::Heading("Available networks"));
            }
        }
        for n in (0..self.networks.len()).filter(|&n| Some(n) != on) {
            add(&mut lines, n);
        }
        lines
    }

    fn status_text(&self) -> String {
        match (self.radio, self.problem) {
            (Some(false), _) => t("Wi-Fi is turned off.").to_string(),
            (_, Some(Problem::NoAccessByPolicy)) => t("Windows does not allow scanning for Wi-Fi networks: the location is turned off by a policy (often set by a privacy tool). Without it only More Wi-Fi settings can list the networks.").to_string(),
            (_, Some(Problem::NoAccess)) => format!(
                "{} {}",
                t("Windows does not allow scanning for Wi-Fi networks. Turn on location access for desktop apps (Settings → Privacy & security → Location), or use More Wi-Fi settings."),
                t("Click to open the settings of the location.")
            ),
            (_, Some(Problem::NoAdapter)) => t("No Wi-Fi adapter found.").to_string(),
            (_, Some(Problem::Failed)) => t("Wi-Fi networks could not be scanned. Location access may be turned off for desktop apps.").to_string(),
            _ if self.scanning => t("Searching for networks…").to_string(),
            _ if self.networks.is_empty() => t("No networks found.").to_string(),
            _ => match self.connected_now() {
                Some(name) => t1("Connected to {0}", name),
                None => t("Not connected").to_string(),
            },
        }
    }

    fn details_height(&self, n: usize, gfx: &Gfx, details: &mut Details, at: Rect) -> f32 {
        let network = &self.networks[n];
        let x = at.x + 44.0;
        let w = at.w - 44.0 - 8.0;
        let mut y = at.y + 4.0;
        if self.connected_now() == Some(network.ssid.as_str()) {
            details.button = Some(Rect::new(at.x + at.w - 8.0 - 110.0, y, 110.0, 32.0));
            y += 32.0 + 8.0;
        } else {
            if network.secured && self.key_shown {
                details.label = Some(Rect::new(x, y, w, 18.0));
                y += 20.0;
                details.field = Some(Rect::new(x, y, w, 32.0));
                y += 32.0 + 8.0;
            }
            details.automatic = Some(Rect::new(x, y, w - 110.0, 32.0));
            details.button = Some(Rect::new(at.x + at.w - 8.0 - 100.0, y, 100.0, 32.0));
            y += 32.0 + 8.0;
        }
        if let Some(m) = &self.message {
            let h = gfx.wrapped_height(m, NOTE, w);
            details.message = Some(Rect::new(x, y, w, h));
            y += h + 8.0;
        }
        y - at.y
    }

    fn frame(&self, gfx: &Gfx) -> Frame {
        let inner_w = WIDTH - 2.0 * PAD;
        let right = PAD + inner_w;
        let switch = Rect::new(right - 44.0, PAD + 6.0, 40.0, 20.0);
        let refresh = Rect::new(switch.x - 8.0 - 32.0, PAD, 32.0, 32.0);
        let mut y = PAD + PAGE_HEAD + 8.0;
        let text = self.status_text();
        let h = gfx.wrapped_height(&text, NOTE, inner_w - 12.0).max(18.0);
        let status = Rect::new(PAD + 6.0, y, inner_w - 12.0, h);
        y += h + 8.0;
        let (mut lines, mut details) = (vec![], Details::default());
        let mut card = None;
        let mut view = Rect::new(PAD, y, inner_w, 0.0);
        if !self.networks.is_empty() {
            let mut at = 4.0;
            for line in self.order() {
                let h = match line {
                    Line::Heading(_) => HEADING,
                    Line::Network(_) => ROW,
                    Line::Details(n) => {
                        let r = Rect::new(PAD + 4.0, y + at, inner_w - 8.0, 0.0);
                        self.details_height(n, gfx, &mut details, r)
                    }
                };
                lines.push((line, Rect::new(PAD + 4.0, y + at, inner_w - 8.0, h)));
                at += h;
            }
            let shown = (at + 4.0).min(LIST_MOST);
            let r = Rect::new(PAD, y, inner_w, shown);
            view = Rect::new(r.x, r.y + 4.0, r.w, r.h - 8.0);
            card = Some(r);
            y += shown + 10.0;
        }
        let y = y.max(super::floor() - FOOTER - PAD);
        let footer = Rect::new(right - 200.0, y, 200.0, FOOTER);
        Frame {
            height: y + FOOTER + PAD,
            refresh,
            switch,
            status,
            card,
            view,
            lines,
            details,
            footer,
        }
    }

    pub fn height(&self, gfx: &Gfx) -> f32 {
        self.frame(gfx).height
    }

    fn most_scroll(&self, f: &Frame) -> f32 {
        let content = f.lines.last().map_or(0.0, |(_, r)| r.y + r.h - f.view.y);
        (content - f.view.h).max(0.0)
    }

    pub fn wheel(&mut self, gfx: &Gfx, by: f32) -> bool {
        let f = self.frame(gfx);
        let before = self.scroll;
        self.scroll = (self.scroll - by * 48.0).clamp(0.0, self.most_scroll(&f));
        self.scroll != before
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
        p.text("Wi-Fi", title, PAGE_TITLE, c.text);
        lit(Spot::Refresh, f.refresh);
        p.glyph('\u{E72C}', f.refresh, 13.0, c.text);
        paint_switch(
            p,
            f.switch,
            self.radio == Some(true),
            hot.is(Spot::Switch),
            c,
        );
        let ink = if self.problem == Some(Problem::NoAccess) && hot.is(Spot::Status) {
            c.text
        } else {
            c.text2
        };
        p.text_wrapped(&self.status_text(), f.status, NOTE, ink);
        if let Some(card) = f.card {
            p.fill(card, CARD_RADIUS, card_fill(c));
            p.outline(card, CARD_RADIUS, card_stroke(c));
            p.clip(f.view, |p| self.paint_lines(p, &f, c, hot));
        }
        lit(Spot::Footer, f.footer);
        let link = Rect::new(f.footer.x, f.footer.y, f.footer.w - 30.0, f.footer.h);
        p.text(t("More Wi-Fi settings"), link, LINK, c.text2);
        let gear = Rect::new(f.footer.x + f.footer.w - 26.0, f.footer.y, 20.0, f.footer.h);
        p.glyph('\u{E9E9}', gear, 14.0, c.text2);
    }

    fn paint_lines(&self, p: &Painter, f: &Frame, c: &Palette, hot: Hover<Spot>) {
        let up = |r: Rect| Rect::new(r.x, r.y - self.scroll, r.w, r.h);
        let connected = self.connected_now();
        for (line, r) in &f.lines {
            let r = up(*r);
            match *line {
                Line::Heading(text) => {
                    let at = Rect::new(r.x + 10.0, r.y + 6.0, r.w - 20.0, r.h - 8.0);
                    p.text(t(text), at, SMALL_HEAD, c.text2);
                }
                Line::Network(n) => {
                    let network = &self.networks[n];
                    let on = connected == Some(network.ssid.as_str());
                    hot.fill(p, Spot::Row(n), r, CONTROL_RADIUS, c.hover);
                    let circle = Rect::new(r.x + 8.0, r.y + (r.h - 32.0) / 2.0, 32.0, 32.0);
                    let (fill, ink) = if on {
                        (c.accent, on_accent(c))
                    } else {
                        (c.hover, c.text)
                    };
                    p.fill(circle, 16.0, fill);
                    // the whole fan faint under the bars it has
                    p.glyph('\u{E701}', circle, 15.0, ink.with_alpha(90));
                    p.glyph(crate::status::wifi_glyph(network.bars), circle, 15.0, ink);
                    let x = circle.x + 32.0 + 12.0;
                    let w = r.x + r.w - x - 30.0;
                    let style = if on { NAME_ON } else { NAME };
                    p.text(
                        &network.ssid,
                        Rect::new(x, r.y + 5.0, w, 20.0),
                        style,
                        c.text,
                    );
                    let sub = Rect::new(x, r.y + 24.0, w, 16.0);
                    p.text(&network.details, sub, SUB, c.text2);
                    if network.secured {
                        let lock = Rect::new(r.x + r.w - 28.0, r.y, 18.0, r.h);
                        p.glyph('\u{E72E}', lock, 12.0, c.text3);
                    }
                }
                Line::Details(_) => {}
            }
        }
        let d = &f.details;
        if let Some(r) = d.label {
            p.text(t("Network security key"), up(r), SUB, c.text2);
        }
        if let Some(r) = d.field {
            let r = up(r);
            p.fill(r, CONTROL_RADIUS, c.control);
            p.outline(r, CONTROL_RADIUS, c.control_stroke);
            p.fill(
                Rect::new(r.x + 1.0, r.y + r.h - 2.0, r.w - 2.0, 2.0),
                1.0,
                c.accent,
            );
            let text = Rect::new(r.x + 10.0, r.y, r.w - 20.0, r.h);
            self.field.paint(p, text, "", c);
            let caret = text.x + self.field.caret_x(p.gfx).min(text.w);
            p.fill(Rect::new(caret, r.y + 7.0, 1.0, r.h - 14.0), 0.0, c.text);
        }
        if let Some(r) = d.automatic {
            let r = up(r);
            let bx = Rect::new(r.x, r.y + 7.0, 18.0, 18.0);
            if self.automatic {
                p.fill(bx, 4.0, c.accent);
                p.glyph('\u{E73E}', bx, 11.0, on_accent(c));
            } else {
                p.outline(bx, 4.0, c.text2);
            }
            hot.fill(p, Spot::Automatic, bx, 4.0, c.hover);
            let text = Rect::new(r.x + 26.0, r.y, r.w - 26.0, r.h);
            p.text(t("Connect automatically"), text, NOTE, c.text);
        }
        if let Some(r) = d.button {
            let r = up(r);
            let disconnect = d.automatic.is_none();
            let (spot, text) = if disconnect {
                (Spot::Disconnect, t("Disconnect"))
            } else {
                (Spot::Connect, t("Connect"))
            };
            let (fill, ink) = if disconnect {
                (c.control, c.text)
            } else {
                (c.accent, on_accent(c))
            };
            p.fill(r, CONTROL_RADIUS, fill);
            if disconnect {
                p.outline(r, CONTROL_RADIUS, c.control_stroke);
            }
            if self.busy {
                p.fill(r, CONTROL_RADIUS, c.hover);
            } else {
                hot.fill(p, spot, r, CONTROL_RADIUS, c.hover);
            }
            p.text(text, r, BUTTON, ink);
        }
        if let (Some(r), Some(m)) = (d.message, &self.message) {
            p.text_wrapped(m, up(r), NOTE, c.text2);
        }
    }

    pub fn under(&self, gfx: &Gfx, x: f32, y: f32) -> Option<Spot> {
        let f = self.frame(gfx);
        let inside = |r: &Rect| r.contains(x, y);
        if inside(&Rect::new(PAD, PAD, 32.0, 32.0)) {
            return Some(Spot::Back);
        }
        if inside(&f.refresh) {
            return Some(Spot::Refresh);
        }
        if inside(&f.switch.inset(-4.0)) {
            return Some(Spot::Switch);
        }
        if inside(&f.status) && self.problem == Some(Problem::NoAccess) {
            return Some(Spot::Status);
        }
        if inside(&f.footer) {
            return Some(Spot::Footer);
        }
        if !inside(&f.view) {
            return None;
        }
        let y = y + self.scroll;
        let inside = |r: &Rect| r.contains(x, y);
        let d = &f.details;
        let parts = [(d.field, Spot::Field), (d.automatic, Spot::Automatic)];
        for (r, spot) in parts {
            if r.as_ref().is_some_and(inside) {
                return Some(spot);
            }
        }
        if d.button.as_ref().is_some_and(inside) {
            return Some(if d.automatic.is_none() {
                Spot::Disconnect
            } else {
                Spot::Connect
            });
        }
        f.lines.iter().find_map(|(line, r)| match line {
            Line::Network(n) if inside(r) => Some(Spot::Row(*n)),
            _ => None,
        })
    }

    /// A click; true when the radio is to be switched.
    pub fn click(&mut self, spot: Spot) -> bool {
        match spot {
            Spot::Refresh => self.scan(),
            Spot::Switch => return true,
            Spot::Row(n) => {
                let ssid = self.networks[n].ssid.clone();
                if self.open.as_deref() == Some(ssid.as_str()) {
                    self.open = None;
                } else {
                    // a network Windows knows asks for the key only when it no longer works
                    self.key_shown = !self.known.contains(&ssid);
                    self.open = Some(ssid);
                    self.message = None;
                    self.field.clear();
                }
            }
            Spot::Automatic => self.automatic = !self.automatic,
            Spot::Connect => self.connect(),
            Spot::Disconnect => {
                self.just_connected = None;
                self.open = None;
                let (into, waker) = (self.came.clone(), self.waker);
                std::thread::spawn(move || {
                    system::wifi::disconnect();
                    std::thread::sleep(Duration::from_millis(800));
                    read(&into, waker, false);
                });
            }
            Spot::Back | Spot::Status | Spot::Field | Spot::Footer => {}
        }
        false
    }

    fn connect(&mut self) {
        let Some(ssid) = self.open.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        self.message = Some(t("Connecting…").to_string());
        let key = self.key_shown.then(|| self.field.text().to_string());
        let automatic = self.automatic;
        let (into, waker) = (self.came.clone(), self.waker);
        // found on a thread, begun here on the thread of the windows (`take`), waited for on a thread again
        std::thread::spawn(move || {
            let came = match system::wifi::prepare(&ssid, key.as_deref(), automatic) {
                Ok(prepared) => Came::Ready(ssid, prepared),
                Err(outcome) => Came::Done(ssid, outcome),
            };
            push(&into, waker, came);
        });
    }

    /// The network found: the connection begins here, on the thread of the windows (Windows shows its own sign-in of
    /// an enterprise network then, not Settings).
    fn begin(&self, ssid: String, prepared: system::wifi::Prepared) {
        let begun = system::wifi::begin(&prepared);
        let (into, waker) = (self.came.clone(), self.waker);
        std::thread::spawn(move || {
            let outcome = system::wifi::finish(prepared, begun);
            push(&into, waker, Came::Done(ssid, outcome));
        });
    }

    /// The radio was switched: a new scan once Windows has it on.
    pub fn switched(&mut self, on: bool) {
        self.radio = Some(on);
        self.problem = None;
        if !on {
            self.networks.clear();
            self.open = None;
            return;
        }
        self.scanning = true;
        let (into, waker) = (self.came.clone(), self.waker);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            push(&into, waker, Came::ScanDone);
        });
        self.scan_again = true;
    }

    pub fn switched_here(&mut self) {
        self.switched_at = Some(Instant::now());
    }

    /// The radio as Windows tells it; for a moment after a switch here Windows still tells the old state.
    pub fn follow(&mut self, radio: Option<bool>) {
        let waiting = self
            .switched_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(4));
        if radio.is_some() && radio != self.radio && !waiting {
            self.switched(radio == Some(true));
        }
    }

    /// Typing goes into the key of the network unfolded.
    pub fn typing(&self) -> bool {
        self.key_shown
            && self
                .open
                .as_ref()
                .and_then(|s| self.network(s))
                .is_some_and(|n| n.secured)
    }

    pub fn char(&mut self, ch: char) -> bool {
        if !self.typing() {
            return false;
        }
        if ch == '\r' {
            self.connect();
        } else if !ch.is_control() {
            self.field.insert(ch.encode_utf8(&mut [0; 4]));
        }
        true
    }

    pub fn key(&mut self, hwnd: HWND, key: VIRTUAL_KEY, m: Mods) -> bool {
        self.typing() && self.field.key(hwnd, key, m)
    }

    /// A sample for the pictures of the tests.
    #[cfg(test)]
    pub fn sample(waker: Waker) -> Page {
        let network = |ssid: &str, bars: u8, secured: bool, details: &str| Network {
            ssid: ssid.into(),
            bars,
            secured,
            details: details.into(),
        };
        Page {
            networks: vec![
                network("Domov", 4, true, "Wi-Fi 6, WPA3-Personal"),
                network("Kavárna", 3, false, "Wi-Fi 5"),
                network("Sousedi 5G", 2, true, "Wi-Fi 5, WPA2-Personal"),
            ],
            connected: Some("Domov".into()),
            known: vec!["Domov".into()],
            open: Some("Sousedi 5G".into()),
            key_shown: true,
            message: Some(t("The security key is not correct.").to_string()),
            ..Page::empty(waker)
        }
    }

    fn empty(waker: Waker) -> Page {
        Page {
            came: Arc::default(),
            waker,
            radio: Some(true),
            networks: vec![],
            connected: None,
            known: vec![],
            problem: None,
            scanning: false,
            scan_again: false,
            just_connected: None,
            open: None,
            field: TextField::secret(),
            key_shown: false,
            automatic: true,
            message: None,
            busy: false,
            scroll: 0.0,
            switched_at: None,
        }
    }

    #[cfg(test)]
    pub fn type_key(&mut self, key: &str) {
        self.field.insert(key);
    }
}

/// A switch: a pill with a knob, filled with the accent when on.
/// A switch whose knob slides to its new side and whose track takes the accent gradually (WinUI ToggleSwitch); the
/// window draws again while `ui::fade::knobs_running()`.
pub(crate) fn paint_switch(p: &Painter, r: Rect, on: bool, hot: bool, c: &Palette) {
    paint_switch_at(p, r, ui::fade::knob(r, on), hot, c);
}

/// A switch with its knob at `k` (0 = off, 1 = on): for a window that does not draw again while it slides.
pub(crate) fn paint_switch_at(p: &Painter, r: Rect, k: f32, hot: bool, c: &Palette) {
    let knob_size = if hot { 14.0 } else { 12.0 };
    let mix = |a: Color, b: Color| -> Color {
        let (a, b) = (a.argb(), b.argb());
        let m = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * k).round() as u8;
        Color(u32::from_be_bytes([m(0), m(1), m(2), m(3)]))
    };
    p.fill(r, r.h / 2.0, mix(c.control, c.accent));
    if k < 1.0 {
        p.outline(
            r,
            r.h / 2.0,
            c.text2
                .with_alpha(((1.0 - k) * c.text2.argb()[0] as f32) as u8),
        );
    }
    let left = r.x + 4.0;
    let right = r.x + r.w - 4.0 - knob_size;
    let knob = Rect::new(
        left + (right - left) * k,
        r.y + (r.h - knob_size) / 2.0,
        knob_size,
        knob_size,
    );
    p.fill(knob, knob_size / 2.0, mix(c.text2, on_accent(c)));
}
