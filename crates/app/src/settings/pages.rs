//! The pages of the settings as data, in the order and with the texts of HeMiDock (Settings/SettingsPages.cs): each row
//! says which key of `settings.json` it changes and when it is shown.

use crate::items;
use config::Settings;
use logic::text::t;

/// What the PC has; some rows are only for it.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// "Main monitor (2560 × 1440)", "Monitor 2 (…)".
    pub monitors: Vec<String>,
    pub battery: bool,
    pub bluetooth: bool,
    /// More than one keyboard layout.
    pub keyboards: bool,
    pub outlook: bool,
    pub launcher: bool,
    /// Installed by its installer: it can update itself (the production build).
    pub installed: bool,
    pub legacy_gpu: bool,
    /// A modem for mobile data.
    pub mobile: bool,
    /// The apps with icons in the notification area now: program and name, by the name.
    pub tray_apps: Vec<(String, String)>,
    /// The programs with a rule where their windows open (`AppRules`), in its order.
    pub rules: Vec<String>,
    /// The names of the saved workspaces.
    pub spaces: Vec<String>,
    /// The names of the own zone layouts ("Custom" for one without a name), after the ready-made ones.
    pub zone_names: Vec<String>,
    /// The weather now, as the tooltip of its sign says it ("Praha: 4 °C, cloudy"); empty before it came.
    pub weather: String,
}

