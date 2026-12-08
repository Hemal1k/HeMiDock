//! The guide of the first start (later from Settings → General), as the original's `SetupWindow`: four steps (welcome,
//! a ready-made look, the basic options, what the app can do), Skip / Back / Next at the bottom. Everything applies at
//! once on the dock behind it; closed, the settings say the guide was done.

use crate::control::{card_fill, on_accent, paint_slider, slider_bar, wifi::paint_switch};
use crate::settings::pages;
use config::Settings;
use logic::text::t;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use ui::*;
use windows::Win32::Foundation::{POINT, RECT};
use windows::core::Result;

const W: f32 = 860.0;
/// Draws again while a highlight or the knob of a switch moves.
const KNOB_TIMER: usize = 1;
const H: f32 = 680.0;
const EDGE: f32 = 28.0;
const TOP: f32 = 72.0;
const BAR: f32 = 60.0;

const TITLE: Style = Style::new(Font::Semibold, 22.0, Align::Start);
const BODY: Style = Style::new(Font::Text, 13.5, Align::Start);
const BOLD: Style = Style::new(Font::Semibold, 13.5, Align::Start);
const LABEL: Style = Style::new(Font::Text, 13.0, Align::Start);
const LABEL_BOLD: Style = Style::new(Font::Semibold, 13.0, Align::Start);
const NOTE: Style = Style::new(Font::Text, 11.5, Align::Start);
const SMALL: Style = Style::new(Font::Text, 12.0, Align::Start);
const STEPS: Style = Style::new(Font::Text, 12.0, Align::Start);
const BUTTON: Style = Style::new(Font::Text, 14.0, Align::Middle);
const COMBO: Style = Style::new(Font::Text, 13.0, Align::Start);

