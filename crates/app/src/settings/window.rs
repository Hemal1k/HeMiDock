//! The window of the settings, as Windows 11 Settings: the pages on the left with a search above them, the cards of the
//! page on the right. Every change applies and is saved at once (through the dock, into the test copy only).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::PoisonError;

use config::Settings;
use logic::text::t;
use ui::{
    Align, Button, Color, Event, Fade, Font, Handler, Layer, Menu, MenuItem, Painter, Palette,
    Rect, Style, TextField, Ui, Window, WindowKind,
};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::core::Result;

use super::pages::{self, Facts, List, Page, Row};
use crate::control::{on_accent, paint_slider, slider_bar, wifi::paint_switch};
use shell::keys;
use std::sync::atomic::Ordering;
use ui::{CARD_RADIUS, CONTROL_RADIUS, ITEM_RADIUS, card_fill, card_stroke};

pub const TITLE: &str = "HeMiDock settings";

/// The list of the pages.
const NAV: f32 = 270.0;
const NAV_ROW: f32 = 36.0;
/// Where the cards start, under the title of the page.
const TOP: f32 = 72.0;
const EDGE: f32 = 28.0;
/// The pages stop growing on a very wide window.
const PAGE_WIDTH: f32 = 1500.0;
const CARD: f32 = 66.0;
const GAP: f32 = 3.0;
const BOX: f32 = 32.0;

const BODY: Style = Style::new(Font::Text, 14.0, Align::Start);
const BODY_END: Style = Style::new(Font::Text, 14.0, Align::End);
const SMALL: Style = Style::new(Font::Text, 12.0, Align::Start);
const HINT: Style = Style::new(Font::Text, 12.5, Align::Start);
const HEADER: Style = Style::new(Font::Semibold, 14.0, Align::Start);
const PAGE_TITLE: Style = Style::new(Font::Semibold, 28.0, Align::Start);

/// What the mouse is over.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Nav(usize),
    Search,
    /// The control of a row of the page.
    Row(usize),
    /// The left (true) or right button of a row of two.
    Side(usize, bool),
    /// The cross beside a shortcut.
    Clear(usize),
    More,
    /// A result of the search.
    Found(usize),
    /// The arrow up (true) or down of a row of the control center or of a list.
    Arrow(usize, bool),
    /// Back from a sub-page.
    Back,
    /// A colour of the accent row, 10 = "Choose…".
    Swatch(usize, usize),
    /// A button of the links.
    Link(usize),
    /// The button of the settings file under the pages.
    File,
    /// A button of a row of buttons (the workspaces).
    Button(usize, usize),
}

/// What the menu of the settings file asks the dock for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAction {
    Folder,
    Export,
    Import,
    Reset,
}

type OnFile = Box<dyn Fn(FileAction)>;

/// What the rows of the workspaces ask the dock for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpaceAction {
    New,
    Load(String),
    Save(String),
    /// A shortcut of the workspace pinned to the dock.
    Pin(String),
    Remove(String),
}

type OnSpace = Box<dyn Fn(SpaceAction)>;
/// The names of the saved workspaces.
type SpacesSource = Box<dyn Fn() -> Vec<String>>;

/// Where the keys go.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Focus {
    Nothing,
    Search,
    Row(usize),
}

/// A row placed on the page (points from the top of the cards).
struct Placed {
    item: usize,
    card: Rect,
    control: Rect,
}

struct View {
    rows: Vec<Placed>,
    more: Option<Rect>,
    found: Vec<(Rect, (usize, usize))>,
    height: f32,
}

type Change = Box<dyn Fn(&dyn Fn(&mut Settings))>;
/// The places found for a text of the city: the text, the names.
type Cities = std::sync::Arc<std::sync::Mutex<Option<(String, Vec<String>)>>>;
/// The calendars of Outlook for the row that asked (None: Outlook did not answer).
type Calendars = std::sync::Arc<std::sync::Mutex<Option<(usize, Option<Vec<String>>)>>>;

/// "Check for updates" of the production build: what it is doing or found.
#[derive(Clone, Debug, Default, PartialEq)]
enum Check {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Failed,
    Found(crate::updater::Release),
    /// "Downloading HeMiDock 2.0.1…"
    Busy(String),
    /// The installer runs: the dock ends.
    Done,
}
type Checks = std::sync::Arc<std::sync::Mutex<Check>>;
type TraySource = Box<dyn Fn() -> Vec<String>>;
/// The file names of the apps with an open window.
type AppsSource = Box<dyn Fn() -> Vec<String>>;

pub struct SettingsWindow {
    me: RefCell<Weak<SettingsWindow>>,
    window: Rc<Window>,
    menu: Rc<Menu>,
    layer: RefCell<Option<Layer>>,
    settings: RefCell<Settings>,
    facts: RefCell<Facts>,
    pages: RefCell<Vec<Page>>,
    page: Cell<usize>,
    more_open: Cell<bool>,
    /// The row of a setting found by the search: lit for a moment in the theme colour (`FLASH_TIMER`).
    flashed: Cell<Option<usize>>,
    scroll: Cell<f32>,
    hot: Cell<Option<Spot>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<Spot>,
    /// The slider dragged now: its row and value.
    dragged: Cell<Option<(usize, f64)>>,
    field: RefCell<TextField>,
    focus: Cell<Focus>,
    on_change: RefCell<Option<Change>>,
    windows_light: Cell<bool>,
    /// The menu of the settings file.
    on_file: RefCell<Option<OnFile>>,
    /// The programs with icons in the notification area now.
    tray_source: RefCell<Option<TraySource>>,
    apps_source: RefCell<Option<AppsSource>>,
    spaces_source: RefCell<Option<SpacesSource>>,
    on_space: RefCell<Option<OnSpace>>,
    zone_editor: Rc<crate::zone_editor::ZoneEditor>,
    /// The folder of the settings, for the own picture of Start.
    folder: RefCell<Option<std::path::PathBuf>>,
    /// The preview of the own picture of Start, with its file.
    preview: RefCell<Option<(String, Option<Rc<ui::Pixels>>)>>,
    /// The page a sub-page goes back to.
    back: Cell<usize>,
    /// The row of the shortcut being recorded.
    recording: Cell<Option<usize>>,
    /// Said under a shortcut: a key that cannot be alone, or a shortcut taken from another action.
    note: RefCell<Option<(usize, String)>>,
    /// The places found for the city typed (the text asked for, the names), from the thread of the search.
    cities: Cities,
    calendars: Calendars,
    update_check: Checks,
    /// The choice of an own colour, made at its first use.
    picker: RefCell<Option<Rc<crate::color_picker::ColorPicker>>>,
    /// Opens the setup guide.
    on_guide: RefCell<Option<Box<dyn Fn()>>>,
}

/// The timer of the search for cities: a short pause in typing first.
const CITY_TIMER: usize = 41;
/// Draws again while a highlight or a switch moves.
const FADE_TIMER: usize = 42;
/// The end of the light of a setting found (`flashed`), 1.6 s.
const FLASH_TIMER: usize = 43;

impl SettingsWindow {
    pub fn new(ui: &Rc<Ui>) -> Result<Rc<SettingsWindow>> {
        let window = Window::new(ui, TITLE, WindowKind::Normal)?;
        // Mica of Windows 11
        window.use_mica();
        let me = Rc::new(SettingsWindow {
            me: RefCell::default(),
            window,
            menu: Menu::new(ui)?,
            layer: RefCell::default(),
            settings: RefCell::default(),
            facts: RefCell::default(),
            pages: RefCell::default(),
            page: Cell::default(),
            more_open: Cell::default(),
            flashed: Cell::default(),
            scroll: Cell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            dragged: Cell::default(),
            field: RefCell::default(),
            focus: Cell::new(Focus::Nothing),
            on_change: RefCell::default(),
            windows_light: Cell::new(true),
            recording: Cell::default(),
            back: Cell::default(),
            tray_source: RefCell::default(),
            apps_source: RefCell::default(),
            spaces_source: RefCell::default(),
            on_space: RefCell::default(),
            zone_editor: crate::zone_editor::ZoneEditor::new(ui)?,
            on_file: RefCell::default(),
            folder: RefCell::default(),
            preview: RefCell::default(),
            note: RefCell::default(),
            cities: std::sync::Arc::default(),
            calendars: std::sync::Arc::default(),
            update_check: std::sync::Arc::default(),
            picker: RefCell::default(),
            on_guide: RefCell::default(),
        });
        *me.me.borrow_mut() = Rc::downgrade(&me);
        let weak: Weak<dyn Handler> = Rc::downgrade(&me) as Weak<SettingsWindow>;
        me.window.set_handler(weak);
        Ok(me)
    }

    /// Where the changes go (the dock keeps the settings).
    pub fn set_on_file(&self, act: impl Fn(FileAction) + 'static) {
        *self.on_file.borrow_mut() = Some(Box::new(act));
    }

