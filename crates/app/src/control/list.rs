//! The simple pages of the control center, a list of choices in cards: the monitors (Win+P), sleep and a planned
//! shutdown, the wireless displays to cast to.

use super::{
    FOOTER, GAP, LINK, PAD, PAGE_HEAD, PAGE_TITLE, ROW, ROW_ON, WIDTH, accent_ink, card_fill,
    card_stroke, paint_slider, slider_bar,
};
use logic::text::{t, t1};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use system::display::Topology;
use ui::*;

const LINE: f32 = 40.0;
const NOTE: Style = Style::new(Font::Text, 12.5, Align::Start);
const BUTTON: Style = Style::new(Font::Text, 12.5, Align::Middle);
const VALUE: Style = Style::new(Font::Semibold, 12.5, Align::End);
const TITLE: Style = Style::new(Font::Semibold, 12.5, Align::Start);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Monitors,
    Awake,
    Cast,
}

/// What a row does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Act {
    Topology(Topology),
    /// Sleep blocked or not.
    Awake(bool),
    ShutdownIn(u32),
    CancelShutdown,
    /// The own interval: the slider and its button.
    Custom,
    /// Win+K: only Windows can connect a wireless display.
    Cast,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    Back,
    Row(usize),
    Slider,
    Confirm,
    Footer,
}

/// What a click asks of the control center.
pub(super) enum Ask {
    Nothing,
    /// Rebuild the page from the new state.
    Again,
    Act(Act),
}

struct Row {
    glyph: char,
    text: String,
    on: bool,
    crossed: bool,
    act: Act,
}

struct Card {
    title: Option<String>,
    rows: Vec<Row>,
}

/// The state the pages are made of.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Now {
    pub awake: bool,
    pub shutdown_at: Option<SystemTime>,
    pub topology: Option<Topology>,
}

pub(super) struct Page {
    pub kind: Kind,
    now: Now,
    /// The own interval of the shutdown is being chosen, in minutes.
    custom: Option<u32>,
    /// The wireless displays found; None while Windows looks.
    displays: Option<Vec<String>>,
    came: Arc<Mutex<Option<Vec<String>>>>,
}

struct Frame {
    height: f32,
    note: Option<Rect>,
    /// The titles of the cards and the cards.
    cards: Vec<(Option<Rect>, Rect)>,
    rows: Vec<Rect>,
    slider: Option<(Rect, Rect)>,
    confirm: Option<Rect>,
    footer: Option<Rect>,
}