/// The ready-made looks (`Looks.Presets`): name, what it sets, and (top bar, full width, Start layout) for the picture.
type Preset = (&'static str, Option<fn(&mut Settings)>, bool, i32, i32);

pub const PRESETS: [Preset; 5] = [
    (
        "Classic",
        Some(|s| {
            (s.top_bar, s.dock_position, s.dock_full, s.bottom_margin) = (false, 0, 1, 0.0);
            (s.start_layout, s.hover_effect, s.icon_size, s.icon_spacing) = (1, 1, 34.0, 10.0);
            (s.show_separators, s.show_search_buttons) = (false, false);
            (s.show_task_view_button, s.show_desktop_button) = (false, true);
        }),
        false,
        1,
        1,
    ),
    (
        "Modern",
        Some(|s| {
            (s.top_bar, s.dock_position, s.dock_full, s.bottom_margin) = (false, 0, 2, 0.0);
            (s.start_layout, s.hover_effect, s.icon_size, s.icon_spacing) = (0, 1, 32.0, 12.0);
            (s.show_separators, s.show_search_buttons) = (false, true);
            (s.show_task_view_button, s.show_desktop_button) = (true, true);
        }),
        false,
        2,
        0,
    ),
    (
        "Floating",
        Some(|s| {
            (s.top_bar, s.sys_icons_on_bar, s.dock_position, s.dock_full) = (true, true, 0, 0);
            (s.bottom_margin, s.start_layout, s.hover_effect) = (5.0, 2, 0);
            (s.magnification, s.magnification_spread) = (1.3, 3.0);
            (s.icon_size, s.icon_spacing) = (40.0, 13.0);
            (
                s.show_separators,
                s.show_search_buttons,
                s.show_task_view_button,
            ) = (false, true, false);
        }),
        true,
        0,
        2,
    ),
    (
        "Dock look",
        Some(|s| {
            (s.top_bar, s.dock_position, s.dock_full, s.bottom_margin) = (false, 0, 0, 2.0);
            (s.start_layout, s.hover_effect) = (1, 2);
            (s.magnification, s.magnification_spread) = (1.15, 3.0);
            (s.icon_size, s.icon_spacing) = (34.0, 13.0);
            (s.show_separators, s.show_search_buttons) = (false, false);
            (s.show_task_view_button, s.show_desktop_button) = (false, true);
            s.start_apps_grid = true;
        }),
        false,
        0,
        1,
    ),
    ("Custom", None, false, 0, -1),
];

/// The six things of the welcome: sign, title, text.
const FEATURES: [(char, &str, &str); 6] = [
    (
        '\u{E8A9}',
        "Your own dock",
        "Pinned apps, open windows, the notification area and the clock.",
    ),
    (
        '\u{E8FC}',
        "Start menu",
        "Your apps, groups and recent files in three looks.",
    ),
    (
        '\u{E721}',
        "Quick search (Alt + Space)",
        "Apps, files, settings and calculations.",
    ),
    (
        '\u{E9E9}',
        "Control center",
        "Wi-Fi, Bluetooth, sound, brightness and power mode.",
    ),
    (
        '\u{E7F4}',
        "Top bar",
        "Menus, widgets and the status icons along the top edge.",
    ),
    (
        '\u{F0E2}',
        "Window zones",
        "Drag a window with Shift held into a part of the screen.",
    ),
];

/// The overview of the last step: sign, title, text.
const TOUR: [(char, &str, &str); 7] = [
    (
        '\u{E721}',
        "Quick search – Alt + Space",
        "Apps, files, settings, calculations and conversions like 100 EUR in CZK. Paths like %appdata% open in Explorer.",
    ),
    (
        '\u{E8FC}',
        "Start – the Win key",
        "Drag apps to change their order, drop one on another to make a group, or on an empty place to remove it. Win + S starts searching, Win + X opens the system menu.",
    ),
    (
        '\u{E70F}',
        "Advanced editing – Settings → General",
        "Move the parts of the dock and the top bar and change their size with the mouse. Rename apps in Start and change their icons.",
    ),
    (
        '\u{E8A9}',
        "Icons in the dock",
        "Right-click: windows, recent files, pinning. The mouse wheel switches between the windows of an app.",
    ),
    (
        '\u{E9E9}',
        "Control center and calendar",
        "A click on the status icons or the clock. Wi-Fi, sound, Do not disturb, VPN and notifications; the calendar can show Outlook appointments.",
    ),
    (
        '\u{E765}',
        "Keyboard shortcuts",
        "Settings → Keyboard shortcuts: your own keys for the control center, calendar, mute, Do not disturb and more.",
    ),
    (
        '\u{E713}',
        "Everything can be changed",
        "Settings: look of the dock, top bar, status icons, Start and search. Settings can be exported to another PC together with pinned apps.",
    ),
];

#[derive(Clone, Debug, PartialEq)]
enum Control {
    Toggle(&'static str),
    Choice(&'static str, Vec<String>),
    Slider(&'static str, f64, f64),
    /// Not in the test version (the start at sign-in is the one of HeMiDock).
    Later,
}

#[derive(Clone, Debug, PartialEq)]
struct Opt {
    label: &'static str,
    note: Option<&'static str>,
    control: Control,
}

fn names(list: &[&'static str]) -> Vec<String> {
    list.iter().map(|n| t(n).to_string()).collect()
}

/// The rows of the basic options; `None` is the heading of a section.
fn options(battery: bool, zone_names: &[String]) -> Vec<OptRow> {
    let opt = |label, control| {
        OptRow::Opt(Opt {
            label,
            note: None,
            control,
        })
    };
    let choice = |label, key, list: &[&'static str]| opt(label, Control::Choice(key, names(list)));
    let saving = if battery {
        "In energy saver mode or with a low battery"
    } else {
        "In energy saver mode"
    };
    let mut layouts = names(&logic::zones::NAMES);
    layouts.extend(zone_names.iter().cloned());
    vec![
        opt(
            "Start at sign-in",
            if logic::brand::PRODUCTION {
                Control::Toggle("StartAtSignIn")
            } else {
                Control::Later
            },
        ),
        choice("App theme", "ThemeMode", &["Automatic", "Light", "Dark"]),
        choice("Color palette", "AccentMode", &["Automatic", "Custom"]),
        choice("Transparency", "GlassMode", &["Automatic", "On", "Off"]),
        opt(
            "Transparency intensity",
            Control::Slider("Transparency", 0.0, 90.0),
        ),
        opt(
            "Turn off the highlight of windows and the dock",
            Control::Toggle("NoOutline"),
        ),
        choice(
            "Animation speed",
            "AnimationSpeed",
            &["Slow", "Normal", "Fast", "Off"],
        ),
        choice(
            "Lighter drawing",
            "LowGraphicsChoice",
            &["Off", "On", saving],
        ),
        OptRow::Section("Look in detail"),
        opt("Top bar", Control::Toggle("TopBar")),
        choice(
            "Position on screen",
            "DockPosition",
            &["Bottom", "Left", "Right", "Top"],
        ),
        choice(
            "Dock width",
            "DockFull",
            &[
                "Automatic, dock mode",
                "Full width, icons on the left",
                "Full width, icons in the middle",
            ],
        ),
        choice(
            "Animation under the mouse",
            "HoverEffect",
            &["Magnification", "Highlight", "Magnification and highlight"],
        ),
        choice(
            "Start menu",
            "StartLayout",
            &["Modern", "Two columns", "Full screen"],
        ),
        // all six places (the original offered five: "Bottom left" chose a place out of its list)
        choice(
            "Notification position",
            "ToastPosition",
            &[
                "Automatic",
                "At the clock",
                "Top right",
                "Top left",
                "Bottom right",
                "Bottom left",
            ],
        ),
        opt("System monitor", Control::Toggle("ShowSystemMonitor")),
        opt("Recycle Bin", Control::Toggle("ShowRecycleBin")),
        OptRow::Section("Window manager"),
        OptRow::Opt(Opt {
            label: "Window zones",
            note: Some(
                "Drag a window with the chosen key held and drop it into a part of the screen",
            ),
            control: Control::Toggle("ZonesOn"),
        }),
        choice(
            "Key for dragging into zones",
            "ZoneKey",
            &["Shift", "Ctrl", "Alt"],
        ),
        opt("Zone layout", Control::Choice("ZoneLayoutChoice", layouts)),
    ]
}

/// A row of the options: a section heading or an option.
#[derive(Clone, Debug, PartialEq)]
enum OptRow {
    Section(&'static str),
    Opt(Opt),
}

/// A piece of a step, placed in points from the top of the content.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Piece {
    Intro,
    Feature(usize),
    After,
    Look(usize),
    Section(usize),
    Opt(usize),
    Tour(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Skip,
    Back,
    Next,
    Look(usize),
    Opt(usize),
}

type Change = Box<dyn Fn(&dyn Fn(&mut Settings))>;

pub struct Guide {
    me: RefCell<Weak<Guide>>,
    window: Rc<Window>,
    menu: Rc<Menu>,
    layer: RefCell<Option<Layer>>,
    settings: RefCell<Settings>,
    rows: RefCell<Vec<OptRow>>,
    step: Cell<usize>,
    preset: Cell<Option<usize>>,
    scroll: Cell<f32>,
    hot: Cell<Option<Spot>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<Spot>,
    /// The slider dragged now: its row.
    dragged: Cell<Option<usize>>,
    on_change: RefCell<Option<Change>>,
    /// The icon of the app at the top of the first page (`Assets\HeMiDock.png` of the original).
    logo: Option<ui::Pixels>,
}

impl Guide {
    pub fn new(ui: &Rc<Ui>) -> Result<Rc<Guide>> {
        let window = Window::new(ui, t("Setup guide"), WindowKind::Normal)?;
        // as `MicaBackdrop` of the original
        window.use_mica();
        let guide = Rc::new(Guide {
            me: RefCell::default(),
            logo: ui::own_icon(128),
            window,
            menu: Menu::new(ui)?,
            layer: RefCell::default(),
            settings: RefCell::default(),
            rows: RefCell::default(),
            step: Cell::default(),
            preset: Cell::default(),
            scroll: Cell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            dragged: Cell::default(),
            on_change: RefCell::default(),
        });
        *guide.me.borrow_mut() = Rc::downgrade(&guide);
        let weak: Weak<dyn Handler> = Rc::downgrade(&guide) as Weak<Guide>;
        guide.window.set_handler(weak);
        Ok(guide)
    }

    pub fn set_on_change(&self, change: impl Fn(&dyn Fn(&mut Settings)) + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(change));
    }

    pub fn shown(&self) -> bool {
        self.window.visible()
    }

    /// Opens the guide at its first step (or brings it to the front), in the middle of the main monitor, over the
    /// other windows; the settings are backed up first (`folder`: the folder of the settings).
    pub fn open(&self, settings: &Settings, folder: Option<&std::path::Path>) -> Result<()> {
        *self.settings.borrow_mut() = settings.clone();
        if self.window.visible() {
            self.window.activate();
            return Ok(());
        }
        if let Some(folder) = folder {
            crate::backup::save(folder, "setup guide");
        }
        let zones = crate::settings::window::zone_names(&settings.zone_custom);
        *self.rows.borrow_mut() = options(system::has_battery(), &zones);
        self.step.set(0);
        self.preset.set(None);
        self.scroll.set(0.0);
        let (work, scale) = monitor_work_area(None);
        let (ww, wh) = (work.right - work.left, work.bottom - work.top);
        let w = ((W * scale) as i32).min(ww * 9 / 10);
        let h = ((H * scale) as i32).min(wh * 9 / 10);
        let (left, top) = (work.left + (ww - w) / 2, work.top + (wh - h) / 2);
        self.window.place(RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        });
        self.window.show();
        // over the other windows, as the original
        // SAFETY: a window of this process.
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let _ = SetWindowPos(
                self.window.hwnd(),
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
        }
        self.window.activate();
        self.resize()
    }

    /// The settings changed elsewhere (the dock, the settings window).
    pub fn update(&self, settings: &Settings) -> Result<()> {
        *self.settings.borrow_mut() = settings.clone();
        self.redraw()
    }

    fn change(&self, change: impl Fn(&mut Settings)) {
        change(&mut self.settings.borrow_mut());
        if let Some(keep) = &*self.on_change.borrow() {
            keep(&change);
        }
    }

    fn set(&self, key: &'static str, v: f64) {
        self.change(|s| {
            pages::set_value(s, key, v);
        });
    }

    fn value(&self, key: &str) -> f64 {
        pages::value(&self.settings.borrow(), key, system::theme::windows_light())
    }

    /// Closed by Skip, Finish or its frame: the guide is done.
    fn finish(&self) {
        self.menu.hide();
        if !self.settings.borrow().setup_done {
            self.change(|s| s.setup_done = true);
        }
        self.window.hide();
    }

    fn go(&self, step: usize) {
        self.step.set(step.min(3));
        self.scroll.set(0.0);
        self.hot.set(None);
    }

    fn resize(&self) -> Result<()> {
        let (w, h) = self.window.client_size();
        let ui = self.window.ui();
        self.window.clear()?;
        let layer = Layer::new(ui, w.max(1.0), h.max(1.0), self.window.scale())?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        self.redraw()
    }

    fn redraw(&self) -> Result<()> {
        let layer = self.layer.borrow();
        let Some(layer) = layer.as_ref() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let c = ui.palette();
        let (w, h) = self.window.client_size();
        self.fade.set_speed(ui.speed());
        self.fade.follow(self.hot.get());
        layer.draw(ui, |p| {
            if !self.window.mica() {
                p.fill(
                    Rect::new(0.0, 0.0, w, h),
                    0.0,
                    crate::settings::window::back(&c),
                );
            }
            self.paint(p, w, h, &c);
        })?;
        // a highlight or the knob of a switch still moving: drawn again in a moment
        if self.fade.running() || ui::fade::knobs_running() {
            self.window.timer(KNOB_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(KNOB_TIMER);
        }
        Ok(())
    }

    /// The pieces of the step, from the top of the content, `width` wide.
    fn layout(&self, gfx: &Gfx, width: f32) -> (Vec<(Rect, Piece)>, f32) {
        let mut out = vec![];
        let mut y = 0.0;
        match self.step.get() {
            0 => {
                let text = t(
                    "The app replaces the Windows taskbar with its own panel with the Start menu, search and control center.",
                );
                let th = gfx.wrapped_height(text, BODY, width - 82.0);
                let h = th.max(64.0);
                out.push((Rect::new(0.0, 4.0, width, h), Piece::Intro));
                y = 4.0 + h + 16.0;
                let card_w = width / 3.0 - 8.0;
                for row in 0..2 {
                    let h = (0..3)
                        .map(|c| {
                            let text = t(FEATURES[row * 3 + c].2);
                            12.0 + 30.0
                                + 20.0
                                + gfx.wrapped_height(text, SMALL, card_w - 28.0)
                                + 12.0
                        })
                        .fold(0.0, f32::max);
                    for c in 0..3 {
                        let r = Rect::new(c as f32 * (card_w + 8.0), y, card_w, h);
                        out.push((r, Piece::Feature(row * 3 + c)));
                    }
                    y += h + 8.0;
                }
                let next = t(
                    "In the next steps you choose a look and the basic options – everything can be changed later in the settings.",
                );
                let h = gfx.wrapped_height(next, SMALL, width);
                out.push((Rect::new(0.0, y + 8.0, width, h), Piece::After));
                y += 8.0 + h;
            }
            1 => {
                let card_w = width / 3.0 - 10.0;
                for n in 0..PRESETS.len() {
                    let (col, row) = ((n % 3) as f32, (n / 3) as f32);
                    let r = Rect::new(col * (card_w + 10.0), row * 162.0, card_w, 152.0);
                    out.push((r, Piece::Look(n)));
                }
                y = PRESETS.len().div_ceil(3) as f32 * 162.0;
            }
            2 => {
                for (n, row) in self.rows.borrow().iter().enumerate() {
                    match row {
                        OptRow::Section(_) => {
                            out.push((Rect::new(0.0, y + 10.0, width, 20.0), Piece::Section(n)));
                            y += 36.0;
                        }
                        OptRow::Opt(o) => {
                            let h = if o.note.is_some() { 58.0 } else { 50.0 };
                            out.push((Rect::new(0.0, y, width, h), Piece::Opt(n)));
                            y += h + 3.0;
                        }
                    }
                }
            }
            _ => {
                for (n, (_, _, text)) in TOUR.iter().enumerate() {
                    let h =
                        9.0 + 20.0 + gfx.wrapped_height(t(text), SMALL, width - 28.0 - 40.0) + 9.0;
                    out.push((Rect::new(0.0, y, width, h), Piece::Tour(n)));
                    y += h + 3.0;
                }
            }
        }
        (out, y)
    }

    /// The control of an option at the right of its row.
    fn control_rect(control: &Control, r: Rect) -> Rect {
        let right = r.x + r.w - 14.0;
        let (w, h) = match control {
            Control::Toggle(_) => (40.0, 20.0),
            Control::Choice(..) | Control::Slider(..) => (210.0, 32.0),
            Control::Later => (210.0, 20.0),
        };
        Rect::new(right - w, r.y + (r.h - h) / 2.0, w, h)
    }

    /// The buttons along the bottom: Skip, Back, Next (each shown or not).
    fn buttons(&self, gfx: &Gfx, w: f32, h: f32) -> Vec<(Spot, Rect, &'static str)> {
        let step = self.step.get();
        let next = if step == 3 { "Finish" } else { "Next" };
        let mut list = vec![(Spot::Next, next)];
        if step > 0 {
            list.push((Spot::Back, "Back"));
        }
        if step < 3 {
            list.push((Spot::Skip, "Skip"));
        }
        let mut right = w - 24.0;
        let y = h - BAR + 14.0;
        list.into_iter()
            .map(|(spot, text)| {
                let bw = (gfx.measure(t(text), BUTTON) + 32.0).max(96.0);
                let r = Rect::new(right - bw, y, bw, 32.0);
                right -= bw + 8.0;
                (spot, r, text)
            })
            .collect()
    }

    fn next_enabled(&self) -> bool {
        self.step.get() != 1 || self.preset.get().is_some()
    }

    fn paint(&self, p: &Painter, w: f32, h: f32, c: &Palette) {
        let step = self.step.get();
        let title = match step {
            0 => "Welcome to HeMiDock",
            1 => "Choose a look",
            2 => "Basic options",
            _ => "What HeMiDock can do",
        };
        p.text(
            t(title),
            Rect::new(EDGE, 22.0, w - 2.0 * EDGE, 34.0),
            TITLE,
            c.text,
        );
        // the content, scrolled
        let area = Rect::new(0.0, TOP, w, h - TOP - BAR);
        let width = w - 2.0 * EDGE;
        let (pieces, total) = self.layout(p.gfx, width);
        let scroll = self
            .scroll
            .get()
            .clamp(0.0, (total + 16.0 - area.h).max(0.0));
        p.clip(area, |p| {
            p.at(EDGE, TOP - scroll, |p| {
                for (r, piece) in &pieces {
                    self.paint_piece(p, *r, *piece, c);
                }
            });
        });
        // the bar
        let bar = Rect::new(0.0, h - BAR, w, BAR);
        let fill = if c.light {
            Color(0x80FF_FFFF)
        } else {
            Color(0x4C3A_3A3A)
        };
        p.fill(bar, 0.0, fill);
        p.fill(Rect::new(0.0, h - BAR, w, 1.0), 0.0, c.divider);
        let steps = logic::text::t1("Step {0} of {1}", step + 1).replace("{1}", "4");
        p.text(&steps, Rect::new(24.0, h - BAR, 200.0, BAR), STEPS, c.text2);
        let hot = self.fade.hover();
        for (spot, r, text) in self.buttons(p.gfx, w, h) {
            let accent = spot == Spot::Next;
            let enabled = !accent || self.next_enabled();
            if accent {
                let fill = if enabled { c.accent } else { c.control };
                p.fill(r, 6.0, fill);
                if enabled {
                    hot.fill(p, spot, r, 6.0, Color(0x1AFF_FFFF));
                }
                let ink = if enabled { on_accent(c) } else { c.text3 };
                p.text(t(text), r, BUTTON, ink);
            } else {
                p.fill(r, 6.0, c.control);
                p.outline(r, 6.0, c.control_stroke);
                hot.fill(p, spot, r, 6.0, c.hover);
                p.text(t(text), r, BUTTON, c.text);
            }
        }
    }

    fn card(p: &Painter, r: Rect, radius: f32, c: &Palette) {
        p.fill(r, radius, card_fill(c));
        p.outline(r, radius, c.control_stroke);
    }

    fn paint_piece(&self, p: &Painter, r: Rect, piece: Piece, c: &Palette) {
        let hot = self.fade.hover();
        match piece {
            Piece::Intro => {
                // the icon of the app, 64 × 64 as in the original
                let logo = Rect::new(r.x, r.y, 64.0, 64.0);
                match &self.logo {
                    Some(icon) => p.picture(icon, logo),
                    None => {
                        p.fill(logo, 14.0, c.accent);
                        p.glyph('\u{E8A9}', logo, 32.0, on_accent(c));
                    }
                }
                let text = t(
                    "The app replaces the Windows taskbar with its own panel with the Start menu, search and control center.",
                );
                let tw = r.w - 82.0;
                let th = p.gfx.wrapped_height(text, BODY, tw);
                let at = Rect::new(r.x + 82.0, r.y + (r.h - th) / 2.0, tw, th);
                p.text_wrapped(text, at, BODY, c.text);
            }
            Piece::Feature(n) => {
                let (glyph, title, text) = FEATURES[n];
                Self::card(p, r, 8.0, c);
                let x = r.x + 14.0;
                p.glyph(
                    glyph,
                    Rect::new(x, r.y + 12.0, 24.0, 24.0),
                    22.0,
                    accent_text(c),
                );
                p.text(
                    t(title),
                    Rect::new(x, r.y + 42.0, r.w - 28.0, 20.0),
                    BOLD,
                    c.text,
                );
                let tw = r.w - 28.0;
                let at = Rect::new(x, r.y + 62.0, tw, r.h - 62.0);
                p.text_wrapped(t(text), at, SMALL, c.text2);
            }
            Piece::After => {
                let text = t(
                    "In the next steps you choose a look and the basic options – everything can be changed later in the settings.",
                );
                p.text_wrapped(text, r, SMALL, c.text2);
            }
            Piece::Look(n) => {
                let (name, set, bar, full, start) = PRESETS[n];
                Self::card(p, r, 8.0, c);
                if self.preset.get() == Some(n) {
                    p.outline_width(r, 8.0, 2.0, c.accent);
                } else {
                    hot.fill(p, Spot::Look(n), r, 8.0, c.hover);
                }
                let pic = Rect::new(r.x + 10.0, r.y + 10.0, 190.0, 104.0);
                picture(p, pic, bar, full, start, set.is_none(), c);
                p.text(
                    t(name),
                    Rect::new(r.x + 10.0, r.y + 122.0, r.w - 20.0, 20.0),
                    BOLD,
                    c.text,
                );
            }
            Piece::Section(n) => {
                if let Some(OptRow::Section(title)) = self.rows.borrow().get(n) {
                    p.text(t(title), r, LABEL_BOLD, c.text);
                }
            }
            Piece::Opt(n) => {
                let rows = self.rows.borrow();
                let Some(OptRow::Opt(o)) = rows.get(n) else {
                    return;
                };
                Self::card(p, r, 6.0, c);
                let control = Self::control_rect(&o.control, r);
                let tw = control.x - r.x - 30.0;
                match o.note {
                    Some(note) => {
                        let mid = r.y + r.h / 2.0;
                        p.text(
                            t(o.label),
                            Rect::new(r.x + 14.0, mid - 19.0, tw, 19.0),
                            LABEL,
                            c.text,
                        );
                        p.text(
                            t(note),
                            Rect::new(r.x + 14.0, mid + 1.0, tw, 17.0),
                            NOTE,
                            c.text2,
                        );
                    }
                    None => p.text(
                        t(o.label),
                        Rect::new(r.x + 14.0, r.y, tw, r.h),
                        LABEL,
                        c.text,
                    ),
                }
                let lit = hot.is(Spot::Opt(n));
                match &o.control {
                    Control::Toggle(key) => paint_switch(p, control, self.value(key) > 0.5, lit, c),
                    Control::Choice(key, list) => {
                        p.fill(control, 4.0, c.control);
                        p.outline(control, 4.0, c.control_stroke);
                        hot.fill(p, Spot::Opt(n), control, 4.0, c.hover);
                        let chosen = self.value(key) as usize;
                        let text = list.get(chosen).map_or("", String::as_str);
                        let at =
                            Rect::new(control.x + 11.0, control.y, control.w - 40.0, control.h);
                        p.text(text, at, COMBO, c.text);
                        let arrow =
                            Rect::new(control.x + control.w - 28.0, control.y, 16.0, control.h);
                        p.glyph('\u{E70D}', arrow, 11.0, c.text2);
                    }
                    Control::Slider(key, low, high) => {
                        let level = ((self.value(key) - low) / (high - low)) as f32;
                        paint_slider(p, control, level, c);
                    }
                    Control::Later => {
                        let style = Style::new(Font::Text, 13.0, Align::End);
                        p.text(t("Not available yet"), control, style, c.text2);
                    }
                }
            }
            Piece::Tour(n) => {
                let (glyph, title, text) = TOUR[n];
                Self::card(p, r, 6.0, c);
                p.glyph(
                    glyph,
                    Rect::new(r.x + 14.0, r.y + 9.0, 26.0, 24.0),
                    20.0,
                    accent_text(c),
                );
                let x = r.x + 14.0 + 40.0;
                let tw = r.w - 28.0 - 40.0;
                p.text(
                    t(title),
                    Rect::new(x, r.y + 9.0, tw, 20.0),
                    LABEL_BOLD,
                    c.text,
                );
                p.text_wrapped(
                    t(text),
                    Rect::new(x, r.y + 29.0, tw, r.h - 29.0),
                    SMALL,
                    c.text2,
                );
            }
        }
    }

    fn under(&self, x: f32, y: f32) -> Option<Spot> {
        let (w, h) = self.window.client_size();
        let gfx = self.window.ui().gfx();
        if let Some((spot, ..)) = self
            .buttons(gfx, w, h)
            .into_iter()
            .find(|(_, r, _)| r.contains(x, y))
        {
            return Some(spot);
        }
        if y < TOP || y > h - BAR {
            return None;
        }
        let (pieces, _) = self.layout(gfx, w - 2.0 * EDGE);
        let (cx, cy) = (x - EDGE, y - TOP + self.scroll.get());
        let rows = self.rows.borrow();
        pieces.iter().find_map(|(r, piece)| match *piece {
            Piece::Look(n) if r.contains(cx, cy) => Some(Spot::Look(n)),
            Piece::Opt(n) => match rows.get(n) {
                Some(OptRow::Opt(o)) if o.control != Control::Later => {
                    let control = Self::control_rect(&o.control, *r);
                    control.inset(-4.0).contains(cx, cy).then_some(Spot::Opt(n))
                }
                _ => None,
            },
            _ => None,
        })
    }

    /// The place of an option's control on the window, for its menu and its slider.
    fn control_on_window(&self, n: usize) -> Option<(Rect, Control)> {
        let (w, _) = self.window.client_size();
        let (pieces, _) = self.layout(self.window.ui().gfx(), w - 2.0 * EDGE);
        let r = pieces.iter().find(|(_, p)| *p == Piece::Opt(n))?.0;
        let rows = self.rows.borrow();
        let Some(OptRow::Opt(o)) = rows.get(n) else {
            return None;
        };
        let c = Self::control_rect(&o.control, r);
        let at = Rect::new(c.x + EDGE, c.y + TOP - self.scroll.get(), c.w, c.h);
        Some((at, o.control.clone()))
    }

    fn slide(&self, n: usize, x: f32) {
        if let Some((r, Control::Slider(key, low, high))) = self.control_on_window(n) {
            let bar = slider_bar(r);
            let level = f64::from(((x - bar.x) / bar.w).clamp(0.0, 1.0));
            self.set(key, (low + level * (high - low)).round());
        }
    }

    fn click(&self, spot: Spot) -> Result<()> {
        match spot {
            Spot::Skip => self.finish(),
            Spot::Back => self.go(self.step.get().saturating_sub(1)),
            Spot::Next if !self.next_enabled() => {}
            Spot::Next if self.step.get() >= 3 => self.finish(),
            Spot::Next => self.go(self.step.get() + 1),
            Spot::Look(n) => {
                self.preset.set(Some(n));
                // at once on the dock behind the guide
                if let Some(set) = PRESETS[n].1 {
                    self.change(set);
                }
            }
            Spot::Opt(n) => match self.control_on_window(n) {
                Some((_, Control::Toggle(key))) => {
                    let on = self.value(key) > 0.5;
                    self.set(key, if on { 0.0 } else { 1.0 });
                }
                Some((r, Control::Choice(key, list))) => {
                    let chosen = self.value(key) as usize;
                    let me = self.me.borrow().clone();
                    let items = list
                        .into_iter()
                        .enumerate()
                        .map(|(i, text)| {
                            let me = me.clone();
                            let glyph = if i == chosen { '\u{E73E}' } else { ' ' };
                            MenuItem::new(glyph, text, move || {
                                if let Some(me) = me.upgrade() {
                                    me.set(key, i as f64);
                                    let _ = me.redraw();
                                }
                            })
                        })
                        .collect();
                    let screen = self.window.to_screen(r);
                    let at = POINT {
                        x: (screen.left + screen.right) / 2,
                        y: screen.bottom,
                    };
                    self.menu.open(items, at)?;
                }
                _ => {}
            },
        }
        Ok(())
    }

    fn handle(&self, e: Event) -> Result<()> {
        match e {
            Event::Size | Event::Scale => return self.resize(),
            Event::Theme => {}
            Event::Timer(KNOB_TIMER) => {}
            Event::Close => {
                self.finish();
                return Ok(());
            }
            Event::Move(x, _) if self.dragged.get().is_some() => {
                if let Some(n) = self.dragged.get() {
                    self.slide(n, x);
                }
            }
            Event::Move(x, y) => {
                let spot = self.under(x, y);
                if self.hot.replace(spot) == spot {
                    return Ok(());
                }
            }
            Event::Leave => self.hot.set(None),
            Event::Down(Button::Left, x, y) => {
                let Some(Spot::Opt(n)) = self.under(x, y) else {
                    return Ok(());
                };
                if let Some((_, Control::Slider(..))) = self.control_on_window(n) {
                    self.dragged.set(Some(n));
                    self.window.capture();
                    self.slide(n, x);
                } else {
                    return Ok(());
                }
            }
            Event::Up(Button::Left, x, y) => {
                if self.dragged.take().is_some() {
                    self.window.release_capture();
                } else if let Some(spot) = self.under(x, y) {
                    self.click(spot)?;
                    if !self.window.visible() {
                        return Ok(());
                    }
                }
            }
            Event::Wheel(w) => {
                let (ww, h) = self.window.client_size();
                let (_, total) = self.layout(self.window.ui().gfx(), ww - 2.0 * EDGE);
                let most = (total + 16.0 - (h - TOP - BAR)).max(0.0);
                self.scroll
                    .set((self.scroll.get() - w * 100.0).clamp(0.0, most));
            }
            _ => return Ok(()),
        }
        self.redraw()
    }

    /// A step as a picture (the look chosen: `preset`), for the check of the look.
    #[cfg(test)]
    pub fn picture(
        &self,
        settings: &Settings,
        step: usize,
        preset: Option<usize>,
        c: &Palette,
        back: Color,
    ) -> Result<Pixels> {
        *self.settings.borrow_mut() = settings.clone();
        let zones = crate::settings::window::zone_names(&settings.zone_custom);
        *self.rows.borrow_mut() = options(false, &zones);
        self.step.set(step);
        self.preset.set(preset);
        self.scroll.set(0.0);
        let gfx = self.window.ui().gfx();
        gfx.off_screen(W, H, 1.5, back, |p| {
            p.fill(
                Rect::new(0.0, 0.0, W, H),
                0.0,
                crate::settings::window::back(c),
            );
            self.paint(p, W, H, c);
        })
    }
}

impl Handler for Guide {
    fn event(&self, e: Event) {
        if let Err(err) = self.handle(e) {
            crate::diag::error("setup guide", &err.to_string());
        }
    }
}

/// A little picture of the screen with the look, as the app lays it out (`SetupWindow.Picture`, the dock at the
/// bottom): the dock (full width with the icons on the left or in the middle, or as a dock), its icons with the Start
/// button first, the clock at the end of the dock or in the top bar, Start opened above its button (full screen over
/// everything). Fixed colours: a blue desktop, a dark dock, light icons.
fn picture(p: &Painter, r: Rect, bar: bool, full: i32, start: i32, custom: bool, c: &Palette) {
    let (w, h) = (r.w, r.h);
    let desktop = Color(0xFF4A_78A8);
    let dark = Color(0xE61E_1E22);
    let icon = Color(0xD9FF_FFFF);
    let start_fill = Color(0xF02C_2C32);
    let inside = Color(0x8CFF_FFFF);
    let at =
        |x: f32, y: f32, bw: f32, bh: f32| Rect::new(r.x + x, r.y + y, bw.max(0.0), bh.max(0.0));
    p.clip(r, |p| {
        p.fill(r, 6.0, desktop);
        if custom {
            p.glyph('\u{E70F}', r, 30.0, icon);
            return;
        }
        let bar_h = if bar { 8.0 } else { 0.0 };
        if bar {
            p.fill(at(0.0, 0.0, w, bar_h), 0.0, dark);
            p.fill(at(4.0, 2.5, 3.0, 3.0), 1.0, icon);
            p.fill(at(w - 18.0, 2.5, 14.0, 3.0), 1.0, icon);
        }
        const ICONS: f32 = 5.0;
        let (size, gap) = (6.0, 3.0);
        let thick = if full != 0 { 12.0 } else { 11.0 };
        let margin = if full != 0 { 0.0 } else { 4.0 };
        let clock_in_dock = !bar;
        let clock_len = if clock_in_dock { 20.0 } else { 0.0 };
        let row_len = ICONS * size + (ICONS - 1.0) * gap;
        let dock_len = if full != 0 {
            w
        } else {
            row_len + 12.0 + if clock_in_dock { clock_len + 8.0 } else { 0.0 }
        };
        let dx = if full != 0 { 0.0 } else { (w - dock_len) / 2.0 };
        let dy = h - thick - margin;
        let sx = if full == 2 {
            (w - row_len) / 2.0
        } else {
            dx + 6.0
        };
        let sy = dy + (thick - size) / 2.0;
        p.fill(
            at(dx, dy, dock_len, thick),
            if full != 0 { 0.0 } else { 3.0 },
            dark,
        );
        for i in 0..5 {
            let fill = if i == 0 { c.accent } else { icon };
            p.fill(at(sx + i as f32 * (size + gap), sy, size, size), 1.0, fill);
        }
        if clock_in_dock {
            let x = dx + dock_len - clock_len - 4.0;
            p.fill(at(x, dy + (thick - 6.0) / 2.0, clock_len, 6.0), 1.0, icon);
        }
        // Start, opened at its button (full screen: over the whole screen)
        let top = bar_h + 4.0;
        if start == 2 {
            p.fill(
                at(8.0, top + 2.0, w - 16.0, dy - top - 8.0),
                3.0,
                start_fill,
            );
            return;
        }
        let sw = if start == 1 { 64.0 } else { 70.0 };
        let sh = 52.0;
        let x = (sx + size / 2.0 - sw / 2.0).clamp(4.0, w - sw - 4.0);
        let y = dy - sh - 4.0;
        p.fill(at(x, y, sw, sh), 3.0, start_fill);
        if start == 1 {
            p.fill(at(x + sw * 0.55, y + 4.0, 1.0, sh - 8.0), 0.0, inside);
        } else {
            for i in 0..6 {
                let (col, row) = ((i % 3) as f32, (i / 3) as f32);
                p.fill(
                    at(x + 8.0 + col * 18.0, y + 8.0 + row * 14.0, 9.0, 9.0),
                    2.0,
                    inside,
                );
            }
        }
    });
}

/// The accent as text and signs: lighter on dark, darker on light.
fn accent_text(c: &Palette) -> Color {
    ui::theme::own_shade(c.accent.0 & 0x00FF_FFFF, c.light)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_option_is_a_setting() {
        let s = Settings::default();
        for row in options(true, &[]) {
            let OptRow::Opt(o) = row else { continue };
            let key = match o.control {
                Control::Toggle(k) | Control::Choice(k, _) | Control::Slider(k, ..) => k,
                Control::Later => continue,
            };
            assert!(
                pages::VIRTUAL.contains(&key) || s.get(key).is_some(),
                "{key}"
            );
        }
    }

    #[test]
    fn the_looks_set_what_they_show() {
        for (name, set, bar, full, start) in PRESETS {
            let Some(set) = set else { continue };
            let mut s = Settings::default();
            set(&mut s);
            assert_eq!(
                (s.top_bar, s.dock_full, s.start_layout),
                (bar, full, start),
                "{name}"
            );
        }
    }

    #[test]
    fn six_notification_places() {
        let rows = options(false, &[]);
        let places = rows.iter().find_map(|r| match r {
            OptRow::Opt(Opt {
                control: Control::Choice("ToastPosition", list),
                ..
            }) => Some(list.len()),
            _ => None,
        });
        assert_eq!(places, Some(6));
    }
}