    /// Open app folder, Export…, Import…, Reset to defaults (asked first).
    fn file_menu(&self) -> Result<()> {
        let me = self.me.borrow().clone();
        let item = |glyph: char, text: &'static str, action: FileAction| {
            let me = me.clone();
            MenuItem::new(glyph, t(text), move || {
                if let Some(w) = me.upgrade()
                    && let Some(act) = &*w.on_file.borrow()
                {
                    act(action);
                }
            })
        };
        let mut items = vec![
            item('\u{E838}', "Open app folder", FileAction::Folder),
            MenuItem::line(),
            item('\u{EDE1}', "Export…", FileAction::Export),
        ];
        items.extend([
            item('\u{E8B5}', "Import…", FileAction::Import),
            MenuItem::line(),
            item('\u{E72C}', "Reset to defaults", FileAction::Reset),
        ]);
        let (_, h) = self.window.client_size();
        let b = file_button(h);
        let at = self.window.to_screen(b);
        self.menu.open(
            items,
            POINT {
                x: at.left,
                y: at.top,
            },
        )
    }

    pub fn set_folder(&self, folder: Option<std::path::PathBuf>) {
        *self.folder.borrow_mut() = folder;
    }

    /// The own picture of Start, read again only when it is another file.
    fn preview(&self, file: &str) -> Option<Rc<ui::Pixels>> {
        let mut cache = self.preview.borrow_mut();
        if cache.as_ref().is_none_or(|c| c.0 != file) {
            let picture = crate::own_picture::load(file, 56).map(Rc::new);
            *cache = Some((file.to_string(), picture));
        }
        cache.as_ref().and_then(|c| c.1.clone())
    }

    pub fn set_tray_source(&self, source: impl Fn() -> Vec<String> + 'static) {
        *self.tray_source.borrow_mut() = Some(Box::new(source));
    }

    pub fn set_spaces_source(&self, source: impl Fn() -> Vec<String> + 'static) {
        *self.spaces_source.borrow_mut() = Some(Box::new(source));
    }

    pub fn set_on_space(&self, act: impl Fn(SpaceAction) + 'static) {
        *self.on_space.borrow_mut() = Some(Box::new(act));
    }

    /// The dock does it, then the rows of the workspaces are read again.
    /// What "Check for updates" says, and its button (empty: none while it works).
    fn check_texts(&self) -> (String, &'static str) {
        let state = self
            .update_check
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let installed = crate::updater::installed_for().is_some();
        match state {
            Check::Idle => (String::new(), "Check now"),
            Check::Checking => (t("Checking…").into(), ""),
            Check::UpToDate => (t("HeMiDock is up to date.").into(), "Check now"),
            Check::Failed => (t("GitHub could not be reached.").into(), "Check now"),
            Check::Found(r) => (
                logic::text::t1("HeMiDock {0} is available.", r.version_text()),
                if installed { "Install" } else { "Download" },
            ),
            Check::Busy(text) => (text, ""),
            Check::Done => (String::new(), ""),
        }
    }

    /// "Check now" asks GitHub (a skipped version counts here); "Install" downloads and runs the installer.
    fn check_update(&self) {
        let state = self
            .update_check
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let (into, waker) = (self.update_check.clone(), self.window.waker());
        let set = move |c: Check| {
            *into.lock().unwrap_or_else(PoisonError::into_inner) = c;
            waker.wake();
        };
        match state {
            Check::Idle | Check::UpToDate | Check::Failed => {
                set(Check::Checking);
                std::thread::spawn(move || {
                    set(match crate::updater::check() {
                        None => Check::Failed,
                        Some(r) if crate::updater::offered(&r, "", false) => Check::Found(r),
                        Some(_) => Check::UpToDate,
                    });
                });
            }
            Check::Found(r) => {
                set(Check::Busy(logic::text::t1(
                    "Downloading HeMiDock {0}…",
                    r.version_text(),
                )));
                std::thread::spawn(move || {
                    let busy = |text: String| {
                        if !text.is_empty() {
                            set(Check::Busy(text));
                        }
                    };
                    let done = crate::updater::install(&r, &busy);
                    set(if done { Check::Done } else { Check::Found(r) });
                });
            }
            Check::Checking | Check::Busy(_) | Check::Done => {}
        }
    }

    fn space(&self, action: SpaceAction) {
        if let Some(act) = &*self.on_space.borrow() {
            act(action);
        }
        self.read_facts();
        self.rebuild();
    }

    /// New (0), Edit (1) or Remove (2) of an own zone layout; the last two change the layout chosen now.
    fn own_zones(&self, k: usize) -> Result<()> {
        use logic::zones::{NAMES, choice_of, own_layouts};
        let (custom, layout) = {
            let s = self.settings.borrow();
            (s.zone_custom.clone(), s.zone_layout)
        };
        let layouts = own_layouts(&custom);
        let own = choice_of(layout)
            .checked_sub(NAMES.len())
            .filter(|&n| n < layouts.len());
        let me = self.me.borrow().clone();
        let save = move |index: Option<usize>, fallback: String| {
            move |name: String, zones: String| {
                let Some(w) = me.upgrade() else {
                    return;
                };
                let name = if name.is_empty() { fallback } else { name };
                let custom = w.settings.borrow().zone_custom.clone();
                let (custom, layout) = logic::zone_edit::put(&custom, index, &name, &zones);
                w.change(|s| {
                    s.set("ZoneCustom", &serde_json::Value::from(custom.clone()));
                    s.set("ZoneLayout", &serde_json::Value::from(layout));
                });
                w.read_facts();
                w.rebuild();
            }
        };
        match (k, own) {
            (0, _) => {
                let name = logic::text::t1("My layout {0}", layouts.len() + 1);
                let answer = save(None, name.clone());
                self.zone_editor
                    .ask(t("New zone layout"), &name, "", answer)?;
            }
            (1, Some(n)) => {
                let (name, zones) = &layouts[n];
                let name = if name.is_empty() {
                    t("Custom").to_string()
                } else {
                    name.clone()
                };
                let answer = save(Some(n), name.clone());
                self.zone_editor
                    .ask(t("Edit zone layout"), &name, zones, answer)?;
            }
            (_, Some(n)) => {
                let name = zone_names(&custom).swap_remove(n);
                let question = logic::text::t1("Remove the layout {0}?", name);
                if crate::dialogs::confirm(self.window.hwnd(), t("Remove the layout"), &question) {
                    let (custom, layout) = logic::zone_edit::remove(&custom, layout, n);
                    self.change(|s| {
                        s.set("ZoneCustom", &serde_json::Value::from(custom.clone()));
                        s.set("ZoneLayout", &serde_json::Value::from(layout));
                    });
                    self.read_facts();
                    self.rebuild();
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn set_apps_source(&self, source: impl Fn() -> Vec<String> + 'static) {
        *self.apps_source.borrow_mut() = Some(Box::new(source));
    }

    /// The facts of the PC with the apps of the notification area as they are now.
    fn read_facts(&self) {
        let paths = self
            .tray_source
            .borrow()
            .as_ref()
            .map(|s| s())
            .unwrap_or_default();
        let mut f = facts(&paths);
        f.tray_apps = crate::diag::timed("settings", "tray apps", 20, || tray_apps(paths));
        let rules = logic::zones::rules(&self.settings.borrow().app_rules);
        f.rules = rules.into_iter().map(|r| r.0).collect();
        if let Some(source) = &*self.spaces_source.borrow() {
            f.spaces = source();
        }
        f.zone_names = zone_names(&self.settings.borrow().zone_custom);
        *self.facts.borrow_mut() = f;
    }

    pub fn set_on_guide(&self, open: impl Fn() + 'static) {
        *self.on_guide.borrow_mut() = Some(Box::new(open));
    }

    pub fn set_on_change(&self, change: impl Fn(&dyn Fn(&mut Settings)) + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(change));
    }

    /// The window, as the owner of the dialogs of Windows.
    pub fn hwnd(&self) -> windows::Win32::Foundation::HWND {
        self.window.hwnd()
    }

    pub fn shown(&self) -> bool {
        self.window.visible()
    }

    /// What the PC has and the names of the tray apps, read on a thread of its own a while after the start: the first
    /// opening is quick then (on a slow notebook it took a while and much of the processor).
    pub fn prepare(&self) {
        let paths = self
            .tray_source
            .borrow()
            .as_ref()
            .map(|s| s())
            .unwrap_or_default();
        ask_hardware_later(paths);
    }

    /// Opens the window on the monitor under the mouse, at a page when its id is given ("dock", "clock" …).
    pub fn open(&self, settings: &Settings, page: Option<&str>) -> Result<()> {
        *self.settings.borrow_mut() = settings.clone();
        crate::diag::timed("settings", "facts", 20, || self.read_facts());
        self.windows_light.set(system::theme::windows_light());
        crate::diag::timed("settings", "pages", 20, || self.rebuild());
        if let Some(n) = page.and_then(|id| self.pages.borrow().iter().position(|p| p.id == id)) {
            self.go_to(n);
        }
        if !self.window.visible() {
            let mut at = POINT::default();
            // SAFETY: a local struct.
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) };
            let (work, scale) = ui::monitor_work_area(Some(at));
            let (ww, wh) = (work.right - work.left, work.bottom - work.top);
            let w = ((1035.0 * scale) as i32).min(ww * 9 / 10);
            let h = ((725.0 * scale) as i32).min(wh * 9 / 10);
            let (left, top) = (work.left + (ww - w) / 2, work.top + (wh - h) / 2);
            self.window.place(RECT {
                left,
                top,
                right: left + w,
                bottom: top + h,
            });
        }
        self.window.show();
        crate::diag::timed("settings", "first frame", 30, || self.resize())
    }

    /// The settings changed elsewhere (the dock, the control center).
    /// The facts again (the weather came): the pages with them.
    pub fn refresh_facts(&self) -> Result<()> {
        self.read_facts();
        self.rebuild();
        self.redraw()
    }

    pub fn update(&self, settings: &Settings) -> Result<()> {
        if *self.settings.borrow() == *settings {
            return Ok(());
        }
        let language = self.settings.borrow().language != settings.language;
        *self.settings.borrow_mut() = settings.clone();
        if language {
            self.rebuild();
        }
        self.redraw()
    }

    fn rebuild(&self) {
        *self.pages.borrow_mut() = pages::pages(&self.facts.borrow());
    }

    /// The settings a search of Start finds: at most four, each its title, its place
    /// ("Page › Section") and its key for `open_found`.
    pub fn find(&self, settings: &Settings, query: &str) -> Vec<(String, String, String)> {
        let simple = logic::search::simple(query);
        let first = simple.split_whitespace().next().unwrap_or_default();
        if first.chars().count() < 2 {
            return vec![];
        }
        if self.pages.borrow().is_empty() {
            self.rebuild();
        }
        let pages = self.pages.borrow();
        let hits = pages::search(&pages, settings, &self.facts.borrow(), query);
        hits.into_iter()
            .take(4)
            .map(|(n, i)| {
                let page = &pages[n];
                let section = page.items[..i]
                    .iter()
                    .rev()
                    .find(|it| it.row == Row::Header)
                    .map(|it| it.title);
                let place = match section {
                    Some(s) if !s.is_empty() => format!("{} › {}", t(page.title), t(s)),
                    _ => t(page.title).to_string(),
                };
                (
                    t(page.items[i].title).to_string(),
                    place,
                    format!("{n}:{i}"),
                )
            })
            .collect()
    }

    /// Opens the page of a setting found in Start and points at it.
    pub fn open_found(&self, settings: &Settings, key: &str) -> Result<()> {
        self.open(settings, None)?;
        let Some((n, i)) = key.split_once(':') else {
            return Ok(());
        };
        let (Ok(n), Ok(i)) = (n.parse::<usize>(), i.parse::<usize>()) else {
            return Ok(());
        };
        let more = self
            .pages
            .borrow()
            .get(n)
            .and_then(|p| p.items.get(i))
            .map(|it| it.more);
        let Some(more) = more else {
            return Ok(());
        };
        self.go_to(n);
        self.more_open.set(more);
        self.show_row(i);
        self.resize()
    }

    fn go_to(&self, n: usize) {
        // a sub-page goes back to its page, a row that opens it sets where it came from
        let parent = self.pages.borrow().get(n).and_then(|p| p.parent);
        if let Some(parent) =
            parent.and_then(|id| self.pages.borrow().iter().position(|p| p.id == id))
        {
            self.back.set(parent);
        }
        self.stop_recording();
        self.note.take();
        self.page.set(n);
        self.flashed.set(None);
        self.scroll.set(0.0);
        self.more_open.set(false);
        self.leave_field();
        self.field.borrow_mut().clear();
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
                p.fill(Rect::new(0.0, 0.0, w, h), 0.0, back(&c));
            }
            self.paint(p, w, h, &c);
        })?;
        // a highlight or the knob of a switch still moving: drawn again in a moment
        if self.fade.running() || ui::fade::knobs_running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        Ok(())
    }

    /// The text of the search, None while the field is used for a row.
    fn query(&self) -> Option<String> {
        if matches!(self.focus.get(), Focus::Row(_)) {
            return None;
        }
        let field = self.field.borrow();
        let text = field.text().trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    fn content_width(&self, w: f32) -> f32 {
        (w - NAV - 2.0 * EDGE).clamp(200.0, PAGE_WIDTH)
    }

    fn view(&self, gfx: &ui::Gfx, w: f32) -> View {
        let s = self.settings.borrow();
        let f = self.facts.borrow();
        let pages = self.pages.borrow();
        let width = self.content_width(w);
        let x = NAV + EDGE;
        let mut y = 0.0;
        let mut view = View {
            rows: vec![],
            more: None,
            found: vec![],
            height: 0.0,
        };
        if let Some(query) = self.query() {
            for hit in pages::search(&pages, &s, &f, &query) {
                view.found.push((Rect::new(x, y, width, 56.0), hit));
                y += 56.0 + GAP;
            }
            view.height = y.max(40.0);
            return view;
        }
        let Some(page) = pages.get(self.page.get()) else {
            return view;
        };
        let shown = |i: usize| page.items[i].shown(&s, &f);
        let place = |i: usize, y: &mut f32, view: &mut View| {
            let item = &page.items[i];
            match &item.row {
                Row::Header => {
                    // only over something shown, up to the next header
                    let any = page.items[i + 1..]
                        .iter()
                        .take_while(|x| x.row != Row::Header)
                        .any(|x| !x.more && x.shown(&s, &f));
                    if !any {
                        return;
                    }
                    *y += if *y == 0.0 { 0.0 } else { 22.0 };
                    let r = Rect::new(x + 2.0, *y, width, 20.0);
                    view.rows.push(Placed {
                        item: i,
                        card: r,
                        control: r,
                    });
                    *y += 28.0;
                }
                Row::Gap => *y += 10.0,
                Row::Hint => {
                    let text = t(item.title);
                    let h = gfx.wrapped_height(text, HINT, width - 2.0);
                    let r = Rect::new(x + 2.0, *y + 10.0, width - 2.0, h);
                    view.rows.push(Placed {
                        item: i,
                        card: r,
                        control: r,
                    });
                    *y += h + 10.0 + GAP;
                }
                row => {
                    let h = if matches!(
                        row,
                        Row::Info(_) | Row::Quick(..) | Row::Item(..) | Row::Tray(_)
                    ) {
                        52.0
                    } else {
                        CARD
                    };
                    let card = Rect::new(x, *y, width, h);
                    let control = control_place(gfx, row, card, &s);
                    view.rows.push(Placed {
                        item: i,
                        card,
                        control,
                    });
                    *y += h + GAP;
                }
            }
        };
        for i in (0..page.items.len()).filter(|&i| !page.items[i].more && shown(i)) {
            place(i, &mut y, &mut view);
        }
        let more: Vec<usize> = (0..page.items.len())
            .filter(|&i| page.items[i].more && shown(i))
            .collect();
        if !more.is_empty() {
            y += 22.0;
            view.more = Some(Rect::new(x, y, width, 48.0));
            y += 48.0 + GAP;
            if self.more_open.get() {
                for i in more {
                    place(i, &mut y, &mut view);
                }
            }
        }
        view.height = y;
        view
    }

    fn paint(&self, p: &Painter, w: f32, h: f32, c: &Palette) {
        let hot = self.fade.hover();
        // the search
        let search = search_box();
        p.fill(search, CONTROL_RADIUS, c.control);
        p.outline(search, CONTROL_RADIUS, c.control_stroke);
        if self.focus.get() == Focus::Search {
            let line = Rect::new(
                search.x + 1.0,
                search.y + search.h - 2.0,
                search.w - 2.0,
                2.0,
            );
            p.fill(line, 1.0, c.accent);
        }
        let inner = Rect::new(search.x + 11.0, search.y, search.w - 44.0, search.h);
        if matches!(self.focus.get(), Focus::Row(_)) {
            p.text(t("Search"), inner, BODY, c.text2);
        } else {
            self.field.borrow().paint(p, inner, t("Search"), c);
        }
        p.glyph(
            '\u{E721}',
            Rect::new(search.x + search.w - 32.0, search.y, 24.0, search.h),
            13.0,
            c.text2,
        );
        // the pages
        let searching = self.query().is_some();
        let main = self.nav_page();
        for (n, page) in self.pages.borrow().iter().enumerate() {
            if page.parent.is_some() {
                continue;
            }
            let r = nav_row(n);
            let chosen = n == main && !searching;
            if chosen {
                p.fill(r, CONTROL_RADIUS, c.hover);
            } else {
                hot.fill(p, Spot::Nav(n), r, CONTROL_RADIUS, c.hover);
            }
            if chosen {
                let pill = Rect::new(r.x, r.y + (r.h - 16.0) / 2.0, 3.0, 16.0);
                p.fill(pill, 1.5, c.accent);
            }
            p.glyph(
                page.glyph,
                Rect::new(r.x + 14.0, r.y, 18.0, r.h),
                16.0,
                c.text,
            );
            p.text(
                t(page.title),
                Rect::new(r.x + 46.0, r.y, r.w - 52.0, r.h),
                BODY,
                c.text,
            );
        }
        // the settings file
        let file = file_button(h);
        p.fill(file, CONTROL_RADIUS, c.control);
        p.outline(file, CONTROL_RADIUS, c.control_stroke);
        hot.fill(p, Spot::File, file, CONTROL_RADIUS, c.hover);
        p.glyph('\u{E8CB}', file, 15.0, c.text);
        // the page
        let pages = self.pages.borrow();
        let page = pages.get(self.page.get());
        let mut title = if searching {
            t("Search results").to_string()
        } else {
            page.map_or("", |p| t(p.title)).to_string()
        };
        let width = self.content_width(w);
        let mut at = NAV + EDGE;
        if !searching && page.is_some_and(|p| p.parent.is_some()) {
            // "Start menu › Items of the power button" with a button back
            let b = back_button();
            hot.fill(p, Spot::Back, b, CONTROL_RADIUS, c.hover);
            p.glyph('\u{E72B}', b, 14.0, c.text);
            at += 44.0;
            if let Some(parent) = pages.get(self.back.get()) {
                title = format!("{} › {title}", t(parent.title));
            }
        }
        p.clip(Rect::new(at, 18.0, w - at - EDGE, 40.0), |p| {
            p.text(
                &title,
                Rect::new(at, 18.0, width + NAV + EDGE - at, 40.0),
                PAGE_TITLE,
                c.text,
            );
        });
        let view = self.view(p.gfx, w);
        let area = Rect::new(NAV, TOP, w - NAV, h - TOP);
        let scroll = self
            .scroll
            .get()
            .clamp(0.0, (view.height + 24.0 - area.h).max(0.0));
        p.clip(area, |p| {
            p.at(0.0, TOP - scroll, |p| self.paint_page(p, &view, &pages, c));
        });
    }

    fn paint_page(&self, p: &Painter, view: &View, pages: &[Page], c: &Palette) {
        let hot = self.fade.hover();
        let s = self.settings.borrow();
        let card = |r: Rect| {
            p.fill(r, CARD_RADIUS, card_fill(c));
            p.outline(r, CARD_RADIUS, card_stroke(c));
        };
        if self.query().is_some() {
            if view.found.is_empty() {
                let r = Rect::new(NAV + EDGE + 2.0, 10.0, 600.0, 20.0);
                p.text(t("No setting found"), r, HINT, c.text2);
            }
            for (n, (r, (page, item))) in view.found.iter().enumerate() {
                card(*r);
                hot.fill(p, Spot::Found(n), *r, CARD_RADIUS, c.hover);
                let it = &pages[*page].items[*item];
                let title = Rect::new(r.x + 18.0, r.y + 9.0, r.w - 36.0, 20.0);
                p.text(t(it.title), title, BODY, c.text);
                let place = Rect::new(r.x + 18.0, r.y + 30.0, r.w - 36.0, 16.0);
                p.text(t(pages[*page].title), place, SMALL, c.text2);
            }
            return;
        }
        let Some(page) = pages.get(self.page.get()) else {
            return;
        };
        if let Some(r) = view.more {
            card(r);
            hot.fill(p, Spot::More, r, CARD_RADIUS, c.hover);
            p.text(
                t("More options"),
                Rect::new(r.x + 18.0, r.y, r.w - 60.0, r.h),
                BODY,
                c.text,
            );
            let glyph = if self.more_open.get() {
                '\u{E70E}'
            } else {
                '\u{E70D}'
            };
            p.glyph(
                glyph,
                Rect::new(r.x + r.w - 40.0, r.y, 20.0, r.h),
                12.0,
                c.text,
            );
        }
        for placed in &view.rows {
            let item = &page.items[placed.item];
            let r = placed.card;
            match &item.row {
                Row::Header => {
                    p.text(t(item.title), r, HEADER, c.text);
                    continue;
                }
                Row::Hint => {
                    p.text_wrapped(t(item.title), r, HINT, c.text2);
                    continue;
                }
                _ => {}
            }
            card(r);
            if self.flashed.get() == Some(placed.item) {
                p.outline_width(r, CARD_RADIUS, 2.0, c.accent);
            }
            let control = placed.control;
            let title = Rect::new(
                r.x + 18.0,
                r.y,
                (control.x - 16.0 - r.x - 18.0).max(40.0),
                r.h,
            );
            let name = match item.row {
                Row::Quick(tiles, n) => self.quick_id(tiles, n).map_or("", quick_name),
                Row::Item(list, g, n) => pages::list_id(&s, list, g, n).map_or("", t),
                Row::Tray(n) => {
                    let f = self.facts.borrow();
                    let name = f.tray_apps.get(n).map_or("", |a| a.1.as_str());
                    p.text(name, title, BODY, c.text);
                    ""
                }
                Row::Rule(n) => {
                    let f = self.facts.borrow();
                    let name = f.rules.get(n).map_or("", String::as_str);
                    p.text(name, title, BODY, c.text);
                    ""
                }
                Row::Space(n) => {
                    let f = self.facts.borrow();
                    let name = f.spaces.get(n).map_or("", String::as_str);
                    p.text(name, title, BODY, c.text);
                    ""
                }
                _ => t(item.title),
            };
            if matches!(item.row, Row::Nav(_)) {
                hot.fill(p, Spot::Row(placed.item), r, CARD_RADIUS, c.hover);
            }
            p.text(name, title, BODY, c.text);
            let lit = hot.is(Spot::Row(placed.item));
            self.paint_control(p, item, placed, lit, &s, c);
        }
    }

    fn paint_control(
        &self,
        p: &Painter,
        item: &pages::Item,
        placed: &Placed,
        lit: bool,
        s: &Settings,
        c: &Palette,
    ) {
        let r = placed.control;
        let i = placed.item;
        let hot = self.fade.hover();
        let value = |key: &str| pages::value(s, key, self.windows_light.get());
        // a button lit by the part of it under the mouse (fading in and out)
        let button = |r: Rect, spot: Option<Spot>| {
            p.fill(r, CONTROL_RADIUS, c.control);
            p.outline(r, CONTROL_RADIUS, c.control_stroke);
            if let Some(spot) = spot {
                hot.fill(p, spot, r, CONTROL_RADIUS, c.hover);
            }
        };
        match &item.row {
            Row::Toggle(key) => {
                let on = value(key) != 0.0;
                let switch = Rect::new(r.x, r.y + (r.h - 20.0) / 2.0, 40.0, 20.0);
                paint_switch(p, switch, on, lit, c);
                let text = Rect::new(r.x + 52.0, r.y, r.w - 52.0, r.h);
                p.text(t(if on { "On" } else { "Off" }), text, BODY, c.text);
            }
            Row::Choice(key, options) => {
                button(r, Some(Spot::Row(i)));
                let chosen = value(key) as usize;
                let text = options.get(chosen).map_or("", String::as_str);
                p.text(
                    text,
                    Rect::new(r.x + 12.0, r.y, r.w - 44.0, r.h),
                    BODY,
                    c.text,
                );
                p.glyph(
                    '\u{E70D}',
                    Rect::new(r.x + r.w - 30.0, r.y, 18.0, r.h),
                    12.0,
                    c.text2,
                );
            }
            Row::Slider(key, low, high, _, decimals, unit) => {
                let v = match self.dragged.get() {
                    Some((row, v)) if row == i => v,
                    _ => value(key),
                };
                let text = format!("{v:.*}{unit}", decimals);
                p.text(&text, Rect::new(r.x, r.y, 64.0, r.h), BODY_END, c.text2);
                let slider = Rect::new(r.x + 78.0, r.y, 220.0, r.h);
                let level = ((v - low) / (high - low)) as f32;
                paint_slider(p, slider, level, c);
            }
            Row::Text(key) | Row::Time(key) => {
                p.fill(r, CONTROL_RADIUS, c.control);
                p.outline(r, CONTROL_RADIUS, c.control_stroke);
                let inner = Rect::new(r.x + 11.0, r.y, r.w - 22.0, r.h);
                if self.focus.get() == Focus::Row(i) {
                    let line = Rect::new(r.x + 1.0, r.y + r.h - 2.0, r.w - 2.0, 2.0);
                    p.fill(line, 1.0, c.accent);
                    p.clip(inner, |p| self.field.borrow().paint(p, inner, "", c));
                } else {
                    p.clip(inner, |p| p.text(&pages::text(s, key), inner, BODY, c.text));
                }
            }
            Row::Side(key) => {
                let left = value(key) != 0.0;
                for (n, (name, on)) in [("Left", left), ("Right", !left)].into_iter().enumerate() {
                    let b = Rect::new(r.x + n as f32 * 90.0, r.y, 86.0, r.h);
                    if on {
                        p.fill(b, CONTROL_RADIUS, c.accent);
                    } else {
                        button(b, Some(Spot::Side(i, n == 0)));
                    }
                    let ink = if on { on_accent(c) } else { c.text };
                    p.text(t(name), b, Style::new(Font::Text, 14.0, Align::Middle), ink);
                }
            }
            Row::Key(id) => {
                let (clear, key) = key_parts(r);
                button(clear, Some(Spot::Clear(i)));
                p.glyph('\u{E711}', clear, 10.0, c.text);
                button(key, Some(Spot::Row(i)));
                let combo = pages::shortcut(&s.hotkeys, id);
                let middle = Style::new(Font::Text, 14.0, Align::Middle);
                if self.recording.get() == Some(i) {
                    p.outline(key, CONTROL_RADIUS, c.accent);
                    p.text(t("Press the keys…"), key, middle, c.text);
                } else {
                    let name = combo.map_or_else(|| t("Not set").to_string(), combo_name);
                    let ink = if combo.is_some() { c.text } else { c.text2 };
                    p.text(&name, key, middle, ink);
                }
                if let Some((_, note)) = self.note.borrow().as_ref().filter(|n| n.0 == i) {
                    let card = placed.card;
                    let under =
                        Rect::new(card.x + 18.0, card.y + card.h - 20.0, card.w - 36.0, 16.0);
                    p.text(
                        note,
                        under,
                        Style::new(Font::Text, 11.5, Align::End),
                        c.caution,
                    );
                }
            }
            Row::Info(text) => p.text(text, r, BODY_END, c.text2),
            Row::Later => p.text(t("Not available yet"), r, BODY_END, c.text2),
            Row::Nav(_) => p.glyph('\u{E76C}', r, 12.0, c.text),
            Row::Picture => {
                let shown = Rect::new(r.x, r.y + (BOX - 28.0) / 2.0, 28.0, 28.0);
                if let Some(picture) = self.preview(&s.start_button_image) {
                    p.picture(&picture, shown);
                }
                let choose = Rect::new(r.x + 38.0, r.y, r.w - 38.0, BOX);
                button(choose, Some(Spot::Row(i)));
                p.text(
                    t("Choose…"),
                    choose,
                    Style::new(Font::Text, 14.0, Align::Middle),
                    c.text,
                );
                if let Some((_, note)) = self.note.borrow().as_ref().filter(|n| n.0 == i) {
                    let card = placed.card;
                    let under =
                        Rect::new(card.x + 18.0, card.y + card.h - 20.0, card.w - 36.0, 16.0);
                    p.text(
                        note,
                        under,
                        Style::new(Font::Text, 11.5, Align::End),
                        c.caution,
                    );
                }
            }
            Row::Links => {
                for (k, (name, _)) in pages::LINKS.iter().enumerate() {
                    let b = link_place(r, k);
                    button(b, Some(Spot::Link(k)));
                    p.text(
                        t(name),
                        b,
                        Style::new(Font::Text, 14.0, Align::Middle),
                        c.text,
                    );
                }
            }
            Row::Accent => {
                let now = s.accent_color.to_uppercase();
                let parts = accent_parts(r);
                for (k, hex) in pages::ACCENTS.iter().enumerate() {
                    let b = parts[k];
                    p.fill(b, ITEM_RADIUS, hex_color(hex));
                    if *hex == now {
                        p.outline(b.inset(1.0), ITEM_RADIUS - 1.0, c.text);
                        p.glyph('\u{E73E}', b, 12.0, Color(0xFFFF_FFFF));
                    } else if hot.is(Spot::Swatch(i, k)) {
                        p.outline(b, ITEM_RADIUS, c.text2);
                    }
                }
                let choose = parts[10];
                button(choose, Some(Spot::Swatch(i, 10)));
                let own = Rect::new(choose.x + 10.0, choose.y + (BOX - 16.0) / 2.0, 16.0, 16.0);
                p.fill(own, 4.0, hex_color(&now));
                if !pages::ACCENTS.contains(&now.as_str()) {
                    p.outline(own, 4.0, c.text);
                }
                let text = Rect::new(own.x + 24.0, choose.y, choose.w - 34.0, BOX);
                p.text(t("Choose…"), text, BODY, c.text);
            }
            Row::AddRule => {
                button(r, Some(Spot::Row(i)));
                let middle = Style::new(Font::Text, 14.0, Align::Middle);
                p.text(t("Add…"), r, middle, c.text);
            }
            Row::Calendars => {
                button(r, Some(Spot::Row(i)));
                let middle = Style::new(Font::Text, 14.0, Align::Middle);
                p.text(t("Choose…"), r, middle, c.text);
            }
            Row::NewSpace => {
                button(r, Some(Spot::Row(i)));
                let middle = Style::new(Font::Text, 14.0, Align::Middle);
                p.text(t("Save"), r, middle, c.text);
            }
            Row::Guide | Row::Launcher => {
                button(r, Some(Spot::Row(i)));
                let middle = Style::new(Font::Text, 14.0, Align::Middle);
                p.text(t("Open"), r, middle, c.text);
            }
            Row::CheckUpdate => {
                let middle = Style::new(Font::Text, 14.0, Align::Middle);
                let (text, label) = self.check_texts();
                let w = check_button(p.gfx, label);
                let b = Rect::new(r.x + r.w - w, r.y, w, BOX);
                if !label.is_empty() {
                    button(b, Some(Spot::Row(i)));
                    p.text(t(label), b, middle, c.text);
                }
                let said = Rect::new(r.x, r.y, r.w - w - 12.0, BOX);
                p.text(&text, said, BODY_END, c.text2);
            }
            Row::Space(_) | Row::OwnZones => {
                let middle = Style::new(Font::Text, 14.0, Align::Middle);
                let names = buttons_of(&item.row);
                // Edit and Remove only for an own layout
                let own = logic::zones::choice_of(s.zone_layout) >= logic::zones::NAMES.len();
                for (k, (b, name)) in space_parts(p.gfx, r, names)
                    .into_iter()
                    .zip(names)
                    .enumerate()
                {
                    let off = item.row == Row::OwnZones && k > 0 && !own;
                    button(b, (!off).then_some(Spot::Button(i, k)));
                    p.text(t(name), b, middle, if off { c.text3 } else { c.text });
                }
            }
            Row::Rule(n) => {
                let (choice, remove) = rule_parts(p.gfx, r);
                button(choice, Some(Spot::Row(i)));
                let text = rule_choice(s, self.facts.borrow().rules.get(*n));
                let at = Rect::new(choice.x + 12.0, choice.y, choice.w - 44.0, BOX);
                p.text(&text, at, BODY, c.text);
                let arrow = Rect::new(choice.x + choice.w - 30.0, choice.y, 18.0, BOX);
                p.glyph('\u{E70D}', arrow, 12.0, c.text2);
                button(remove, Some(Spot::Clear(i)));
                let middle = Style::new(Font::Text, 14.0, Align::Middle);
                p.text(t("Remove"), remove, middle, c.text);
            }
            Row::Tray(n) => {
                let f = self.facts.borrow();
                let Some((path, _)) = f.tray_apps.get(*n) else {
                    return;
                };
                let on = pages::tray_shown(s, path);
                let (switch, ..) = item_parts(r, false);
                paint_switch(p, switch, on, lit, c);
                let text = Rect::new(switch.x + 52.0, r.y, r.w - 52.0, r.h);
                p.text(t(if on { "Shown" } else { "Hidden" }), text, BODY, c.text);
            }
            Row::Item(list, g, n) => {
                let Some(id) = pages::list_id(s, *list, *g, *n) else {
                    return;
                };
                let on = pages::list_shown(s, *list, id);
                let (switch, up, down) = item_parts(r, *list != List::Places);
                paint_switch(p, switch, on, lit, c);
                let text = Rect::new(switch.x + 52.0, r.y, 60.0, r.h);
                p.text(t(if on { "On" } else { "Off" }), text, BODY, c.text);
                let count = pages::list_groups(s, *list).get(*g).map_or(0, Vec::len);
                for (b, glyph, can, upward) in [
                    (up, '\u{E70E}', *n > 0, true),
                    (down, '\u{E70D}', n + 1 < count, false),
                ] {
                    if b.w == 0.0 {
                        continue;
                    }
                    button(b, can.then_some(Spot::Arrow(i, upward)));
                    let ink = if can { c.text } else { c.text2.with_alpha(90) };
                    p.glyph(glyph, b, 12.0, ink);
                }
            }
            Row::Quick(tiles, n) => {
                let Some(id) = self.quick_id(*tiles, *n) else {
                    return;
                };
                let count = self.quick_count(*tiles);
                let (up, down, switch) = quick_parts(r);
                for (b, glyph, can, upward) in [
                    (up, '\u{E70E}', *n > 0, true),
                    (down, '\u{E70D}', n + 1 < count, false),
                ] {
                    button(b, can.then_some(Spot::Arrow(i, upward)));
                    let ink = if can { c.text } else { c.text2.with_alpha(90) };
                    p.glyph(glyph, b, 12.0, ink);
                }
                let f = self.facts.borrow();
                let on = crate::control::quick_shown(s, id, f.bluetooth, f.mobile);
                paint_switch(p, switch, on, lit, c);
            }
            Row::Header | Row::Hint | Row::Gap => {}
        }
    }

    /// The own choice of a colour, opened on the accent colour of the settings; the chosen one becomes it.
    fn choose_color(&self) -> Result<()> {
        if self.picker.borrow().is_none() {
            let picker = crate::color_picker::ColorPicker::new(self.window.ui())?;
            *self.picker.borrow_mut() = Some(picker);
        }
        let hex = self.settings.borrow().accent_color.clone();
        let me = self.me.borrow().clone();
        let picker = self.picker.borrow().clone();
        if let Some(picker) = picker {
            picker.ask(&hex, move |hex| {
                if let Some(w) = me.upgrade() {
                    w.change(|s| s.accent_color = hex.clone());
                    let _ = w.redraw();
                }
            })?;
        }
        Ok(())
    }

    /// The page chosen on the left: the page of a sub-page.
    fn nav_page(&self) -> usize {
        let sub = self
            .pages
            .borrow()
            .get(self.page.get())
            .is_some_and(|p| p.parent.is_some());
        if sub {
            self.back.get()
        } else {
            self.page.get()
        }
    }

    fn under(&self, x: f32, y: f32) -> Option<Spot> {
        if search_box().contains(x, y) {
            return Some(Spot::Search);
        }
        if file_button(self.window.client_size().1).contains(x, y) {
            return Some(Spot::File);
        }
        let count = self
            .pages
            .borrow()
            .iter()
            .filter(|p| p.parent.is_none())
            .count();
        if let Some(n) = (0..count).find(|&n| nav_row(n).contains(x, y)) {
            return Some(Spot::Nav(n));
        }
        let sub = self
            .pages
            .borrow()
            .get(self.page.get())
            .is_some_and(|p| p.parent.is_some());
        if sub && self.query().is_none() && back_button().contains(x, y) {
            return Some(Spot::Back);
        }
        if y < TOP {
            return None;
        }
        let (w, _) = self.window.client_size();
        let view = self.view(self.window.ui().gfx(), w);
        let y = y - TOP + self.scroll.get();
        if let Some(n) = view.found.iter().position(|(r, _)| r.contains(x, y)) {
            return Some(Spot::Found(n));
        }
        if view.more.is_some_and(|r| r.contains(x, y)) {
            return Some(Spot::More);
        }
        let pages = self.pages.borrow();
        let page = pages.get(self.page.get())?;
        for placed in &view.rows {
            let i = placed.item;
            match page.items[i].row {
                Row::Side(_) => {
                    let r = placed.control;
                    if Rect::new(r.x, r.y, 86.0, r.h).contains(x, y) {
                        return Some(Spot::Side(i, true));
                    }
                    if Rect::new(r.x + 90.0, r.y, 86.0, r.h).contains(x, y) {
                        return Some(Spot::Side(i, false));
                    }
                }
                Row::Key(_) => {
                    let (clear, key) = key_parts(placed.control);
                    if clear.contains(x, y) {
                        return Some(Spot::Clear(i));
                    }
                    if key.contains(x, y) {
                        return Some(Spot::Row(i));
                    }
                }
                Row::Nav(_) => {
                    if placed.card.contains(x, y) {
                        return Some(Spot::Row(i));
                    }
                }
                Row::Picture => {
                    let r = placed.control;
                    if Rect::new(r.x + 38.0, r.y, r.w - 38.0, BOX).contains(x, y) {
                        return Some(Spot::Row(i));
                    }
                }
                Row::Links => {
                    let k = (0..pages::LINKS.len())
                        .find(|&k| link_place(placed.control, k).contains(x, y));
                    if let Some(k) = k {
                        return Some(Spot::Link(k));
                    }
                }
                Row::Accent => {
                    let parts = accent_parts(placed.control);
                    if let Some(k) = parts.iter().position(|b| b.contains(x, y)) {
                        return Some(Spot::Swatch(i, k));
                    }
                }
                Row::Tray(_)
                | Row::AddRule
                | Row::NewSpace
                | Row::Calendars
                | Row::Guide
                | Row::Launcher
                | Row::CheckUpdate => {
                    if placed.control.inset(-4.0).contains(x, y) {
                        return Some(Spot::Row(i));
                    }
                }
                Row::Space(_) | Row::OwnZones => {
                    let names = buttons_of(&page.items[i].row);
                    let parts = space_parts(self.window.ui().gfx(), placed.control, names);
                    if let Some(k) = parts.iter().position(|b| b.contains(x, y)) {
                        return Some(Spot::Button(i, k));
                    }
                }
                Row::Rule(_) => {
                    let (choice, remove) = rule_parts(self.window.ui().gfx(), placed.control);
                    if choice.contains(x, y) {
                        return Some(Spot::Row(i));
                    }
                    if remove.contains(x, y) {
                        return Some(Spot::Clear(i));
                    }
                }
                Row::Item(list, ..) => {
                    let (switch, up, down) = item_parts(placed.control, list != List::Places);
                    if up.w > 0.0 && up.contains(x, y) {
                        return Some(Spot::Arrow(i, true));
                    }
                    if down.w > 0.0 && down.contains(x, y) {
                        return Some(Spot::Arrow(i, false));
                    }
                    if Rect::new(switch.x, placed.control.y, 100.0, BOX).contains(x, y) {
                        return Some(Spot::Row(i));
                    }
                }
                Row::Quick(..) => {
                    let (up, down, switch) = quick_parts(placed.control);
                    if up.contains(x, y) {
                        return Some(Spot::Arrow(i, true));
                    }
                    if down.contains(x, y) {
                        return Some(Spot::Arrow(i, false));
                    }
                    if switch.inset(-4.0).contains(x, y) {
                        return Some(Spot::Row(i));
                    }
                }
                Row::Toggle(_) | Row::Choice(..) | Row::Text(_) | Row::Time(_) => {
                    if placed.control.inset(-4.0).contains(x, y) {
                        return Some(Spot::Row(i));
                    }
                }
                Row::Slider(..) => {
                    let r = placed.control;
                    if Rect::new(r.x + 78.0, r.y, 220.0, r.h).contains(x, y) {
                        return Some(Spot::Row(i));
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Changes the settings here and where they are kept.
    /// The place of the windows of `exe` (None: its rule goes); the rows of the rules again.
    fn set_rule(&self, exe: &str, place: Option<&str>) {
        self.change(|s| s.app_rules = logic::zones::set_rule(&s.app_rules, exe, place));
        self.read_facts();
        self.rebuild();
    }

    /// A menu under the part `part` of the control of the row `i`.
    fn menu_under(
        &self,
        i: usize,
        part: impl Fn(Rect) -> Rect,
        items: Vec<MenuItem>,
    ) -> Result<()> {
        self.menu_under_as(i, part, items, false)
    }

    /// `quiet`: suggestions under the field, which keeps the keyboard.
    fn menu_under_as(
        &self,
        i: usize,
        part: impl Fn(Rect) -> Rect,
        items: Vec<MenuItem>,
        quiet: bool,
    ) -> Result<()> {
        let (w, _) = self.window.client_size();
        let view = self.view(self.window.ui().gfx(), w);
        if let Some(placed) = view.rows.iter().find(|p| p.item == i) {
            let r = part(placed.control);
            let on_screen = Rect::new(r.x, r.y + TOP - self.scroll.get(), r.w, r.h);
            let screen = self.window.to_screen(on_screen);
            let at = POINT {
                x: (screen.left + screen.right) / 2,
                y: screen.bottom,
            };
            if quiet {
                self.menu.suggest(items, at)?;
            } else {
                self.menu.open(items, at)?;
            }
        }
        Ok(())
    }

    fn change(&self, change: impl Fn(&mut Settings)) {
        change(&mut self.settings.borrow_mut());
        if let Some(keep) = &*self.on_change.borrow() {
            keep(&change);
        }
    }

    fn set(&self, key: &'static str, v: f64) {
        let also = std::cell::Cell::new(pages::Also::Nothing);
        self.change(|s| also.set(pages::set_value(s, key, v)));
        if let pages::Also::WindowsTheme(light) = also.take() {
            self.windows_light.set(light);
            std::thread::spawn(move || system::theme::set_windows(light));
        }
        if key == "Language" {
            self.rebuild();
        }
    }

    fn item(&self, i: usize) -> Option<pages::Item> {
        self.pages
            .borrow()
            .get(self.page.get())?
            .items
            .get(i)
            .cloned()
    }

    /// A slider at this x: its row and value by its steps.
    fn slider_value(&self, i: usize, x: f32) -> Option<f64> {
        let Row::Slider(_, low, high, step, ..) = self.item(i)?.row else {
            return None;
        };
        let (w, _) = self.window.client_size();
        let view = self.view(self.window.ui().gfx(), w);
        let placed = view.rows.iter().find(|p| p.item == i)?;
        let bar = slider_bar(Rect::new(
            placed.control.x + 78.0,
            placed.control.y,
            220.0,
            placed.control.h,
        ));
        let level = f64::from(((x - bar.x) / bar.w).clamp(0.0, 1.0));
        let v = low + (high - low) * level;
        Some(
            ((v - low) / step)
                .round()
                .mul_add(step, low)
                .clamp(low, high),
        )
    }

    fn stop_recording(&self) {
        if self.recording.take().is_some() {
            keys::OPTIONS.record.store(false, Ordering::Relaxed);
        }
    }

    /// A shortcut pressed while recording (modifiers << 16 | key): Esc keeps the old one, Backspace or Delete takes it
    /// away; a key alone only when it types nothing. The same keys of another action are taken from it.
    pub fn recorded(&self, code: u32) -> Result<()> {
        let Some(i) = self.recording.get() else {
            return Ok(());
        };
        let Some(Row::Key(id)) = self.item(i).map(|it| it.row) else {
            return Ok(());
        };
        let (mods, key) = (code >> 16, code & 0xFFFF);
        self.note.take();
        match (mods, key) {
            (0, 0x1B) => self.stop_recording(),
            (0, 0x08 | 0x2E) => {
                self.stop_recording();
                self.change(|s| s.hotkeys = pages::set_shortcut(&s.hotkeys, id, None));
            }
            (0, key) if !alone(key) => {
                let note = t(
                    "This key alone is used for typing: add Ctrl, Alt, Shift or Win. Alone: F1 … F24, Pause, Scroll Lock, Print Screen, the menu key or media keys.",
                );
                *self.note.borrow_mut() = Some((i, note.into()));
            }
            combo => {
                self.stop_recording();
                let stored = self.settings.borrow().hotkeys.clone();
                let taken = pages::KEYS
                    .iter()
                    .find(|k| k.0 != id && pages::shortcut(&stored, k.0) == Some(combo));
                if let Some((other, name, ..)) = taken {
                    let text = t("{0} was removed from “{1}”.")
                        .replace("{0}", &combo_name(combo))
                        .replace("{1}", t(name));
                    *self.note.borrow_mut() = Some((i, text));
                    let other = *other;
                    self.change(|s| s.hotkeys = pages::set_shortcut(&s.hotkeys, other, None));
                }
                self.change(|s| s.hotkeys = pages::set_shortcut(&s.hotkeys, id, Some(combo)));
            }
        }
        self.redraw()
    }

    fn click(&self, spot: Spot, x: f32) -> Result<()> {
        let again = self.recording.get().is_some_and(|r| spot == Spot::Row(r));
        self.stop_recording();
        if !matches!(spot, Spot::Row(_)) || !matches!(self.focus.get(), Focus::Row(_)) {
            self.leave_field();
        }
        match spot {
            Spot::Nav(n) => self.go_to(n),
            Spot::Back => self.go_to(self.back.get()),
            Spot::Button(i, k) if self.item(i).is_some_and(|it| it.row == Row::OwnZones) => {
                self.own_zones(k)?;
            }
            Spot::Button(i, k) => {
                let name = match self.item(i).map(|it| it.row) {
                    Some(Row::Space(n)) => self.facts.borrow().spaces.get(n).cloned(),
                    _ => None,
                };
                if let Some(name) = name {
                    self.space(match k {
                        0 => SpaceAction::Load(name),
                        1 => SpaceAction::Save(name),
                        2 => SpaceAction::Pin(name),
                        _ => SpaceAction::Remove(name),
                    });
                }
            }
            Spot::File => self.file_menu()?,
            Spot::Link(k) => match pages::LINKS.get(k) {
                Some((_, url)) if *url == pages::LICENSES => pages::open_licenses(),
                Some((_, url)) => shell::programs::open(url, "", false),
                None => {}
            },
            Spot::Swatch(_, k) => match pages::ACCENTS.get(k) {
                Some(hex) => self.change(|s| s.accent_color = hex.to_string()),
                None => self.choose_color()?,
            },
            Spot::Search => {
                if self.focus.get() != Focus::Search {
                    self.focus.set(Focus::Search);
                }
                let gfx = self.window.ui().gfx();
                let inner_x = x - search_box().x - 11.0;
                self.field.borrow_mut().click(gfx, inner_x, false);
            }
            Spot::Found(n) => {
                let s = self.settings.borrow().clone();
                let hits = pages::search(
                    &self.pages.borrow(),
                    &s,
                    &self.facts.borrow(),
                    &self.query().unwrap_or_default(),
                );
                if let Some(&(page, item)) = hits.get(n) {
                    self.go_to(page);
                    let more = self.pages.borrow()[page].items[item].more;
                    self.more_open.set(more);
                    self.show_row(item);
                }
            }
            Spot::More => self.more_open.set(!self.more_open.get()),
            Spot::Side(i, left) => {
                if let Some(Row::Side(key)) = self.item(i).map(|it| it.row) {
                    self.set(key, f64::from(u8::from(left)));
                }
            }
            // a second click ends the recording
            Spot::Row(_) if again => {}
            Spot::Arrow(i, up) => {
                let delta = if up { -1 } else { 1 };
                match self.item(i).map(|it| it.row) {
                    Some(Row::Quick(tiles, n)) => {
                        if let Some(id) = self.quick_id(tiles, n) {
                            self.change(|s| crate::control::move_by(s, id, delta));
                        }
                    }
                    Some(Row::Item(list, g, n)) => {
                        let id = pages::list_id(&self.settings.borrow(), list, g, n);
                        if let Some(id) = id {
                            self.change(|s| pages::move_in_list(s, list, id, delta));
                        }
                    }
                    _ => {}
                }
            }
            Spot::Clear(i) => match self.item(i).map(|it| it.row) {
                Some(Row::Key(id)) => {
                    self.change(|s| s.hotkeys = pages::set_shortcut(&s.hotkeys, id, None));
                }
                Some(Row::Rule(n)) => {
                    let exe = self.facts.borrow().rules.get(n).cloned();
                    if let Some(exe) = exe {
                        self.set_rule(&exe, None);
                    }
                }
                _ => {}
            },
            Spot::Row(i) => self.click_row(i, x)?,
        }
        self.redraw()
    }

    fn click_row(&self, i: usize, x: f32) -> Result<()> {
        let Some(item) = self.item(i) else {
            return Ok(());
        };
        let s = self.settings.borrow().clone();
        let light = self.windows_light.get();
        match item.row {
            Row::Toggle(key) => self.set(
                key,
                f64::from(u8::from(pages::value(&s, key, light) == 0.0)),
            ),
            Row::Choice(key, options) => {
                let chosen = pages::value(&s, key, light) as usize;
                let me = self.me.borrow().clone();
                let items = options
                    .into_iter()
                    .enumerate()
                    .map(|(n, text)| {
                        let me = me.clone();
                        let glyph = if n == chosen { '\u{E73E}' } else { ' ' };
                        MenuItem::new(glyph, text, move || {
                            if let Some(me) = me.upgrade() {
                                me.set(key, n as f64);
                                let _ = me.redraw();
                            }
                        })
                    })
                    .collect();
                let (w, _) = self.window.client_size();
                let view = self.view(self.window.ui().gfx(), w);
                if let Some(placed) = view.rows.iter().find(|p| p.item == i) {
                    let r = placed.control;
                    let on_screen = Rect::new(r.x, r.y + TOP - self.scroll.get(), r.w, r.h);
                    let screen = self.window.to_screen(on_screen);
                    let at = POINT {
                        x: (screen.left + screen.right) / 2,
                        y: screen.bottom,
                    };
                    self.menu.open(items, at)?;
                }
            }
            Row::Slider(..) => {
                if let Some(v) = self.slider_value(i, x) {
                    self.dragged.set(Some((i, v)));
                    self.window.capture();
                }
            }
            Row::Picture => {
                self.note.take();
                if let Some(file) = crate::own_picture::ask(self.window.hwnd()) {
                    if crate::own_picture::load(&file, 56).is_none() {
                        let note = t("This file cannot be used as a picture.");
                        *self.note.borrow_mut() = Some((i, note.into()));
                    } else {
                        let folder = self.folder.borrow().clone();
                        match crate::own_picture::import_start(&file, folder.as_deref()) {
                            Ok(path) => {
                                self.preview.take();
                                self.change(|s| s.start_button_image = path.clone());
                            }
                            Err(e) => crate::diag::error("start picture", &e.to_string()),
                        }
                    }
                }
            }
            Row::NewSpace => self.space(SpaceAction::New),
            Row::Guide => {
                if let Some(open) = &*self.on_guide.borrow() {
                    open();
                }
            }
            Row::Launcher => shell::launcher::open(),
            Row::CheckUpdate => self.check_update(),
            Row::Calendars => {
                // Outlook may take a moment (it may have to start): on a thread of its own
                let (into, waker) = (self.calendars.clone(), self.window.waker());
                std::thread::spawn(move || {
                    let names = system::outlook::calendar_names().ok();
                    *into
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((i, names));
                    waker.wake();
                });
            }
            Row::AddRule => {
                let apps = self
                    .apps_source
                    .borrow()
                    .as_ref()
                    .map(|f| f())
                    .unwrap_or_default();
                let me = self.me.borrow().clone();
                let items: Vec<MenuItem> = apps
                    .into_iter()
                    .map(|exe| {
                        let me = me.clone();
                        MenuItem::new(' ', exe.clone(), move || {
                            if let Some(me) = me.upgrade() {
                                me.set_rule(&exe, Some("0"));
                                let _ = me.redraw();
                            }
                        })
                    })
                    .collect();
                if !items.is_empty() {
                    self.menu_under(i, |r| r, items)?;
                }
            }
            Row::Rule(n) => {
                let Some(exe) = self.facts.borrow().rules.get(n).cloned() else {
                    return Ok(());
                };
                let now = rule_place(&s, &exe);
                let count = logic::zones::layout(s.zone_layout, &s.zone_custom).len();
                let me = self.me.borrow().clone();
                let mut places: Vec<(String, String)> = (0..count)
                    .map(|k| (k.to_string(), logic::text::t1("Zone {0}", k + 1)))
                    .collect();
                places.push((logic::zones::MAXIMIZED.into(), t("Maximized").into()));
                let items = places
                    .into_iter()
                    .map(|(place, text)| {
                        let (me, exe) = (me.clone(), exe.clone());
                        let glyph = if place == now { '\u{E73E}' } else { ' ' };
                        MenuItem::new(glyph, text, move || {
                            if let Some(me) = me.upgrade() {
                                me.set_rule(&exe, Some(&place));
                                let _ = me.redraw();
                            }
                        })
                    })
                    .collect();
                let gfx = self.window.ui().gfx();
                self.menu_under(i, |r| rule_parts(gfx, r).0, items)?;
            }
            Row::Tray(n) => {
                let path = self.facts.borrow().tray_apps.get(n).map(|a| a.0.clone());
                if let Some(path) = path {
                    let on = pages::tray_shown(&s, &path);
                    self.change(|s| pages::set_tray_shown(s, &path, !on));
                }
            }
            Row::Nav(id) => {
                if id == "icons" {
                    // the apps of the notification area as they are now
                    self.read_facts();
                    self.rebuild();
                }
                let n = self.pages.borrow().iter().position(|p| p.id == id);
                if let Some(n) = n {
                    let from = self.page.get();
                    self.go_to(n);
                    self.back.set(from);
                }
            }
            Row::Item(list, g, n) => {
                if let Some(id) = pages::list_id(&s, list, g, n) {
                    let on = pages::list_shown(&s, list, id);
                    self.change(|s| pages::set_list_shown(s, list, id, !on));
                }
            }
            Row::Quick(tiles, n) => {
                if let Some(id) = self.quick_id(tiles, n) {
                    let (bt, mobile) = {
                        let f = self.facts.borrow();
                        (f.bluetooth, f.mobile)
                    };
                    let on = crate::control::quick_shown(&s, id, bt, mobile);
                    self.change(|s| crate::control::set_quick_shown(s, id, !on, bt, mobile));
                }
            }
            Row::Key(_) => {
                self.note.take();
                self.recording.set(Some(i));
                keys::OPTIONS.record.store(true, Ordering::Relaxed);
            }
            Row::Text(key) | Row::Time(key) if self.focus.get() != Focus::Row(i) => {
                let mut field = self.field.borrow_mut();
                field.clear();
                field.insert(&pages::text(&s, key));
                self.focus.set(Focus::Row(i));
            }
            _ => {}
        }
        Ok(())
    }

    /// The part or quick button at this place of the order.
    fn quick_id(&self, tiles: bool, n: usize) -> Option<&'static str> {
        let mobile = self.facts.borrow().mobile;
        crate::control::quick_order(&self.settings.borrow(), tiles, mobile)
            .get(n)
            .copied()
    }

    fn quick_count(&self, tiles: bool) -> usize {
        let mobile = self.facts.borrow().mobile;
        crate::control::quick_order(&self.settings.borrow(), tiles, mobile).len()
    }

    /// Scrolls a row of the page into the middle third of the window.
    fn show_row(&self, i: usize) {
        let (w, h) = self.window.client_size();
        let view = self.view(self.window.ui().gfx(), w);
        if let Some(placed) = view.rows.iter().find(|p| p.item == i) {
            self.scroll.set((placed.card.y - (h - TOP) * 0.3).max(0.0));
            // it lights up for a moment, so it is seen at once on its page
            self.flashed.set(Some(i));
            self.window.timer(FLASH_TIMER, 1600);
        }
    }

    /// The row of the city of the weather is being typed in.
    fn city_row(&self) -> Option<usize> {
        let Focus::Row(i) = self.focus.get() else {
            return None;
        };
        matches!(
            self.item(i).map(|it| it.row),
            Some(Row::Text("WeatherCity"))
        )
        .then_some(i)
    }

    /// Typed in the city: places are looked for after a short pause.
    fn typed_city(&self) {
        if self.city_row().is_some() {
            self.window.timer(CITY_TIMER, 300);
        }
    }

    /// The places for the text of the city, on a thread of its own (the name goes to Open-Meteo, as the setting says).
    fn find_cities(&self) {
        if self.city_row().is_none() {
            return;
        }
        let text = self.field.borrow().text().trim().to_string();
        if text.chars().count() < 2 {
            return;
        }
        let (into, waker) = (self.cities.clone(), self.window.waker());
        std::thread::spawn(move || {
            let names = crate::weather::search(&text, 6)
                .into_iter()
                .map(|p| p.label)
                .collect();
            *into
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((text, names));
            waker.wake();
        });
    }

    /// The places came: a menu under the field, while the same text is still there.
    fn offer_cities(&self) -> Result<()> {
        let came = self
            .cities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let (Some((text, names)), Some(i)) = (came, self.city_row()) else {
            return Ok(());
        };
        if names.is_empty() || self.field.borrow().text().trim() != text {
            return Ok(());
        }
        let me = self.me.borrow().clone();
        let items = names
            .into_iter()
            .map(|name| {
                let me = me.clone();
                MenuItem::new('\u{E707}', name.clone(), move || {
                    if let Some(w) = me.upgrade() {
                        w.choose_city(&name);
                    }
                })
            })
            .collect();
        self.menu_under_as(i, |r| r, items, true)
    }

    /// The calendars of Outlook came: a menu with each of them shown or hidden.
    fn offer_calendars(&self) -> Result<()> {
        let came = self
            .calendars
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some((i, names)) = came else {
            return Ok(());
        };
        let Some(names) = names else {
            let items = vec![MenuItem::new(
                ' ',
                t("Outlook did not answer.").to_string(),
                || {},
            )];
            return self.menu_under(i, |r| r, items);
        };
        let hidden: Vec<String> = self
            .settings
            .borrow()
            .outlook_calendars_hidden
            .split('|')
            .filter(|n| !n.is_empty())
            .map(String::from)
            .collect();
        let me = self.me.borrow().clone();
        let items = names
            .into_iter()
            .map(|name| {
                let off = hidden.iter().any(|h| h.eq_ignore_ascii_case(&name));
                let me = me.clone();
                let glyph = if off { ' ' } else { '\u{E73E}' };
                MenuItem::new(glyph, name.clone(), move || {
                    if let Some(w) = me.upgrade() {
                        w.toggle_calendar(&name, !off);
                    }
                })
            })
            .collect();
        self.menu_under(i, |r| r, items)
    }

    /// Shows or hides a calendar of Outlook (the months read so far are read again).
    fn toggle_calendar(&self, name: &str, hide: bool) {
        let list = self.settings.borrow().outlook_calendars_hidden.clone();
        let mut list: Vec<String> = list
            .split('|')
            .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case(name))
            .map(String::from)
            .collect();
        if hide {
            list.push(name.to_string());
        }
        let value = serde_json::Value::String(list.join("|"));
        self.change(|s| {
            s.set("OutlookCalendarsHidden", &value);
        });
        let _ = self.redraw();
    }

    /// A place of the menu: it is the city.
    fn choose_city(&self, name: &str) {
        if self.city_row().is_some() {
            self.focus.set(Focus::Nothing);
            self.field.borrow_mut().clear();
        }
        let value = serde_json::Value::String(name.to_string());
        self.change(|s| {
            s.set("WeatherCity", &value);
        });
        let _ = self.redraw();
    }

    /// The text of a row is kept when the field is left.
    fn leave_field(&self) {
        self.menu.drop_suggestions();
        let Focus::Row(i) = self.focus.get() else {
            if self.focus.get() == Focus::Search {
                self.focus.set(Focus::Nothing);
            }
            return;
        };
        self.focus.set(Focus::Nothing);
        let text = self.field.borrow().text().trim().to_string();
        self.field.borrow_mut().clear();
        match self.item(i).map(|it| it.row) {
            Some(Row::Text(key)) => {
                let value = serde_json::Value::String(text);
                self.change(|s| {
                    s.set(key, &value);
                });
            }
            Some(Row::Time(key)) => {
                if let Some(time) = time_of(&text) {
                    let value = serde_json::Value::String(time);
                    self.change(|s| {
                        s.set(key, &value);
                    });
                }
            }
            _ => {}
        }
    }

    fn handle(&self, e: Event) -> Result<()> {
        match e {
            Event::Size | Event::Scale => self.resize()?,
            Event::Theme => {
                self.windows_light.set(system::theme::windows_light());
                self.redraw()?;
            }
            Event::Close => {
                self.stop_recording();
                self.leave_field();
                self.menu.hide();
                self.window.hide();
            }
            Event::Active(false) if self.recording.get().is_some() => {
                self.stop_recording();
                self.redraw()?;
            }
            // without the hook of the keys (the taskbar of Windows stays): the keys come to the window, not Win and Alt
            Event::Key(key, mods) if self.recording.get().is_some() => {
                let held = if mods.ctrl { keys::CTRL } else { 0 }
                    | if mods.shift { keys::SHIFT } else { 0 };
                if !matches!(key.0, 0x10..=0x12) {
                    self.recorded(held << 16 | u32::from(key.0))?;
                }
            }
            // a click on the suggestions: the place chosen there is kept, not the text typed
            Event::Active(false) if self.menu.suggestions_clicked() => {}
            Event::Active(false) => {
                if matches!(self.focus.get(), Focus::Row(_)) {
                    self.leave_field();
                    self.redraw()?;
                }
            }
            Event::Move(x, _) if self.dragged.get().is_some() => {
                if let Some((i, _)) = self.dragged.get()
                    && let Some(v) = self.slider_value(i, x)
                {
                    self.dragged.set(Some((i, v)));
                    self.redraw()?;
                }
            }
            Event::Move(x, y) => {
                let spot = self.under(x, y);
                if spot != self.hot.get() {
                    self.hot.set(spot);
                    self.redraw()?;
                }
            }
            Event::Leave => {
                if self.hot.take().is_some() {
                    self.redraw()?;
                }
            }
            Event::Down(Button::Left, x, y) => match self.under(x, y) {
                Some(spot) => self.click(spot, x)?,
                None => {
                    self.leave_field();
                    self.redraw()?;
                }
            },
            Event::Up(Button::Left, _, _) => {
                if let Some((i, v)) = self.dragged.take() {
                    self.window.release_capture();
                    if let Some(Row::Slider(key, ..)) = self.item(i).map(|it| it.row) {
                        self.set(key, v);
                    }
                    self.redraw()?;
                }
            }
            Event::Wheel(notches) => {
                let (w, h) = self.window.client_size();
                let view = self.view(self.window.ui().gfx(), w);
                let most = (view.height + 24.0 - (h - TOP)).max(0.0);
                let to = (self.scroll.get() - notches * 60.0).clamp(0.0, most);
                if to != self.scroll.get() {
                    self.scroll.set(to);
                    self.redraw()?;
                }
            }
            // the suggestions under the field take their keys
            Event::Key(key, _) if self.menu.key(key) => {}
            Event::Key(VK_ESCAPE, _) if matches!(self.focus.get(), Focus::Row(_)) => {
                // the text as it was
                self.focus.set(Focus::Nothing);
                self.field.borrow_mut().clear();
                self.redraw()?;
            }
            Event::Key(VK_RETURN, _) if matches!(self.focus.get(), Focus::Row(_)) => {
                self.leave_field();
                self.redraw()?;
            }
            Event::Key(VK_ESCAPE, _) if self.focus.get() == Focus::Search => {
                self.field.borrow_mut().clear();
                self.focus.set(Focus::Nothing);
                self.redraw()?;
            }
            Event::Key(key, mods) if self.focus.get() != Focus::Nothing => {
                let before = self.field.borrow().text().to_string();
                if self.field.borrow_mut().key(self.window.hwnd(), key, mods) {
                    // a moved caret or a selection is no new text: no search for places
                    if self.field.borrow().text() == before {
                        self.redraw()?;
                        return Ok(());
                    }
                    // the results of the search start at the top; a field of a row stays where it is
                    if self.focus.get() == Focus::Search {
                        self.scroll.set(0.0);
                    }
                    self.typed_city();
                    self.redraw()?;
                }
            }
            Event::Char(ch) if self.focus.get() != Focus::Nothing => {
                self.field.borrow_mut().insert(ch.encode_utf8(&mut [0; 4]));
                if self.focus.get() == Focus::Search {
                    self.scroll.set(0.0);
                }
                self.typed_city();
                self.redraw()?;
            }
            Event::Timer(FADE_TIMER) => self.redraw()?,
            Event::Timer(FLASH_TIMER) => {
                self.window.stop_timer(FLASH_TIMER);
                self.flashed.set(None);
                self.redraw()?;
            }
            Event::Timer(CITY_TIMER) => {
                self.window.stop_timer(CITY_TIMER);
                self.find_cities();
            }
            Event::Wake => {
                self.offer_cities()?;
                self.offer_calendars()?;
                // "Check for updates" moved on (from its thread); the installer runs: the dock ends
                let state = self
                    .update_check
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                if state == Check::Done {
                    ui::quit();
                }
                self.redraw()?;
            }
            _ => {}
        }
        Ok(())
    }

    /// A picture of a page, to look at without the window.
    #[cfg(test)]
    pub fn picture(
        &self,
        settings: &Settings,
        page: &str,
        query: &str,
        c: &Palette,
    ) -> Result<ui::Pixels> {
        *self.settings.borrow_mut() = settings.clone();
        *self.facts.borrow_mut() = Facts {
            monitors: vec![
                format!("{} (2560 × 1440)", t("Main monitor")),
                format!("{} (1920 × 1080)", logic::text::t1("Monitor {0}", 2)),
            ],
            battery: true,
            bluetooth: true,
            keyboards: true,
            tray_apps: [
                ("Steam", r"C:\Steam\steam.exe"),
                ("Teams", r"C:\Teams\ms-teams.exe"),
            ]
            .map(|(name, path)| (path.to_string(), name.to_string()))
            .to_vec(),
            rules: logic::zones::rules(&settings.app_rules)
                .into_iter()
                .map(|r| r.0)
                .collect(),
            spaces: vec!["Práce".into(), "Hry".into()],
            zone_names: zone_names(&settings.zone_custom),
            ..Facts::default()
        };
        self.rebuild();
        let n = self
            .pages
            .borrow()
            .iter()
            .position(|p| p.id == page)
            .unwrap_or(0);
        self.go_to(n);
        self.more_open.set(true);
        // "#Title": the page scrolled to that row
        if let Some(title) = query.strip_prefix('#') {
            let row = self.pages.borrow()[n]
                .items
                .iter()
                .position(|i| i.title == title);
            if let Some(row) = row {
                self.show_row(row);
            }
        } else if !query.is_empty() {
            self.field.borrow_mut().insert(query);
            self.focus.set(Focus::Search);
        }
        let (w, h) = (1035.0, 725.0);
        let gfx = self.window.ui().gfx();
        let pixels = gfx.off_screen(w, h, 1.0, back(c), |p| self.paint(p, w, h, c));
        self.field.borrow_mut().clear();
        self.focus.set(Focus::Nothing);
        pixels
    }
}

impl Handler for SettingsWindow {
    fn event(&self, e: Event) {
        if let Err(err) = self.handle(e) {
            crate::diag::error("settings", &err.to_string());
        }
    }
}

/// The background of the window, as Windows Settings without its Mica.
pub(crate) fn back(c: &Palette) -> Color {
    if c.light {
        Color(0xFFF3_F3F3)
    } else {
        Color(0xFF20_2020)
    }
}

fn search_box() -> Rect {
    Rect::new(16.0, 12.0, NAV - 32.0, BOX)
}

fn nav_row(n: usize) -> Rect {
    Rect::new(12.0, 60.0 + n as f32 * (NAV_ROW + 4.0), NAV - 24.0, NAV_ROW)
}

/// A button of the links, all of the same width.
fn link_place(r: Rect, k: usize) -> Rect {
    let n = pages::LINKS.len() as f32;
    let w = (r.w - (n - 1.0) * 8.0) / n;
    Rect::new(r.x + k as f32 * (w + 8.0), r.y, w, r.h)
}

/// The ten colours and the "Choose…" button.
const ACCENT_WIDTH: f32 = 10.0 * 26.0 + 9.0 * 6.0 + 12.0;

/// The places of the ten colours and of the button "Choose…" (the rest of the control).
fn accent_parts(r: Rect) -> [Rect; 11] {
    std::array::from_fn(|k| {
        if k < 10 {
            Rect::new(r.x + k as f32 * 32.0, r.y + (BOX - 26.0) / 2.0, 26.0, 26.0)
        } else {
            Rect::new(r.x + ACCENT_WIDTH, r.y, r.w - ACCENT_WIDTH, BOX)
        }
    })
}

/// "#RRGGBB" as a colour; grey when it is not one.
fn hex_color(hex: &str) -> Color {
    let rgb = hex
        .strip_prefix('#')
        .and_then(|h| u32::from_str_radix(h, 16).ok());
    Color(0xFF00_0000 | rgb.unwrap_or(0x80_8080) & 0xFF_FFFF)
}

/// The buttons of a row of buttons: a workspace or the own zone layouts.
fn buttons_of(row: &Row) -> &'static [&'static str] {
    match row {
        Row::OwnZones => &["New…", "Edit…", "Remove"],
        _ => &["Load", "Save", "Pin to taskbar", "Remove"],
    }
}

/// The names of the own zone layouts as chosen in the settings.
pub(crate) fn zone_names(custom: &str) -> Vec<String> {
    let own = logic::zones::own_layouts(custom);
    own.into_iter()
        .map(|(name, _)| {
            if name.is_empty() {
                t("Custom").to_string()
            } else {
                name
            }
        })
        .collect()
}

/// The buttons of a row side by side from the left of `r`.
fn space_parts(gfx: &ui::Gfx, r: Rect, names: &[&'static str]) -> Vec<Rect> {
    let mut x = r.x;
    names
        .iter()
        .map(|name| {
            let w = (gfx.measure(t(name), BODY) + 32.0).max(80.0);
            let b = Rect::new(x, r.y, w, BOX);
            x += w + 6.0;
            b
        })
        .collect()
}

/// The choice of a rule and its button "Remove".
fn rule_parts(gfx: &ui::Gfx, r: Rect) -> (Rect, Rect) {
    let remove = gfx.measure(t("Remove"), BODY) + 32.0;
    (
        Rect::new(r.x, r.y, r.w - remove - 6.0, BOX),
        Rect::new(r.x + r.w - remove, r.y, remove, BOX),
    )
}

/// The stored place of the rule of `exe`.
fn rule_place(s: &Settings, exe: &str) -> String {
    let rules = logic::zones::rules(&s.app_rules);
    let rule = rules.into_iter().find(|r| r.0.eq_ignore_ascii_case(exe));
    rule.map(|r| r.1).unwrap_or_default()
}

/// "Zone 2", "Maximized": the place of a rule as its choice shows it (a zone past the layout: its last zone).
fn rule_choice(s: &Settings, exe: Option<&String>) -> String {
    let Some(exe) = exe else {
        return String::new();
    };
    let place = rule_place(s, exe);
    let count = logic::zones::layout(s.zone_layout, &s.zone_custom).len();
    match place.parse::<usize>() {
        _ if place == logic::zones::MAXIMIZED => t("Maximized").into(),
        Ok(n) if n < count => logic::text::t1("Zone {0}", n + 1),
        _ => t("Maximized").into(),
    }
}

/// The button of the settings file at the bottom of the pages.
fn file_button(h: f32) -> Rect {
    Rect::new(16.0, h - 16.0 - 32.0, 44.0, 32.0)
}

/// The button back of a sub-page, before its title.
fn back_button() -> Rect {
    Rect::new(NAV + EDGE - 6.0, 22.0, 36.0, 32.0)
}

/// The switch and the arrows up and down (none in a list without an order) of an item of a list.
fn item_parts(r: Rect, arrows: bool) -> (Rect, Rect, Rect) {
    let switch = Rect::new(r.x, r.y + (BOX - 20.0) / 2.0, 40.0, 20.0);
    if !arrows {
        return (switch, Rect::default(), Rect::default());
    }
    let down = Rect::new(r.x + r.w - BOX, r.y, BOX, BOX);
    let up = Rect::new(down.x - BOX - 4.0, r.y, BOX, BOX);
    (switch, up, down)
}

/// The arrows up and down and the switch of a row of the control center.
fn quick_parts(r: Rect) -> (Rect, Rect, Rect) {
    let up = Rect::new(r.x, r.y, BOX, BOX);
    let down = Rect::new(r.x + BOX + 4.0, r.y, BOX, BOX);
    let switch = Rect::new(r.x + r.w - 40.0, r.y + (BOX - 20.0) / 2.0, 40.0, 20.0);
    (up, down, switch)
}

fn quick_name(id: &str) -> &'static str {
    crate::control::NAMES
        .iter()
        .find(|n| n.0 == id)
        .map_or("", |n| t(n.1))
}

/// The cross and the button of a shortcut.
fn key_parts(r: Rect) -> (Rect, Rect) {
    let clear = Rect::new(r.x, r.y, BOX, BOX);
    (clear, Rect::new(r.x + BOX + 6.0, r.y, r.w - BOX - 6.0, BOX))
}

/// The control of a row at the right of its card.
fn control_place(gfx: &ui::Gfx, row: &Row, card: Rect, s: &Settings) -> Rect {
    let right = card.x + card.w - 18.0;
    let middle = |w: f32, h: f32| Rect::new(right - w, card.y + (card.h - h) / 2.0, w, h);
    match row {
        Row::Toggle(_) => {
            let text = gfx.measure(t("On"), BODY).max(gfx.measure(t("Off"), BODY));
            middle(52.0 + text, BOX)
        }
        Row::Choice(_, options) => {
            let widest = options
                .iter()
                .map(|o| gfx.measure(o, BODY))
                .fold(0.0, f32::max);
            middle((widest + 56.0).max(220.0), BOX)
        }
        Row::Slider(..) => middle(298.0, BOX),
        Row::Text(_) => middle(260.0, BOX),
        Row::Time(_) => middle(120.0, BOX),
        Row::Side(_) => middle(176.0, BOX),
        Row::Key(id) => {
            let name = pages::shortcut(&s.hotkeys, id)
                .map_or_else(|| t("Not set").to_string(), combo_name);
            let key = (gfx.measure(&name, BODY) + 32.0).max(160.0);
            middle(BOX + 6.0 + key, BOX)
        }
        Row::Info(text) => middle(gfx.measure(text, BODY) + 2.0, 20.0),
        Row::Later => middle(gfx.measure(t("Not available yet"), BODY) + 2.0, 20.0),
        Row::Quick(..) => middle(124.0, BOX),
        Row::Nav(_) => middle(20.0, BOX),
        Row::Item(List::Places, ..) => middle(100.0, BOX),
        Row::Picture => {
            let text = gfx.measure(t("Choose…"), BODY);
            middle(38.0 + (text + 32.0).max(100.0), BOX)
        }
        Row::Links => Rect::new(
            card.x + 18.0,
            card.y + (card.h - BOX) / 2.0,
            card.w - 36.0,
            BOX,
        ),
        Row::Accent => middle(ACCENT_WIDTH + gfx.measure(t("Choose…"), BODY) + 44.0, BOX),
        Row::Tray(_) => {
            let text = gfx
                .measure(t("Shown"), BODY)
                .max(gfx.measure(t("Hidden"), BODY));
            middle(52.0 + text, BOX)
        }
        Row::Item(..) => middle(100.0 + 2.0 * BOX + 8.0, BOX),
        Row::AddRule => middle((gfx.measure(t("Add…"), BODY) + 32.0).max(100.0), BOX),
        Row::Calendars => middle((gfx.measure(t("Choose…"), BODY) + 32.0).max(100.0), BOX),
        Row::NewSpace => middle((gfx.measure(t("Save"), BODY) + 32.0).max(100.0), BOX),
        Row::Guide | Row::Launcher => middle((gfx.measure(t("Open"), BODY) + 32.0).max(100.0), BOX),
        Row::CheckUpdate => middle(420.0, BOX),
        Row::Space(_) | Row::OwnZones => {
            let parts = space_parts(gfx, Rect::default(), buttons_of(row));
            let w = parts.last().map_or(0.0, |b| b.x + b.w);
            middle(w, BOX)
        }
        Row::Rule(_) => {
            let remove = gfx.measure(t("Remove"), BODY) + 32.0;
            middle(160.0 + 6.0 + remove, BOX)
        }
        Row::Header | Row::Hint | Row::Gap => card,
    }
}

/// The width of the button of "Check for updates" (none while it works).
fn check_button(gfx: &ui::Gfx, label: &'static str) -> f32 {
    if label.is_empty() {
        0.0
    } else {
        (gfx.measure(t(label), BODY) + 32.0).max(100.0)
    }
}

/// "Win + Shift + S", as HeMiDock writes a shortcut.
fn combo_name((mods, key): (u32, u32)) -> String {
    use shell::keys::{ALT, CTRL, SHIFT, WIN};
    let mut parts: Vec<String> = [(WIN, "Win"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")]
        .into_iter()
        .filter(|(m, _)| mods & m != 0)
        .map(|(_, name)| name.to_string())
        .collect();
    parts.push(key_name(key));
    parts.join(" + ")
}

fn key_name(vk: u32) -> String {
    match vk {
        0x20 => t("Space").into(),
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).unwrap_or('?').to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => ui::key_name(vk),
    }
}

/// Keys that may be a shortcut on their own: they type nothing (F1 … F24, Pause, Scroll Lock, Print Screen, the menu
/// key, the media and launch keys).
fn alone(vk: u32) -> bool {
    matches!(vk, 0x70..=0x87 | 0x13 | 0x91 | 0x2C | 0x5D | 0xA6..=0xB7)
}

/// "7:5" or "07:05" as "07:05"; None when it is not a time.
fn time_of(text: &str) -> Option<String> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

/// The names of programs read from their files (once each: reading them is slow on a slow PC, also for the virus
/// scanner looking at each file), by the path.
static NAMES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(vec![]);

/// The programs of the icons once each, with their names, by the name.
fn tray_apps(paths: Vec<String>) -> Vec<(String, String)> {
    let known = |path: &str| {
        let names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        names
            .iter()
            .find(|n| n.0.eq_ignore_ascii_case(path))
            .map(|n| n.1.clone())
    };
    let mut apps: Vec<(String, String)> = vec![];
    for path in paths.into_iter().filter(|p| !p.is_empty()) {
        if apps.iter().any(|a| a.0.eq_ignore_ascii_case(&path)) {
            continue;
        }
        if let Some(name) = known(&path) {
            apps.push((path, name));
            continue;
        }
        // read without holding the list: the window may want it meanwhile
        let name = shell::programs::name(&path).filter(|n| !n.trim().is_empty());
        let stem = std::path::Path::new(&path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string());
        let name = name.or(stem).unwrap_or_else(|| path.clone());
        let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        if names.len() < 500 {
            names.push((path.clone(), name.clone()));
        }
        apps.push((path, name));
    }
    apps.sort_by_key(|a| a.1.to_lowercase());
    apps
}

/// What the PC has, for the rows only for it: slow to ask (the radios of Windows, Outlook, the graphics card), so it
/// is asked on a thread of its own after the start and again after each opening, and the window takes the last answer.
#[derive(Clone, Copy)]
struct Hardware {
    battery: bool,
    bluetooth: bool,
    keyboards: bool,
    outlook: bool,
    legacy_gpu: bool,
    mobile: bool,
}

static HARDWARE: std::sync::Mutex<Option<Hardware>> = std::sync::Mutex::new(None);
static ASKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn ask_hardware() -> Hardware {
    let time = |what: &str, f: &dyn Fn() -> bool| crate::diag::timed("settings", what, 20, f);
    use system::radios::{Kind, state};
    Hardware {
        battery: time("battery", &system::has_battery),
        bluetooth: time("bluetooth", &|| state(Kind::Bluetooth).is_some()),
        keyboards: time("keyboards", &|| system::keyboard::all().len() > 1),
        outlook: time("outlook", &system::outlook::available),
        legacy_gpu: time("gpu", &system::quick::legacy_gpu),
        mobile: time("mobile", &|| state(Kind::Mobile).is_some()),
    }
}

/// Asks what the PC has on a thread of its own (once at a time), and reads the names of the programs at `paths`; the
/// settings take them at their next opening.
pub fn ask_hardware_later(paths: Vec<String>) {
    if ASKING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let started = std::thread::Builder::new()
        .name("hardware".into())
        .spawn(|| {
            use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
            // SAFETY: COM of this thread, for the radios.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let h = ask_hardware();
            *HARDWARE.lock().unwrap_or_else(|e| e.into_inner()) = Some(h);
            crate::diag::timed("settings", "names of tray apps", 20, || tray_apps(paths));
            ASKING.store(false, std::sync::atomic::Ordering::Release);
        });
    if started.is_err() {
        ASKING.store(false, std::sync::atomic::Ordering::Release);
    }
}

fn facts(paths: &[String]) -> Facts {
    let monitors = ui::monitor_sizes().into_iter().enumerate();
    let name = |n: usize| match n {
        0 => t("Main monitor").to_string(),
        n => logic::text::t1("Monitor {0}", n + 1),
    };
    // the last answer, asked again for the next time; asked here only before the first answer came
    let known = *HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
    let h = match known {
        Some(h) => {
            ask_hardware_later(paths.to_vec());
            h
        }
        None => ask_hardware(),
    };
    Facts {
        monitors: monitors
            .map(|(n, (w, h))| format!("{} ({w} × {h})", name(n)))
            .collect(),
        battery: h.battery,
        bluetooth: h.bluetooth,
        keyboards: h.keyboards,
        weather: crate::weather::tip(),
        outlook: h.outlook,
        launcher: shell::launcher::exe().is_some(),
        installed: crate::updater::installed_for().is_some(),
        legacy_gpu: h.legacy_gpu,
        mobile: h.mobile,
        tray_apps: vec![],
        rules: vec![],
        spaces: vec![],
        zone_names: vec![],
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn times() {
        assert_eq!(super::time_of("7:5").as_deref(), Some("07:05"));
        assert_eq!(super::time_of("24:00"), None);
        assert_eq!(super::time_of("x"), None);
    }

    #[test]
    fn names_of_shortcuts() {
        assert_eq!(super::combo_name((8 | 4, 0x53)), "Win + Shift + S");
        assert_eq!(super::combo_name((2, 0x71)), "Ctrl + F2");
    }
}