/// The time to the shutdown as "1:05:09".
pub(super) fn left(at: SystemTime) -> String {
    let s = at
        .duration_since(SystemTime::now())
        .unwrap_or(Duration::ZERO)
        .as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// "1 h 5 min" or "45 min".
fn minutes_text(m: u32) -> String {
    if m >= 60 {
        format!("{} h {} min", m / 60, m % 60)
    } else {
        format!("{m} min")
    }
}

impl Page {
    pub fn new(kind: Kind, now: Now, waker: Waker) -> Page {
        let page = Page {
            kind,
            now,
            custom: None,
            displays: None,
            came: Arc::default(),
        };
        if kind == Kind::Cast {
            // Windows takes a few seconds: not an empty page meanwhile
            let into = page.came.clone();
            std::thread::spawn(move || {
                let found = system::display::wireless_displays();
                *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
                waker.wake();
            });
        }
        page
    }

    pub fn set_now(&mut self, now: Now) {
        self.now = now;
    }

    pub fn take(&mut self) -> bool {
        let came = self
            .came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(found) = came else { return false };
        self.displays = Some(found);
        true
    }

    fn title(&self) -> &'static str {
        match self.kind {
            Kind::Monitors => "Monitors",
            Kind::Awake => "Sleep and shutdown",
            Kind::Cast => "Cast",
        }
    }

    fn footer(&self) -> Option<(&'static str, &'static str)> {
        match self.kind {
            Kind::Monitors => Some(("Display settings", "ms-settings:display")),
            _ => None,
        }
    }

    /// The settings of Windows the footer leads to.
    pub fn footer_page(&self) -> Option<&'static str> {
        self.footer().map(|f| f.1)
    }

    fn note(&self) -> Option<String> {
        match (&self.kind, &self.displays) {
            (Kind::Cast, None) => Some(t("Searching for wireless displays…").to_string()),
            (Kind::Cast, Some(found)) if found.is_empty() => {
                Some(t("No wireless displays were found.").to_string())
            }
            _ => None,
        }
    }

    fn cards(&self) -> Vec<Card> {
        let row = |glyph: char, text: &'static str, on: bool, act: Act| Row {
            glyph,
            text: t(text).to_string(),
            on,
            crossed: false,
            act,
        };
        match self.kind {
            Kind::Monitors => {
                let choices = [
                    ('\u{E7F8}', "PC screen only", Topology::Internal),
                    ('\u{E8C8}', "Duplicate", Topology::Clone),
                    ('\u{E740}', "Extend", Topology::Extend),
                    ('\u{E7F4}', "Second screen only", Topology::External),
                ];
                let rows = choices
                    .into_iter()
                    .map(|(g, name, top)| {
                        row(g, name, self.now.topology == Some(top), Act::Topology(top))
                    })
                    .collect();
                vec![Card { title: None, rows }]
            }
            Kind::Awake => {
                let awake = self.now.awake;
                let text = if awake {
                    "Sleep is blocked"
                } else {
                    "Block sleep"
                };
                let block = Row {
                    crossed: awake,
                    ..row('\u{E708}', text, awake, Act::Awake(!awake))
                };
                let first = Card {
                    title: None,
                    rows: vec![block],
                };
                if let Some(at) = self.now.shutdown_at {
                    let time = system::locale::short_time(at);
                    let rows = vec![row(
                        '\u{E711}',
                        "Cancel the shutdown",
                        false,
                        Act::CancelShutdown,
                    )];
                    let title = Some(t1("Shut down at {0}", &time));
                    return vec![first, Card { title, rows }];
                }
                let times = [
                    ("30 minutes", 30),
                    ("1 hour", 60),
                    ("2 hours", 120),
                    ("4 hours", 240),
                ];
                let mut rows: Vec<Row> = times
                    .into_iter()
                    .map(|(name, m)| row('\u{E823}', name, false, Act::ShutdownIn(m)))
                    .collect();
                if self.custom.is_none() {
                    rows.push(row('\u{E70F}', "Custom interval", false, Act::Custom));
                }
                let title = Some(t("Shut down the PC in").to_string());
                vec![first, Card { title, rows }]
            }
            Kind::Cast => {
                let mut cards = vec![];
                if let Some(found) = self.displays.as_ref().filter(|f| !f.is_empty()) {
                    let rows = found
                        .iter()
                        .map(|name| Row {
                            text: name.clone(),
                            ..row('\u{EC15}', "", false, Act::Cast)
                        })
                        .collect();
                    cards.push(Card { title: None, rows });
                }
                if self.displays.is_some() {
                    let rows = vec![row('\u{EC15}', "Connect through Windows", false, Act::Cast)];
                    cards.push(Card { title: None, rows });
                }
                cards
            }
        }
    }

    fn frame(&self, gfx: &Gfx) -> Frame {
        let inner_w = WIDTH - 2.0 * PAD;
        let mut y = PAD + PAGE_HEAD + 8.0;
        let mut note = None;
        if let Some(text) = self.note() {
            let h = gfx.wrapped_height(&text, NOTE, inner_w - 12.0).max(18.0);
            note = Some(Rect::new(PAD + 6.0, y, inner_w - 12.0, h));
            y += h + 8.0;
        }
        let (mut cards, mut rows, mut slider, mut confirm) = (vec![], vec![], None, None);
        let all = self.cards();
        let last = all.len().saturating_sub(1);
        for (n, card) in all.iter().enumerate() {
            let title = card.title.as_ref().map(|_| {
                let r = Rect::new(PAD + 4.0, y, inner_w - 8.0, 20.0);
                y += 24.0;
                r
            });
            let mut h = 8.0 + card.rows.len() as f32 * LINE;
            // the own interval at the end of the last card
            let custom = n == last && self.custom.is_some();
            if custom {
                h += 40.0 + 44.0;
            }
            let r = Rect::new(PAD, y, inner_w, h);
            for i in 0..card.rows.len() {
                rows.push(Rect::new(
                    r.x + 4.0,
                    r.y + 4.0 + i as f32 * LINE,
                    r.w - 8.0,
                    LINE,
                ));
            }
            if custom {
                let top = r.y + 4.0 + card.rows.len() as f32 * LINE;
                let bar = Rect::new(r.x + 12.0, top + 4.0, r.w - 24.0 - 90.0, 32.0);
                let value = Rect::new(bar.x + bar.w + 6.0, top + 4.0, 84.0, 32.0);
                slider = Some((bar, value));
                confirm = Some(Rect::new(r.x + r.w - 12.0 - 100.0, top + 44.0, 100.0, 32.0));
            }
            cards.push((title, r));
            y += h + GAP;
        }
        let mut footer = None;
        if self.footer().is_some() {
            y = y.max(super::floor() - FOOTER - PAD);
            footer = Some(Rect::new(PAD + inner_w - 200.0, y, 200.0, FOOTER));
            y += FOOTER;
        }
        Frame {
            height: (y + PAD).max(super::floor()),
            note,
            cards,
            rows,
            slider,
            confirm,
            footer,
        }
    }

    pub fn height(&self, gfx: &Gfx) -> f32 {
        self.frame(gfx).height
    }

    pub fn paint(&self, p: &Painter, c: &Palette, hot: Hover<Spot>, dragged: Option<f32>) {
        let f = self.frame(p.gfx);
        let lit = |spot: Spot, r: Rect| {
            hot.fill(p, spot, r, CONTROL_RADIUS, c.hover);
        };
        let back = Rect::new(PAD, PAD, 32.0, 32.0);
        lit(Spot::Back, back);
        p.glyph('\u{E72B}', back, 14.0, c.text);
        let title = Rect::new(back.x + back.w + 8.0, PAD, WIDTH - 2.0 * PAD - 40.0, 32.0);
        p.text(t(self.title()), title, PAGE_TITLE, c.text);
        if let (Some(r), Some(text)) = (f.note, self.note()) {
            p.text_wrapped(&text, r, NOTE, c.text2);
        }
        let cards = self.cards();
        for ((head, r), card) in f.cards.iter().zip(&cards) {
            if let (Some(head), Some(text)) = (head, &card.title) {
                p.text(text, *head, TITLE, c.text);
            }
            p.fill(*r, CARD_RADIUS, card_fill(c));
            p.outline(*r, CARD_RADIUS, card_stroke(c));
        }
        let rows = cards.iter().flat_map(|c| &c.rows);
        for (n, (row, r)) in rows.zip(&f.rows).enumerate() {
            lit(Spot::Row(n), *r);
            let ink = if row.on { accent_ink(c) } else { c.text };
            let icon = Rect::new(r.x + 8.0, r.y, 26.0, r.h);
            p.glyph(row.glyph, icon, 15.0, ink);
            if row.crossed {
                // a slash over the symbol, like the bell of Do not disturb
                let mid = (icon.x + icon.w / 2.0, icon.y + icon.h / 2.0);
                p.line(
                    (mid.0 - 7.5, mid.1 - 7.5),
                    (mid.0 + 7.5, mid.1 + 7.5),
                    1.8,
                    ink,
                );
            }
            let style = if row.on { ROW_ON } else { ROW };
            let text = Rect::new(r.x + 44.0, r.y, r.w - 44.0 - 30.0, r.h);
            p.text(&row.text, text, style, c.text);
            if row.on {
                let check = Rect::new(r.x + r.w - 28.0, r.y, 20.0, r.h);
                p.glyph('\u{E73E}', check, 12.0, accent_ink(c));
            }
        }
        if let (Some((bar, value)), Some(minutes)) = (f.slider, self.custom) {
            let level = dragged.unwrap_or((minutes - 5) as f32 / 715.0);
            paint_slider(p, bar, level, c);
            p.text(&minutes_text(minutes), value, VALUE, c.text);
        }
        if let Some(r) = f.confirm {
            p.fill(r, CONTROL_RADIUS, c.control);
            p.outline(r, CONTROL_RADIUS, c.control_stroke);
            lit(Spot::Confirm, r);
            p.text(t("Confirm"), r, BUTTON, c.text);
        }
        if let (Some(r), Some((text, _))) = (f.footer, self.footer()) {
            lit(Spot::Footer, r);
            let link = Rect::new(r.x, r.y, r.w - 30.0, r.h);
            p.text(t(text), link, LINK, c.text2);
            let gear = Rect::new(r.x + r.w - 26.0, r.y, 20.0, r.h);
            p.glyph('\u{E9E9}', gear, 14.0, c.text2);
        }
    }

    pub fn under(&self, gfx: &Gfx, x: f32, y: f32) -> Option<Spot> {
        let f = self.frame(gfx);
        let inside = |r: &Rect| r.contains(x, y);
        if inside(&Rect::new(PAD, PAD, 32.0, 32.0)) {
            return Some(Spot::Back);
        }
        if let Some(n) = f.rows.iter().position(inside) {
            return Some(Spot::Row(n));
        }
        if f.slider.is_some_and(|(bar, _)| inside(&bar)) {
            return Some(Spot::Slider);
        }
        if f.confirm.as_ref().is_some_and(inside) {
            return Some(Spot::Confirm);
        }
        f.footer
            .as_ref()
            .is_some_and(inside)
            .then_some(Spot::Footer)
    }

    /// The slider of the own interval moved to `x`: 5 minutes to 12 hours by 5 minutes; the level drawn.
    pub fn slide(&mut self, gfx: &Gfx, x: f32) -> Option<f32> {
        let (bar, _) = self.frame(gfx).slider?;
        let bar = slider_bar(bar);
        let level = ((x - bar.x) / bar.w).clamp(0.0, 1.0);
        let minutes = 5 + ((level * 715.0 / 5.0).round() as u32) * 5;
        self.custom = Some(minutes.clamp(5, 720));
        Some(level)
    }

    pub fn click(&mut self, spot: Spot) -> Ask {
        match spot {
            Spot::Row(n) => {
                let cards = self.cards();
                let Some(row) = cards.iter().flat_map(|c| &c.rows).nth(n) else {
                    return Ask::Nothing;
                };
                if row.act == Act::Custom {
                    self.custom = Some(60);
                    return Ask::Again;
                }
                Ask::Act(row.act)
            }
            Spot::Confirm => match self.custom.take() {
                Some(m) => Ask::Act(Act::ShutdownIn(m)),
                None => Ask::Nothing,
            },
            Spot::Back | Spot::Slider | Spot::Footer => Ask::Nothing,
        }
    }

    #[cfg(test)]
    pub fn sample(kind: Kind, waker: Waker) -> Page {
        let mut page = Page::new(
            Kind::Monitors,
            Now {
                awake: true,
                shutdown_at: None,
                topology: Some(Topology::Extend),
            },
            waker,
        );
        page.kind = kind;
        if kind == Kind::Awake {
            page.custom = Some(95);
        }
        page.displays = Some(vec!["Samsung TV".into()]);
        page
    }
}