pub type When = fn(&Settings, &Facts) -> bool;

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Header,
    Hint,
    Toggle(&'static str),
    Choice(&'static str, Vec<String>),
    /// Key, lowest, highest, step, decimals shown, unit.
    Slider(&'static str, f64, f64, f64, usize, &'static str),
    Text(&'static str),
    /// A time "HH:mm".
    Time(&'static str),
    /// Two buttons Left and Right for a switch.
    Side(&'static str),
    /// A keyboard shortcut of `shell::keys::ACTIONS`.
    Key(&'static str),
    /// A text without a setting (the version).
    Info(String),
    /// A part of the page the Rust version does not have yet: only its title.
    Later,
    /// The part (false) or quick button at this place of the control center: arrows and a switch.
    Quick(bool, usize),
    /// Opens the sub-page with this id.
    Nav(&'static str),
    /// The item at this place (group, place in it) of a list: a switch, arrows when it has an order.
    Item(List, usize, usize),
    /// Room between the groups of a list.
    Gap,
    /// The app of `Facts::tray_apps` at this place: shown or hidden for good.
    Tray(usize),
    /// The own accent colour: ten colours and one of Windows' colour dialog.
    Accent,
    /// The buttons of `LINKS` side by side.
    Links,
    /// The own picture of the Start button: a preview and "Choose…".
    Picture,
    /// "Add…": a rule for one of the open apps.
    AddRule,
    /// The rule of `Facts::rules` at this place: its zone or maximized, and "Remove".
    Rule(usize),
    /// "Save…": the open apps as a new workspace.
    NewSpace,
    /// New, Edit and Remove of the own zone layouts.
    OwnZones,
    /// The workspace of `Facts::spaces` at this place: Load, Save, Remove.
    Space(usize),
    /// "Choose…": the calendars of Outlook shown in the calendar.
    Calendars,
    /// "Open": the setup guide.
    Guide,
    /// "Open": HeMi Launcher, which keeps the HeMi apps up to date.
    Launcher,
    /// "Check now" with what it found ("HeMiDock 2.0.1 is available.") and then "Install" or "Download".
    CheckUpdate,
}

/// The pages of HeMiDock on GitHub and the licenses (`LICENSES`: the notices of the components).
pub const LINKS: [(&str, &str); 4] = [
    ("GitHub", "https://github.com/Hemal1k/HeMiDock"),
    ("What's new", "https://github.com/Hemal1k/HeMiDock/releases"),
    (
        "Report a problem",
        "https://github.com/Hemal1k/HeMiDock/issues",
    ),
    ("Licenses", LICENSES),
];

/// Not an address: the button opens `ThirdPartyNotices.txt`.
pub const LICENSES: &str = "licenses";

/// The notices of the components (written by `notices.ps1`), also inside the exe.
const NOTICES: &str = include_str!("../../../../assets/ThirdPartyNotices.txt");

/// `Assets\ThirdPartyNotices.txt` beside the exe; without it (a build not installed) a copy of the
/// one in the exe in the temporary folder.
pub fn open_licenses() {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|e| Some(e.parent()?.join("Assets").join("ThirdPartyNotices.txt")))
        .filter(|f| f.exists());
    let file = beside.or_else(|| {
        let f = std::env::temp_dir().join("HeMiDock-ThirdPartyNotices.txt");
        std::fs::write(&f, NOTICES).ok().map(|()| f)
    });
    if let Some(f) = file {
        shell::programs::open(&f.to_string_lossy(), "", false);
    }
}

/// The colours offered for the accent, as in HeMiDock.
pub const ACCENTS: [&str; 10] = [
    "#0078D4", "#5B5FC7", "#8764B8", "#C239B3", "#D13438", "#F7630C", "#F7B500", "#107C10",
    "#00B294", "#69797E",
];

/// The icons of the program are not hidden for good (the paths are compared without case, as Windows does).
pub fn tray_shown(s: &Settings, path: &str) -> bool {
    !items::split(&s.tray_hidden)
        .iter()
        .any(|h| h.eq_ignore_ascii_case(path))
}

pub fn set_tray_shown(s: &mut Settings, path: &str, shown: bool) {
    let mut hidden: Vec<&str> = items::split(&s.tray_hidden)
        .into_iter()
        .filter(|h| !h.eq_ignore_ascii_case(path))
        .collect();
    if !shown {
        hidden.push(path);
    }
    s.tray_hidden = hidden.join("|");
}

/// The lists of items of the sub-pages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum List {
    /// The menu of the Start button without the power items.
    Menu,
    /// The power items of Start and of the menu of the Start button.
    Power,
    /// The side column of the two-column Start.
    Places,
}

/// The id of the item at this place of a list, in the order of the settings.
pub fn list_id(s: &Settings, list: List, group: usize, n: usize) -> Option<&'static str> {
    list_groups(s, list).get(group)?.get(n).copied()
}

pub fn list_groups(s: &Settings, list: List) -> Vec<Vec<&'static str>> {
    match list {
        List::Menu => items::ordered(&items::MENU, &s.power_menu_order),
        List::Power => items::ordered(&crate::start::POWER_ITEMS, &s.start_power_order),
        List::Places => crate::start::place_ids(),
    }
}

fn hidden_list(s: &mut Settings, list: List) -> &mut String {
    match list {
        List::Menu => &mut s.power_menu_hidden,
        List::Power => &mut s.start_power_hidden,
        List::Places => &mut s.classic_places_hidden,
    }
}

pub fn list_shown(s: &Settings, list: List, id: &str) -> bool {
    let mut s = s.clone();
    !items::split(hidden_list(&mut s, list)).contains(&id)
}

pub fn set_list_shown(s: &mut Settings, list: List, id: &str, shown: bool) {
    let hidden = hidden_list(s, list);
    *hidden = items::with_shown(hidden, id, shown);
}

/// One place up (-1) or down (+1) inside its group; the side column has no order here (it is set with the mouse).
pub fn move_in_list(s: &mut Settings, list: List, id: &str, delta: isize) {
    match list {
        List::Menu => {
            s.power_menu_order = items::moved(&items::MENU, &s.power_menu_order, id, delta)
        }
        List::Power => {
            let groups = crate::start::POWER_ITEMS;
            s.start_power_order = items::moved(&groups, &s.start_power_order, id, delta);
        }
        List::Places => {}
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    /// The title; the text of a header or a hint.
    pub title: &'static str,
    /// Not shown under the title (the user wants only titles), the search finds it.
    pub note: Option<&'static str>,
    pub row: Row,
    pub when: Option<When>,
    /// At the bottom of its page under "More options".
    pub more: bool,
}

impl Item {
    fn when(&mut self, when: When) {
        self.when = Some(when);
    }

    pub fn shown(&self, s: &Settings, f: &Facts) -> bool {
        self.when.is_none_or(|w| w(s, f))
    }
}

pub struct Page {
    pub id: &'static str,
    /// The page a sub-page belongs to (not in the list on the left).
    pub parent: Option<&'static str>,
    pub title: &'static str,
    pub glyph: char,
    pub items: Vec<Item>,
}

/// The fine tuning, under "More options".
const MORE: [&str; 30] = [
    "Corner radius",
    "Shadow",
    "Width of the magnification under the mouse",
    "Magnify only inside the dock",
    "Padding at the ends",
    "Icon spacing",
    "App icon size",
    "Size of the Start, Search and Task view icons",
    "Divide the parts of the dock",
    "Click and launch animation",
    "Animation speed",
    "Transparency intensity",
    "In low battery mode",
    "Hide after",
    "Only when a window covers it",
    "Font size",
    "Arrangement",
    "Custom format",
    "Week numbers",
    "First day of the week",
    "Caps Lock",
    "Num Lock",
    "Status indicators",
    "Removable drives",
    "Win + number",
    "Length of the dock",
    "Widening spreads the icons",
    "Distance from the screen edge",
    "Icon size in the Start menu",
    "Notification position",
];

type Shortcut = (
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
);

/// The shortcuts: id, name, description, page.
pub const KEYS: [Shortcut; 15] = [
    ("start", "Open Start", None, "start"),
    (
        "spotlight",
        "Quick search",
        Some("A search box in the middle of the screen"),
        "start",
    ),
    ("powermenu", "Start button menu", None, "start"),
    (
        "autohide",
        "Automatically hide the dock",
        Some("On / off"),
        "dock",
    ),
    (
        "desktop",
        "Show desktop",
        Some("Hides all windows; again brings them back"),
        "dock",
    ),
    ("control", "Control center", None, "quick"),
    ("mute", "Mute sound", None, "quick"),
    ("calendar", "Notifications and calendar", None, "clock"),
    ("dnd", "Do not disturb", Some("On / off"), "clock"),
    ("zones", "Window zones", Some("On / off"), "windows"),
    (
        "zonelayout",
        "Switch the zone layout",
        Some("To the next one; its name and zones are shown for a moment"),
        "windows",
    ),
    (
        "ontop",
        "Always on top",
        Some("The active window stays above the others"),
        "windows",
    ),
    ("wsave", "Save a workspace", None, "windows"),
    ("wopen", "Open a workspace", None, "windows"),
    ("settings", "App settings", None, "general"),
];

pub fn top_bar_on(s: &Settings) -> bool {
    s.top_bar && s.dock_position != 3
}

pub fn vertical(s: &Settings) -> bool {
    matches!(s.dock_position, 1 | 2)
}

fn highlight_only(s: &Settings) -> bool {
    s.hover_effect == 1 || (s.dock_full != 0 && !vertical(s))
}

/// Lighter drawing now: on by the user, or an old driver (the battery is left out: the page does not change by it).
fn lighter(s: &Settings, f: &Facts) -> bool {
    s.low_graphics_on || f.legacy_gpu
}

fn options(list: &[&'static str]) -> Vec<String> {
    list.iter().map(|o| t(o).to_string()).collect()
}

/// The rows of one page, written one after another.
struct Rows(Vec<Item>);

impl Rows {
    fn add(&mut self, title: &'static str, note: Option<&'static str>, row: Row) -> &mut Item {
        self.0.push(Item {
            title,
            note,
            row,
            when: None,
            more: MORE.contains(&title),
        });
        let last = self.0.len() - 1;
        &mut self.0[last]
    }
    fn header(&mut self, title: &'static str) {
        self.add(title, None, Row::Header);
    }
    fn hint(&mut self, text: &'static str) -> &mut Item {
        self.add(text, None, Row::Hint)
    }
    fn toggle(
        &mut self,
        title: &'static str,
        note: Option<&'static str>,
        key: &'static str,
    ) -> &mut Item {
        self.add(title, note, Row::Toggle(key))
    }
    fn choice(
        &mut self,
        title: &'static str,
        key: &'static str,
        list: &[&'static str],
    ) -> &mut Item {
        self.add(title, None, Row::Choice(key, options(list)))
    }
    fn slider(
        &mut self,
        title: &'static str,
        key: &'static str,
        range: [f64; 3],
        unit: &'static str,
    ) -> &mut Item {
        let [low, high, step] = range;
        let decimals = if step >= 1.0 {
            0
        } else if step >= 0.1 {
            1
        } else {
            2
        };
        self.add(
            title,
            None,
            Row::Slider(key, low, high, step, decimals, unit),
        )
    }
    fn later(&mut self, title: &'static str) -> &mut Item {
        self.add(title, None, Row::Later)
    }
    fn shortcuts(&mut self, group: &str) {
        for (id, name, note, _) in KEYS.iter().filter(|k| k.3 == group) {
            self.add(name, *note, Row::Key(id));
        }
    }
    fn keys(&mut self, group: &str) {
        self.header("Keyboard shortcuts");
        self.shortcuts(group);
    }
    fn start_keys(&mut self) {
        let on: When = |s, _| s.replace_start_menu;
        self.toggle("Win", Some("Opens Start"), "KeyStart").when(on);
        self.toggle("Win + S", Some("Opens Start with the search"), "KeySearch")
            .when(on);
        self.toggle("Win + X", Some("Menu of the Start button"), "KeyPowerMenu")
            .when(on);
    }
}

fn page(id: &'static str, title: &'static str, glyph: char, build: impl FnOnce(&mut Rows)) -> Page {
    let mut rows = Rows(vec![]);
    build(&mut rows);
    Page {
        id,
        parent: None,
        title,
        glyph,
        items: rows.0,
    }
}

/// A page opened from a row of another one.
fn sub(
    id: &'static str,
    parent: &'static str,
    title: &'static str,
    build: impl FnOnce(&mut Rows),
) -> Page {
    Page {
        parent: Some(parent),
        ..page(id, title, '\u{E713}', build)
    }
}

/// The items of a list from this group on, a gap before each group; the title is the default id (for the search).
fn list_rows(r: &mut Rows, list: List, groups: &[&[&'static str]], first: usize) {
    for (g, group) in groups.iter().enumerate() {
        r.add("", None, Row::Gap);
        for (n, id) in group.iter().enumerate() {
            r.add(id, None, Row::Item(list, first + g, n));
        }
    }
}

fn menu_page(r: &mut Rows) {
    r.hint("Right-click Start or press Win+X. The items of \"Shut down or sign out\" are the same as those of the power button of Start. The arrows change the order in the menu.");
    // in the order of the menu: the tools, the power items, Desktop
    list_rows(r, List::Menu, &items::MENU[..2], 0);
    list_rows(r, List::Power, &crate::start::POWER_ITEMS, 0);
    list_rows(r, List::Menu, &items::MENU[2..], 2);
}

fn side_page(r: &mut Rows) {
    r.hint("Folders and links");
    let ids = crate::start::place_ids();
    let groups: Vec<&[&'static str]> = ids.iter().map(Vec::as_slice).collect();
    list_rows(r, List::Places, &groups, 0);
}

fn icons_page(r: &mut Rows, f: &Facts) {
    r.hint("Apps that show an icon in the notification area now. Turned off, the app has no icon there at all (not under the arrow either).");
    if f.tray_apps.is_empty() {
        r.hint("No app shows an icon there now.");
    }
    r.add("", None, Row::Gap);
    for n in 0..f.tray_apps.len() {
        r.add("", None, Row::Tray(n));
    }
}

fn power_page(r: &mut Rows) {
    r.hint("Shut down, restart, lock…");
    list_rows(r, List::Power, &crate::start::POWER_ITEMS, 0);
}

fn general(r: &mut Rows, f: &Facts) {
    r.add("Setup guide", None, Row::Guide);
    r.choice("Language", "Language", &["Automatic", "English", "Čeština"]);
    // the start at sign-in is the one of HeMiDock: only the production build changes it
    if logic::brand::PRODUCTION {
        let note = "Also turns off the delay of Windows for the apps started at sign-in";
        r.toggle("Start at sign-in", Some(note), "StartAtSignIn");
    } else {
        r.later("Start at sign-in");
    }
    r.toggle(
        "Turn off the highlight of windows and the dock",
        None,
        "NoOutline",
    );
    let edit = "Move the parts of the dock and the top bar with the mouse and change their size, rename apps in Start and change their icons";
    r.toggle("Advanced editing", Some(edit), "DockEditMode");
    let saving = if f.battery {
        "In energy saver mode or with a low battery"
    } else {
        "In energy saver mode"
    };
    let note = Some("Solid panels without shadows, frosted glass and animations");
    let choice = Row::Choice("LowGraphicsChoice", options(&["Off", "On", saving]));
    r.add("Lighter drawing", note, choice);
    r.hint("Turned on automatically: this PC's graphics card probably can't render transparency.")
        .when(|_, f| f.legacy_gpu);
    let places = [
        "Automatic",
        "At the clock",
        "Top right",
        "Top left",
        "Bottom right",
        "Bottom left",
    ];
    r.choice("Notification position", "ToastPosition", &places)
        .note = Some("At the clock, top right with the top bar");
    r.header("Updates");
    if !logic::brand::PRODUCTION {
        // the test version never updates itself
        r.later(if f.launcher {
            "Updates by HeMi Launcher"
        } else {
            "Check for updates"
        });
    } else if f.launcher {
        // HeMi Launcher keeps the HeMi apps up to date: no own checks here
        r.add("Updates by HeMi Launcher", None, Row::Launcher);
    } else {
        r.toggle("Check for updates automatically", None, "CheckUpdates");
        let every = [
            "Every hour",
            "Every 3 hours",
            "Every 6 hours",
            "Every 12 hours",
            "Once a day",
        ];
        r.choice("How often to check", "UpdateInterval", &every)
            .when(|s, _| s.check_updates);
        let quietly = "In the background, without the window of the installer – the dock starts again by itself";
        r.toggle(
            "Install updates automatically",
            Some(quietly),
            "InstallUpdates",
        )
        .when(|s, f| s.check_updates && f.installed);
        r.add("Check for updates", None, Row::CheckUpdate);
    }
    r.header("Colors and effects");
    r.choice("App theme", "ThemeMode", &["Automatic", "Light", "Dark"]);
    let os = ["Light", "Dark", "Sunrise and sunset", "Custom interval"];
    r.choice("Windows theme", "OsTheme", &os);
    r.add("Light from", None, Row::Time("OsThemeLightAt"))
        .when(|s, _| s.os_theme_schedule == 2);
    r.add("Dark from", None, Row::Time("OsThemeDarkAt"))
        .when(|s, _| s.os_theme_schedule == 2);
    r.choice("Color palette", "AccentMode", &["Automatic", "Custom"]);
    r.add("Color", None, Row::Accent)
        .when(|s, _| s.accent_mode == 1);
    r.choice("Transparency", "GlassMode", &["Automatic", "On", "Off"])
        .when(|s, f| !lighter(s, f));
    r.slider(
        "Transparency intensity",
        "Transparency",
        [0.0, 90.0, 1.0],
        " %",
    )
    .when(|s, f| s.glass_mode != 2 && !lighter(s, f));
    let speeds = ["Slow", "Normal", "Fast", "Off"];
    r.choice("Animation speed", "AnimationSpeed", &speeds)
        .when(|s, f| !lighter(s, f));
    r.keys("general");
}

fn windows(r: &mut Rows, f: &Facts) {
    let on: When = |s, _| s.zones_on;
    r.header("Zones");
    let note = Some("Drag a window with the chosen key held and drop it into a part of the screen");
    r.toggle("Window zones", note, "ZonesOn");
    r.choice(
        "Key for dragging into zones",
        "ZoneKey",
        &["Shift", "Ctrl", "Alt"],
    )
    .when(on);
    let mut layouts = options(&logic::zones::NAMES);
    layouts.extend(f.zone_names.iter().cloned());
    r.add(
        "Zone layout",
        None,
        Row::Choice("ZoneLayoutChoice", layouts),
    )
    .when(on);
    let note = Some("Edit and Remove change the layout chosen above");
    r.add("Custom zone layouts", note, Row::OwnZones).when(on);
    r.header("List of workspaces");
    r.add("Save the open apps and their places", None, Row::NewSpace);
    for n in 0..f.spaces.len() {
        r.add("", None, Row::Space(n));
    }
    r.header("Rules for apps");
    r.add("Where the windows of an app open", None, Row::AddRule);
    for n in 0..f.rules.len() {
        r.add("", None, Row::Rule(n));
    }
    r.keys("windows");
}

fn search_page(r: &mut Rows) {
    r.header("Search results");
    r.toggle("Apps", None, "SearchApps");
    let rates = Some("Exchange rates from the European Central Bank");
    r.toggle("Unit and currency conversion", rates, "SearchConversions");
    r.toggle("Windows settings and tools", None, "SearchWindowsSettings");
    r.toggle("App settings", None, "SearchDockSettings");
    let index = Some("From the Windows search index");
    r.toggle("Files and folders", index, "SearchFiles");
    let note = Some("Texts copied since the app started; kept only in memory");
    r.toggle("Clipboard history", note, "SearchClipboard");
}

fn dock(r: &mut Rows, f: &Facts) {
    let free: When = |s, _| vertical(s) || s.dock_full == 0;
    r.header("Placement");
    if f.monitors.len() > 1 {
        r.toggle("On all monitors", None, "DockAllMonitors");
        let monitors = Row::Choice("DockMonitor", f.monitors.clone());
        r.add("Monitor", None, monitors)
            .when(|s, _| !s.dock_all_monitors);
        let mut list = options(&["On the main dock", "On all monitors"]);
        list.extend(f.monitors.iter().cloned());
        let note = Some("On which monitor; another monitor gets a dock of its own for them");
        r.add(
            "Status icons and clock",
            note,
            Row::Choice("StatusMonitor", list),
        )
        .when(|s, _| !top_bar_on(s));
    }
    let sides = ["Bottom", "Left", "Right", "Top"];
    r.choice("Position on screen", "DockPosition", &sides).note =
        Some("At the top only without the top bar");
    let widths = [
        "Automatic, dock mode",
        "Full width, icons on the left",
        "Full width, icons in the middle",
    ];
    r.choice("Dock width", "DockFull", &widths)
        .when(|s, _| !vertical(s));
    r.slider(
        "Distance from the screen edge",
        "BottomMargin",
        [0.0, 60.0, 1.0],
        " px",
    )
    .when(free);
    r.slider(
        "Length of the dock",
        "DockMinLength",
        [0.0, 3000.0, 10.0],
        " px",
    )
    .when(free);
    let note = "Dragging the ends of the dock in Advanced editing changes the spacing of the icons instead of adding free room";
    r.toggle(
        "Widening spreads the icons",
        Some(note),
        "WidenSpreadsIcons",
    )
    .when(free);
    r.toggle("Automatically hide the dock", None, "AutoHide");
    r.toggle("Only when a window covers it", None, "AutoHideDodge")
        .when(|s, _| s.auto_hide);
    r.slider("Hide after", "AutoHideDelay", [0.2, 3.0, 0.1], " s")
        .when(|s, _| s.auto_hide);

    r.header("Size");
    r.slider("Dock size", "IconSize", [24.0, 96.0, 1.0], " px")
        .note = Some("Size of the dock with its icons");
    r.slider("App icon size", "IconScale", [50.0, 150.0, 1.0], " %");
    let system = "Size of the Start, Search and Task view icons";
    r.slider(system, "SysIconScale", [50.0, 150.0, 1.0], " %");
    r.slider("Icon spacing", "IconSpacing", [0.0, 40.0, 1.0], " px");
    r.slider("Padding at the ends", "EndPadding", [0.0, 32.0, 1.0], " px");

    r.header("Look of the dock");
    r.slider("Corner radius", "Rounding", [0.0, 40.0, 1.0], " px")
        .when(free);
    // "Shadow": the shadow of Windows under the dock, on or off
    r.toggle("Shadow", None, "DockShadowOn");
    let hover = ["Magnification", "Highlight", "Magnification and highlight"];
    r.choice("Animation under the mouse", "HoverEffect", &hover)
        .when(free);
    r.slider("Magnification", "Magnification", [1.0, 2.0, 0.05], "×")
        .when(|s, _| !highlight_only(s));
    let spread = "Width of the magnification under the mouse";
    r.slider(spread, "MagnificationSpread", [1.5, 6.0, 0.5], "")
        .when(|s, _| !highlight_only(s) && s.magnification > 1.001 && !s.magnify_inside);
    r.toggle("Magnify only inside the dock", None, "MagnifyInside")
        .when(|s, _| !highlight_only(s) && s.magnification > 1.001);
    r.toggle("Click and launch animation", None, "LaunchAnimation");

    r.header("Items on the dock");
    r.toggle("Start button", None, "ShowStartButton");
    let looks = [
        "Default",
        "Default, monochrome",
        "App grid",
        "App grid, monochrome",
        "Custom image",
    ];
    r.choice("Start button look", "StartIconLook", &looks)
        .when(|s, _| s.show_start_button);
    r.add("Custom image", None, Row::Picture)
        .when(|s, _| s.show_start_button && s.start_icon_look == 4);
    let menu = Row::Nav("menu");
    r.add(
        "Start button menu",
        Some("Right-click Start or press Win+X"),
        menu,
    )
    .when(|s, _| !top_bar_on(s));
    r.toggle("Search button", None, "ShowSearchButtons");
    r.toggle("Task view button", None, "ShowTaskViewButton");
    r.toggle("Recycle Bin", None, "ShowRecycleBin");
    r.toggle("Downloads", None, "ShowDownloads");
    r.choice(
        "Place of these buttons",
        "SysIconsPlace",
        &["Dock", "Top bar"],
    )
    .when(|s, _| top_bar_on(s));
    r.toggle("Virtual desktops", None, "ShowDesktops");
    let end = Some("At the end of the dock, or of the top bar");
    r.toggle("Show desktop button", end, "ShowDesktopButton");
    r.toggle("Divide the parts of the dock", None, "ShowSeparators");
    r.toggle("Running indicator", None, "ShowRunningIndicator");
    r.toggle("App names", None, "ShowAppNames");

    r.header("Behavior");
    r.toggle("Window previews", None, "ShowPreviews");
    r.keys("dock");
    let numbers = Some("Win+1 … 9 open the apps of the dock");
    r.toggle("Win + number", numbers, "AppShortcuts");
}

fn top_bar(r: &mut Rows) {
    let on: When = |s, _| top_bar_on(s);
    r.toggle("Top bar", None, "TopBar");
    r.choice(
        "Clock",
        "TopBarClockPos",
        &["Left", "In the middle", "Right"],
    )
    .when(on);
    r.toggle("Name of the active app", None, "TopBarAppName")
        .when(on);
    r.toggle("System menu", None, "TopBarSystemMenu").when(on);
    r.toggle("System menu instead of Start", None, "TopBarSystemStart")
        .when(|s, _| top_bar_on(s) && s.top_bar_system_menu);
    let menu = Row::Nav("menu");
    r.add(
        "Start button menu",
        Some("Right-click Start or press Win+X"),
        menu,
    )
    .when(on);
    r.slider("Height", "TopBarHeight", [24.0, 44.0, 1.0], " px")
        .when(on);
    r.toggle("Automatically hide the top bar", None, "TopBarAutoHide")
        .when(on);
    r.hint("Double-click an empty area: maximize the window. Mouse wheel: volume control.")
        .when(on);
}

fn start(r: &mut Rows) {
    let on: When = |s, _| s.replace_start_menu;
    r.toggle("Start menu", None, "ReplaceStartMenu");
    let looks = ["Modern", "Two columns", "Full screen"];
    r.choice("Look", "StartLayout", &looks).when(on);
    // options of one look only while that look is chosen
    let side = Row::Side("ClassicSideLeft");
    r.add("Side column with the user and places", None, side)
        .when(|s, _| s.replace_start_menu && s.start_layout == 1);
    r.choice(
        "Search box position",
        "StartSearchPosition",
        &["Top", "Bottom"],
    )
    .when(|s, _| s.replace_start_menu && s.start_layout == 1);
    r.toggle("Recent files", None, "StartShowRecent")
        .when(|s, _| s.replace_start_menu && s.start_layout <= 1);
    r.toggle("All apps as a grid", None, "StartAppsGrid")
        .when(|s, _| s.replace_start_menu && s.start_layout == 0);
    r.toggle("User", None, "StartShowUser").when(on);
    r.toggle("Power button", None, "StartShowPower").when(on);
    r.header("Size");
    r.slider("Width", "StartWidth", [460.0, 960.0, 10.0], " px")
        .when(|s, _| s.replace_start_menu && s.start_layout == 0);
    r.slider("Height", "StartHeight", [440.0, 960.0, 10.0], " px")
        .when(|s, _| s.replace_start_menu && s.start_layout <= 1);
    let icons = "Icon size in the Start menu";
    r.slider(icons, "StartIconSize", [24.0, 56.0, 1.0], " px")
        .when(on);
    let side = Row::Nav("side");
    r.add("Start menu side column", Some("Folders and links"), side)
        .when(|s, _| s.replace_start_menu && s.start_layout == 1);
    let power = Row::Nav("power");
    let note = "Shut down, restart, lock… – in Start and in the Start button menu";
    r.add("Items of the power button", Some(note), power);
    r.keys("start");
    r.start_keys();
}

fn status(r: &mut Rows, f: &Facts) {
    r.slider(
        "Icon size",
        "StatusAndTrayIconSize",
        [12.0, 28.0, 1.0],
        " px",
    );
    r.header("System tray");
    r.toggle("System tray icons", None, "ShowTrayArea");
    let icons = Row::Nav("icons");
    r.add("Choice of icons", Some("Apps that can show an icon"), icons)
        .when(|s, _| s.show_tray_area);
    r.hint("Drag an icon onto the arrow or back to hide or show it (or Ctrl + click).");
    r.header("Status icons");
    r.hint("A click on them opens the control center.");
    let orange = Some("Orange icon while an app uses it");
    r.toggle("Microphone in use", orange, "ShowPrivacy");
    r.toggle("Camera in use", orange, "ShowCameraUse");
    r.toggle("Location in use", orange, "ShowLocationUse");
    let shield = Some(
        "Shield of Microsoft Defender with its state; its icon in the notification area is hidden",
    );
    r.toggle("Windows Security", shield, "ShowSecurity");
    r.toggle("Network", None, "ShowWifi");
    if f.bluetooth {
        r.toggle("Bluetooth", None, "ShowBluetooth");
        let note = Some("On the top bar – next to the Bluetooth icon");
        r.toggle("Bluetooth device battery", note, "ShowBluetoothBattery")
            .when(|s, _| s.show_bluetooth && top_bar_on(s));
    }
    r.toggle("Volume", None, "ShowVolume");
    r.toggle("Volume level", None, "ShowVolumePercent")
        .when(|s, _| s.show_volume);
    if f.battery {
        r.toggle("Battery", None, "ShowBattery");
        r.toggle("Battery percentage", None, "ShowBatteryPercent")
            .when(|s, _| s.show_battery);
    }
    if f.keyboards {
        r.toggle("Keyboard language", None, "ShowInputLanguage");
    }
    r.toggle("Removable drives", None, "ShowRemovable");
    let note = Some("On the top bar – title and play / pause");
    r.toggle("Now playing", note, "TopBarMedia")
        .when(|s, _| top_bar_on(s));
    r.header("Weather");
    let note = Some("From the service Open-Meteo; the name of the city is sent to it");
    r.toggle("Weather", note, "WeatherOn");
    r.add("City", None, Row::Text("WeatherCity"))
        .when(|s, _| s.weather_on);
    // under the city: what came for it (or that it was not found)
    r.add("", None, Row::Info(f.weather.clone()))
        .when(|s, f| s.weather_on && !f.weather.is_empty());
    r.header("Indicators");
    let note = Some("Do not disturb, VPN, muted microphone, restart for updates");
    r.toggle("Status indicators", note, "ShowStatusSigns");
    r.toggle("Caps Lock", None, "ShowCapsLock");
    r.toggle("Num Lock", None, "ShowNumLock");
    r.header("System monitor");
    r.toggle("System monitor", None, "ShowSystemMonitor");
    let on: When = |s, _| s.show_system_monitor;
    r.toggle("Processor", Some("CPU"), "MonitorCpu").when(on);
    r.toggle("Memory", Some("RAM"), "MonitorRam").when(on);
    r.toggle("Graphics card", Some("GPU"), "MonitorGpu")
        .when(on);
    let vram = Some("VRAM of the graphics card");
    r.toggle("Video memory", vram, "MonitorVram").when(on);
    let speed = Some("↓ download, ↑ upload");
    r.toggle("Network speed", speed, "MonitorNet").when(on);
}

fn quick(r: &mut Rows, f: &Facts) {
    // the names come from the order of the settings when shown; the search does not find these rows
    r.header("Parts");
    for n in 0..6 {
        r.add("", None, Row::Quick(false, n));
    }
    r.header("Quick options");
    for n in 0..13 + usize::from(f.mobile) {
        r.add("", None, Row::Quick(true, n));
    }
    r.keys("quick");
    let note = Some("Opens the control center instead of the quick settings of Windows");
    r.toggle("Win + A", note, "KeyControl");
}

fn clock(r: &mut Rows) {
    let on: When = |s, _| s.show_clock;
    let date: When = |s, _| s.show_clock && s.show_date;
    r.header("Time");
    r.toggle("Show clock", None, "ShowClock");
    let formats = ["Automatic", "24-hour", "12-hour"];
    r.choice("Time format", "ClockMode", &formats).when(on);
    r.toggle("Show seconds", None, "ShowSeconds").when(on);
    r.slider("Font size", "ClockFontSize", [10.0, 28.0, 1.0], " pt")
        .when(on);
    r.header("Date");
    r.toggle("Show date", None, "ShowDate").when(on);
    let modes = ["Weekday and date", "Long", "Short", "Custom"];
    r.choice("Date format", "DateMode", &modes).when(date);
    let order = ["Automatic", "Day first (10. 11.)", "Month first (11/10)"];
    r.choice("Order of day and month", "DateOrder", &order)
        .when(|s, _| s.show_clock && s.show_date && s.date_mode != 3);
    let note = Some("e.g. d MMM yyyy · dddd d. MMMM · MM/dd/yyyy");
    r.add("Custom format", note, Row::Text("CustomDateFormat"))
        .when(|s, _| s.show_clock && s.show_date && s.date_mode == 3);
    let lines = ["Date below", "One line"];
    r.choice("Arrangement", "ClockLine", &lines)
        .when(|s, _| s.show_clock && s.show_date && !top_bar_on(s));
    r.header("Calendar");
    let sources = ["Calendar only", "Outlook", "Internet calendar (.ics)"];
    r.choice("Calendar data", "CalendarSource", &sources);
    r.hint("Classic Outlook was not found. The new Outlook cannot be read – publish its calendar and use the internet calendar.")
        .when(|s, f| s.calendar_source == 1 && !f.outlook);
    let address = Some("https://… or an .ics file");
    r.add("Address of the calendar", address, Row::Text("CalendarIcs"))
        .when(|s, _| s.calendar_source == 2);
    r.hint("Addresses with http:// are not read because they are not encrypted. Use the https:// or webcal:// address of the calendar.")
        .when(|s, _| {
            let address = s.calendar_ics.trim().to_lowercase();
            s.calendar_source == 2 && address.starts_with("http://")
        });
    r.add("Calendars", None, Row::Calendars)
        .when(|s, f| f.outlook && s.calendar_source == 1);
    let days = ["Automatic", "Monday", "Sunday"];
    r.choice("First day of the week", "CalendarFirstDay", &days);
    r.toggle("Week numbers", None, "CalendarWeekNumbers");
    r.header("Notifications");
    r.toggle("Notification count", None, "ShowNotificationCount")
        .when(on);
    r.toggle(
        "Remove notifications of read mail",
        Some("Outlook"),
        "RemoveReadMail",
    )
    .when(|_, f| f.outlook);
    r.keys("clock");
}

fn keys(r: &mut Rows) {
    let groups = [
        ("start", "Start menu"),
        ("dock", "Dock"),
        ("quick", "Control center"),
        ("clock", "Clock and calendar"),
        ("windows", "Window manager"),
        ("general", "General"),
    ];
    for (group, title) in groups {
        r.header(title);
        r.shortcuts(group);
        match group {
            "start" => r.start_keys(),
            "quick" => {
                let note =
                    Some("Opens the control center instead of the quick settings of Windows");
                r.toggle("Win + A", note, "KeyControl");
            }
            "dock" => {
                let note = Some("Win+1 … 9 open the apps of the dock");
                r.toggle("Win + number", note, "AppShortcuts");
            }
            "windows" => {
                let keys = ["Shift", "Ctrl", "Alt"];
                r.choice("Key for dragging into zones", "ZoneKey", &keys);
            }
            _ => {}
        }
    }
    // an overview: nothing of it under "More options"
    for item in &mut r.0 {
        item.more = false;
    }
}

fn about(r: &mut Rows) {
    r.header("HeMiDock");
    r.add("Author", None, Row::Info("Richard Hemala".into()));
    let version = if logic::brand::PRODUCTION {
        env!("CARGO_PKG_VERSION").to_string()
    } else {
        format!("{} (test)", env!("CARGO_PKG_VERSION"))
    };
    r.add("Version", None, Row::Info(version));
    r.header("Links");
    r.add("", None, Row::Links);
    r.header("Diagnostics");
    r.toggle("Debug mode", None, "DebugMode");
}

/// All pages in the order of the list on the left.
pub fn pages(f: &Facts) -> Vec<Page> {
    vec![
        page("general", "General", '\u{E713}', |r| general(r, f)),
        page("windows", "Window manager", '\u{E737}', |r| windows(r, f)),
        page("search", "Search options", '\u{E721}', search_page),
        page("dock", "Dock", '\u{E8A9}', |r| dock(r, f)),
        page("topbar", "Top bar", '\u{E7F4}', top_bar),
        page("start", "Start menu", '\u{E700}', start),
        page("status", "Status icons", '\u{E9F5}', |r| status(r, f)),
        page("quick", "Control center", '\u{E9E9}', |r| quick(r, f)),
        page("clock", "Clock and calendar", '\u{E823}', clock),
        page("keys", "Keyboard shortcuts", '\u{E765}', keys),
        page("about", "About HeMiDock", '\u{E946}', about),
        // the sub-pages after the pages of the list on the left
        sub("menu", "dock", "Start button menu", menu_page),
        sub("side", "start", "Start menu side column", side_page),
        sub("power", "start", "Items of the power button", power_page),
        sub("icons", "status", "Choice of icons", |r| icons_page(r, f)),
    ]
}

/// Choices of HeMiDock that are not stored: made of other keys.
#[cfg(test)]
pub(crate) const VIRTUAL: [&str; 8] = [
    "OsTheme",
    "LowGraphicsChoice",
    "ZoneLayoutChoice",
    "NoOutline",
    "DockShadowOn",
    "Transparency",
    "SysIconsPlace",
    "StatusAndTrayIconSize",
];

/// The value of a row: the stored one, or one made of several (as the choices of HeMiDock that are not stored).
pub fn value(s: &Settings, key: &str, windows_light: bool) -> f64 {
    match key {
        "OsTheme" => match s.os_theme_schedule {
            1 => 2.0,
            2 => 3.0,
            _ => f64::from(u8::from(!windows_light)),
        },
        "LowGraphicsChoice" => match (s.low_graphics_on, s.low_graphics_on_battery) {
            (true, _) => 1.0,
            (false, true) => 2.0,
            _ => 0.0,
        },
        "ZoneLayoutChoice" => logic::zones::choice_of(s.zone_layout) as f64,
        "NoOutline" => f64::from(u8::from(!s.dock_outline)),
        "DockShadowOn" => f64::from(u8::from(s.dock_shadow > 0.0)),
        // kept by Windows, not in the settings
        "StartAtSignIn" => f64::from(u8::from(crate::autostart::is_on())),
        "Transparency" => 100.0 - s.background_opacity,
        "SysIconsPlace" => f64::from(u8::from(s.sys_icons_on_bar)),
        "StatusAndTrayIconSize" => s.status_icon_size,
        _ => match s.get(key) {
            Some(serde_json::Value::Bool(b)) => f64::from(u8::from(b)),
            Some(v) => v.as_f64().unwrap_or_default(),
            None => 0.0,
        },
    }
}

/// The text of a text row.
pub fn text(s: &Settings, key: &str) -> String {
    match s.get(key) {
        Some(serde_json::Value::String(text)) => text,
        _ => String::new(),
    }
}

/// What else a change asks for, besides the settings.
#[derive(Debug, PartialEq, Default)]
pub enum Also {
    #[default]
    Nothing,
    /// Windows light (true) or dark now.
    WindowsTheme(bool),
}

/// Sets a row; the choices that are not stored change the keys they are made of.
pub fn set_value(s: &mut Settings, key: &str, v: f64) -> Also {
    let number = |n: i32| serde_json::Value::from(n);
    let n = v.round() as i32;
    match key {
        "OsTheme" if n <= 1 => {
            s.os_theme_schedule = 0;
            return Also::WindowsTheme(n == 0);
        }
        "OsTheme" => {
            s.set("OsThemeSchedule", &number(n - 1));
        }
        "LowGraphicsChoice" => {
            s.low_graphics_on = n == 1;
            s.low_graphics_on_battery = n == 2;
        }
        "ZoneLayoutChoice" => {
            s.set("ZoneLayout", &number(logic::zones::layout_of(n as usize)));
        }
        "NoOutline" => s.dock_outline = v == 0.0,
        // on by default
        "DockShadowOn" => s.dock_shadow = if v != 0.0 { 35.0 } else { 0.0 },
        "StartAtSignIn" => crate::autostart::set(v != 0.0),
        "Transparency" => {
            s.set("BackgroundOpacity", &serde_json::Value::from(100.0 - v));
        }
        "SysIconsPlace" => s.sys_icons_on_bar = n == 1,
        "StatusAndTrayIconSize" => {
            s.set("StatusIconSize", &serde_json::Value::from(v));
            s.set("TrayIconSize", &serde_json::Value::from(v));
        }
        _ => {
            let value = match s.get(key) {
                Some(serde_json::Value::Bool(_)) => serde_json::Value::Bool(v != 0.0),
                _ => serde_json::Value::from(v),
            };
            s.set(key, &value);
        }
    }
    Also::Nothing
}

/// The rows a search finds: page and row, those starting with the first word first, at most 40. Hidden rows are left
/// out, those under "More options" are found.
pub fn search(pages: &[Page], s: &Settings, f: &Facts, query: &str) -> Vec<(usize, usize)> {
    use logic::search::simple;
    let words: Vec<String> = simple(query).split_whitespace().map(String::from).collect();
    let Some(first) = words.first() else {
        return vec![];
    };
    let mut hits = vec![];
    for (n, page) in pages.iter().enumerate() {
        let mut section = "";
        for (i, item) in page.items.iter().enumerate() {
            if item.row == Row::Header {
                section = item.title;
                continue;
            }
            let without = matches!(
                item.row,
                Row::Hint
                    | Row::Quick(..)
                    | Row::Gap
                    | Row::Tray(_)
                    | Row::Links
                    | Row::Rule(_)
                    | Row::Space(_)
            );
            if without || !item.shown(s, f) {
                continue;
            }
            let note = item.note.map(t).unwrap_or_default();
            let text = simple(&format!(
                "{} {note} {} {}",
                t(item.title),
                t(page.title),
                t(section)
            ));
            if words.iter().all(|w| text.contains(w.as_str())) {
                let late = !simple(t(item.title)).starts_with(first.as_str());
                hits.push((late, n, i));
            }
        }
    }
    hits.sort_by_key(|h| h.0);
    hits.into_iter().take(40).map(|(_, n, i)| (n, i)).collect()
}

/// The shortcut of an action as stored ("id=modifiers:key|…"): modifiers and key; the quick search has Alt + Space
/// when nothing is stored.
pub fn shortcut(stored: &str, id: &str) -> Option<(u32, u32)> {
    let mut found = (id == "spotlight").then_some((1, 0x20));
    for part in stored.split('|') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        if key == id {
            found = value.split_once(':').and_then(|(m, k)| {
                let (m, k) = (m.parse().ok()?, k.parse().ok()?);
                (k != 0).then_some((m, k))
            });
        }
    }
    found
}

/// Stores the shortcut of an action (None: none, also for the quick search).
pub fn set_shortcut(stored: &str, id: &str, combo: Option<(u32, u32)>) -> String {
    let mut parts: Vec<String> = stored
        .split('|')
        .filter(|p| !p.is_empty() && p.split_once('=').is_none_or(|(k, _)| k != id))
        .map(String::from)
        .collect();
    let (m, k) = combo.unwrap_or((0, 0));
    parts.push(format!("{id}={m}:{k}"));
    parts.join("|")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_rows() {
        // magnification shown
        let s = Settings {
            hover_effect: 0,
            ..Settings::default()
        };
        let f = Facts::default();
        let all = pages(&f);
        let hits = search(&all, &s, &f, "magnif");
        let titles: Vec<_> = hits.iter().map(|&(n, i)| all[n].items[i].title).collect();
        assert_eq!(titles[0], "Magnification");
        assert!(titles.contains(&"Magnify only inside the dock"));
        assert!(search(&all, &s, &f, "  ").is_empty());
        // by the page too
        assert!(!search(&all, &s, &f, "dock icon spacing").is_empty());
    }

    #[test]
    fn shortcuts_as_stored() {
        assert_eq!(shortcut("", "spotlight"), Some((1, 0x20)));
        assert_eq!(shortcut("spotlight=0:0", "spotlight"), None);
        assert_eq!(shortcut("start=8:83|x", "start"), Some((8, 83)));
        let stored = set_shortcut("start=8:83|dnd=2:68", "start", None);
        assert_eq!(stored, "dnd=2:68|start=0:0");
        assert_eq!(shortcut(&stored, "dnd"), Some((2, 68)));
    }

    fn facts() -> Facts {
        Facts {
            monitors: vec![
                "Main monitor (2560 × 1440)".into(),
                "Monitor 2 (1920 × 1080)".into(),
            ],
            battery: true,
            bluetooth: true,
            keyboards: true,
            ..Facts::default()
        }
    }

    #[test]
    fn every_row_has_a_key_of_the_file() {
        let virtual_keys = VIRTUAL;
        let s = Settings::default();
        let mut missing = vec![];
        for p in pages(&facts()) {
            for item in &p.items {
                let key = match &item.row {
                    Row::Toggle(k)
                    | Row::Choice(k, _)
                    | Row::Text(k)
                    | Row::Time(k)
                    | Row::Side(k) => k,
                    Row::Slider(k, ..) => k,
                    _ => continue,
                };
                if !(virtual_keys.contains(key) || s.get(key).is_some()) {
                    missing.push(format!("{} {key}", p.id));
                }
            }
        }
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn the_choices_that_are_not_stored() {
        let mut s = Settings::default();
        assert_eq!(set_value(&mut s, "OsTheme", 2.0), Also::Nothing);
        assert_eq!((s.os_theme_schedule, value(&s, "OsTheme", true)), (1, 2.0));
        assert_eq!(set_value(&mut s, "OsTheme", 1.0), Also::WindowsTheme(false));
        assert_eq!(s.os_theme_schedule, 0);
        set_value(&mut s, "LowGraphicsChoice", 2.0);
        assert!(!s.low_graphics_on && s.low_graphics_on_battery);
        assert_eq!(value(&s, "LowGraphicsChoice", true), 2.0);
        set_value(&mut s, "ZoneLayoutChoice", 4.0);
        assert_eq!(
            (s.zone_layout, value(&s, "ZoneLayoutChoice", true)),
            (5, 4.0)
        );
        set_value(&mut s, "ShowClock", 0.0);
        assert!(!s.show_clock);
        set_value(&mut s, "IconSize", 50.0);
        assert_eq!(value(&s, "IconSize", true), 50.0);
    }

    #[test]
    fn rows_by_the_settings_and_the_pc() {
        let s = Settings::default();
        let one = Facts::default();
        let pages = pages(&one);
        let dock = pages.iter().find(|p| p.id == "dock").unwrap();
        // one monitor: no choice of it
        assert!(!dock.items.iter().any(|i| i.title == "Monitor"));
        let corner = dock
            .items
            .iter()
            .find(|i| i.title == "Corner radius")
            .unwrap();
        assert!(corner.more && corner.shown(&s, &one));
    }

    #[test]
    fn tray_icons_hidden_for_good() {
        let mut s = Settings::default();
        set_tray_shown(&mut s, "C:/A/a.exe", false);
        set_tray_shown(&mut s, "C:/B/b.exe", false);
        assert!(!tray_shown(&s, "c:/a/A.EXE"));
        set_tray_shown(&mut s, "c:/a/a.exe", true);
        assert_eq!(s.tray_hidden, "C:/B/b.exe");
    }

    #[test]
    fn lists_of_the_sub_pages() {
        let mut s = Settings {
            power_menu_hidden: String::new(),
            start_power_hidden: "Hibernate".into(),
            ..Settings::default()
        };
        assert_eq!(list_id(&s, List::Power, 1, 0), Some("Sleep"));
        move_in_list(&mut s, List::Power, "Shut down", -1);
        assert_eq!(list_id(&s, List::Power, 1, 1), Some("Shut down"));
        assert!(list_shown(&s, List::Menu, "Run"));
        set_list_shown(&mut s, List::Menu, "Run", false);
        assert!(!list_shown(&s, List::Menu, "Run"));
        assert_eq!(s.power_menu_hidden, "Run");
    }
}