/// `PlannedShutdown` of the settings: when it was planned and when it comes, as local ticks (100 ns since the year 1).
pub fn planned_text(now: SystemTime, at: SystemTime) -> String {
    let ticks = system::locale::local_ticks;
    match (ticks(now), ticks(at)) {
        (Some(now), Some(at)) => format!("{now}|{at}"),
        _ => String::new(),
    }
}

/// The shutdown planned before the dock restarted; None for one from before the last start of Windows or already
/// past.
pub fn planned(text: &str, now: SystemTime, started: SystemTime) -> Option<SystemTime> {
    let (set, at) = text.split_once('|')?;
    let time = |t: &str| system::locale::from_local_ticks(t.parse().ok()?);
    let (set, at) = (time(set)?, time(at)?);
    (set > started && at > now).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_planned_shutdown_survives_a_restart_of_the_dock() {
        let now = SystemTime::now();
        let at = now + Duration::from_secs(600);
        let text = planned_text(now, at);
        let started = now - Duration::from_secs(3600);
        let back = planned(&text, now, started).unwrap();
        let off = back.duration_since(at).unwrap_or_else(|e| e.duration());
        assert!(off < Duration::from_millis(2));
        // before the start of Windows, past, or nothing
        assert_eq!(planned(&text, now, now + Duration::from_secs(1)), None);
        assert_eq!(planned(&text, at + Duration::from_secs(1), started), None);
        assert_eq!(planned("", now, started), None);
    }

    #[test]
    fn the_time_left_and_the_interval() {
        assert_eq!(minutes_text(95), "1 h 35 min");
        assert_eq!(minutes_text(45), "45 min");
        let at = SystemTime::now() + Duration::from_secs(3725);
        assert!(left(at).starts_with("1:02:0"));
    }
}
