//! What Start shows, without the window: the pinned apps, all apps under their letters with the folders, the results.

use logic::search;
use shell::catalog::{App, Folder};
use std::collections::{HashMap, HashSet};

/// One line of the list.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// The letter of the apps under it.
    Letter(String),
    /// Over a group of results.
    Heading(String),
    /// A grey line: "Loading apps…", "No results".
    Note(String),
    /// A small grey heading with a line above it: "Recent" under the pinned apps.
    Small(String),
    Item(Item),
    /// A row of tiles of the looks Modern and Full screen (icon above the name), and its height.
    Tiles(Vec<Item>, f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    /// What opens: `shell:AppsFolder\…`, a program, a folder, or a calculated number to copy.
    pub key: String,
    pub what: What,
    /// Inside an opened folder.
    pub indent: bool,
    /// A second line: the time of a recent file.
    pub sub: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    App,
    /// A folder of Start, and whether it is open.
    Folder(bool),
    /// Copied by Enter (the result of the calculator or a conversion, a text of the clipboard history), with its sign.
    Copy(char),
    /// A page of the settings of Windows.
    Setting,
    /// A tool of Windows or a part of the Control Panel, with the file of its icon.
    Tool(String),
    /// A setting of the dock: its page opens.
    DockSetting,
    /// Back from an opened folder to the apps (the looks Modern and Full screen).
    Back,
    /// A system control (`QuickControls`) with its sign and what it shows right of its name: Enter switches it, moves
    /// a choice on or runs it.
    Control(char, crate::quick_row::Widget),
}

impl What {
    /// Drawn as this sign instead of an icon.
    pub fn sign(&self) -> Option<char> {
        match self {
            What::Copy(sign) => Some(*sign),
            What::Setting | What::DockSetting => Some('\u{E713}'),
            What::Back => Some('\u{E72B}'),
            What::Control(sign, _) => Some(*sign),
            _ => None,
        }
    }

    /// The sign without an icon.
    pub fn fallback(&self) -> char {
        match self {
            What::Tool(_) => '\u{E756}',
            _ => '\u{E71D}',
        }
    }
}

impl Item {
    /// What its icon is read from.
    pub fn icon_key(&self) -> &str {
        match &self.what {
            What::Tool(file) => file,
            _ => &self.key,
        }
    }
}

impl Row {
    pub fn item(&self) -> Option<&Item> {
        match self {
            Row::Item(i) => Some(i),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Pinned,
    All,
}

/// Own name and picture of a pin, or a group of pins (`startpins-own.json`, edit mode).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    pub name: Option<String>,
    pub icon: Option<String>,
    /// The apps of a group (its key in the pins is "group:…").
    pub items: Vec<String>,
}

/// `startpins-own.json`: key of a pin → { Name, IconPath, Items }; the keys without regard to case.
pub fn read_own(text: &str) -> HashMap<String, Own> {
    let value: serde_json::Value =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    let Some(map) = value.as_object() else {
        return HashMap::new();
    };
    let text = |v: &serde_json::Value, name: &str| {
        v.get(name)
            .and_then(|n| n.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(String::from)
    };
    map.iter()
        .map(|(key, v)| {
            let items = v.get("Items").and_then(|i| i.as_array());
            let items = items.map_or(vec![], |i| {
                i.iter()
                    .filter_map(|k| k.as_str().map(String::from))
                    .collect()
            });
            let own = Own {
                name: text(v, "Name"),
                icon: text(v, "IconPath"),
                items,
            };
            (key.to_lowercase(), own)
        })
        .collect()
}

/// `startpins-own.json` again; None when nothing is own (the file goes, as in HeMiDock).
pub fn write_own(own: &HashMap<String, Own>) -> Option<String> {
    let sorted: std::collections::BTreeMap<&String, &Own> = own.iter().collect();
    let map: serde_json::Map<String, serde_json::Value> = sorted
        .into_iter()
        .map(|(key, o)| {
            let items = (!o.items.is_empty()).then(|| o.items.clone());
            let value = serde_json::json!({ "Name": o.name, "IconPath": o.icon, "Items": items });
            (key.clone(), value)
        })
        .collect();
    (!map.is_empty()).then(|| serde_json::Value::Object(map).to_string())
}

/// The looks of Start (`StartLayout` 0, 1, 2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    Modern,
    #[default]
    TwoColumns,
    FullScreen,
}

impl Look {
    pub fn of(setting: i32) -> Look {
        match setting {
            0 => Look::Modern,
            2 => Look::FullScreen,
            _ => Look::TwoColumns,
        }
    }
}

pub fn is_group(key: &str) -> bool {
    key.starts_with("group:")
}

#[derive(Default)]
pub struct Model {
    /// The keys of `startpins.json`.
    pub pins: Vec<String>,
    pub apps: Vec<App>,
    pub folders: Vec<Folder>,
    pub loaded: bool,
    pub page: Page,
    /// Paths of the opened folders.
    pub open: HashSet<String>,
    /// The looks Modern and Full screen: a folder or a group open as a page of its own.
    pub folder: Option<String>,
    /// How often an app was started from the dock (`app-usage.json`).
    pub usage: HashMap<String, u32>,
    /// The signs of numbers in Windows.
    pub numbers: Option<logic::number::Numbers>,
    /// Own names and pictures of the pins and the groups, by the key in small letters.
    pub own: HashMap<String, Own>,
    /// Recent files under the pinned apps (`StartShowRecent`): name, shortcut and time.
    pub recent: Vec<(String, String, String)>,
    /// What the search looks for (from the settings).
    pub find: Finding,
    /// The exchange rates for the conversions.
    pub rates: Option<logic::convert::Rates>,
    /// Texts copied since the dock started, the newest first (`SearchClipboard`).
    pub clipboard: Vec<String>,
    /// Files and folders of the index for the search text they were found for (they come later, from a thread).
    pub files: (String, Vec<shell::file_search::Found>),
    /// Settings of the dock for the search text they were found for: title, place, key.
    pub dock: (String, Vec<(String, String, String)>),
    /// The system controls for the search text.
    pub controls: (String, Vec<crate::quick_row::Found>),
    /// `StartLayout`.
    pub look: Look,
    /// Tiles in a row of the looks Modern and Full screen, and their height.
    pub columns: usize,
    pub tile: f32,
    /// All apps as tiles too (`StartAppsGrid`, Modern only).
    pub apps_grid: bool,
    /// The program of Windows found for the text typed last (`program_of`).
    pub programs: std::cell::RefCell<Option<(String, Option<std::path::PathBuf>)>>,
}

/// What the search looks for: `SearchApps`, `SearchWindowsSettings`, `SearchConversions`, `SearchClipboard`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finding {
    pub apps: bool,
    pub settings: bool,
    pub conversions: bool,
    pub clipboard: bool,
    pub files: bool,
    pub dock: bool,
}

impl Default for Finding {
    fn default() -> Self {
        Finding {
            apps: true,
            settings: true,
            conversions: true,
            clipboard: false,
            files: true,
            dock: true,
        }
    }
}

impl Finding {
    pub fn of(s: &config::Settings) -> Finding {
        Finding {
            apps: s.search_apps,
            settings: s.search_windows_settings,
            conversions: s.search_conversions,
            clipboard: s.search_clipboard,
            files: s.search_files,
            dock: s.search_dock_settings,
        }
    }
}

/// The folder of Windows and its System32.
fn windows_folders() -> [std::path::PathBuf; 2] {
    let windows = std::env::var_os("SystemRoot").map_or_else(
        || std::path::PathBuf::from(r"C:\Windows"),
        std::path::PathBuf::from,
    );
    [windows.join("System32"), windows]
}

/// The file of a tool of Windows for its icon (a console .msc, a program).
fn tool_file(target: &str) -> String {
    let [system, windows] = windows_folders();
    let path = system.join(target);
    let path = if path.exists() {
        path
    } else {
        windows.join(target)
    };
    path.to_string_lossy().into_owned()
}

/// A program or console of Windows by its exact name, with or without its extension (cleanmgr, msconfig.exe,
/// gpedit.msc).
fn windows_program(text: &str) -> Option<std::path::PathBuf> {
    let fine = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-');
    if text.chars().count() < 3 || !text.chars().all(fine) {
        return None;
    }
    let names: Vec<String> = if std::path::Path::new(text).extension().is_some() {
        vec![text.into()]
    } else {
        ["exe", "msc", "cpl"].map(|e| format!("{text}.{e}")).into()
    };
    let wanted = |n: &String| {
        let n = n.to_ascii_lowercase();
        n.ends_with(".exe") || n.ends_with(".msc") || n.ends_with(".cpl")
    };
    // Windows itself, then the programs registered for Win + R (App Paths), then the folders of PATH
    // only folders on the disk of Windows: one on the network or a lost drive would hold up each letter
    let system_drive = windows_folders()[1]
        .to_string_lossy()
        .chars()
        .next()
        .map(|c| c.to_ascii_lowercase());
    let local = |d: &std::path::PathBuf| {
        let text = d.to_string_lossy();
        text.chars().next().map(|c| c.to_ascii_lowercase()) == system_drive
            && text.get(1..2) == Some(":")
    };
    let path_folders: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).filter(local).collect())
        .unwrap_or_default();
    for name in names.iter().filter(|n| wanted(n)) {
        let registered = shell::programs::app_path(name).map(std::path::PathBuf::from);
        let local = windows_folders().into_iter().map(|d| d.join(name));
        let in_path = path_folders.iter().map(|d| d.join(name));
        let found = local
            .chain(registered)
            .chain(in_path)
            .find(|p| p.is_absolute() && p.is_file());
        if found.is_some() {
            return found;
        }
    }
    None
}

/// A path typed in, with variables (%appdata%) put in; None when it is not one or does not exist.
pub fn typed_path(text: &str) -> Option<String> {
    if text.chars().count() <= 2 || !text.contains(['%', '\\', ':']) {
        return None;
    }
    let text = text.trim_matches('"');
    let mut path = String::new();
    let mut parts = text.split('%');
    path.push_str(parts.next().unwrap_or_default());
    let rest: Vec<&str> = parts.collect();
    let mut i = 0;
    while i < rest.len() {
        // %NAME% with a following part: a variable; an unknown one stays as it was
        if i + 1 < rest.len() {
            match std::env::var(rest[i]) {
                Ok(value) if !rest[i].is_empty() => {
                    path.push_str(&value);
                    path.push_str(rest[i + 1]);
                }
                _ => {
                    path.push('%');
                    path.push_str(rest[i]);
                    path.push('%');
                    path.push_str(rest[i + 1]);
                }
            }
            i += 2;
        } else {
            path.push('%');
            path.push_str(rest[i]);
            i += 1;
        }
    }
    std::path::Path::new(&path).exists().then_some(path)
}

/// The letter of all apps a name goes under: without accents, a digit or anything else is "#".
pub fn letter_of(name: &str) -> String {
    let simple = search::simple(name);
    for c in simple.chars() {
        if c.is_alphabetic() {
            return c.to_uppercase().collect();
        }
        if c.is_numeric() {
            break;
        }
    }
    "#".into()
}

fn order(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

/// The bonus of an app that is started often: 15 for a start, at most 225. An app that fits only by some letters or a
/// typo (`score` under 300) gets at most 60: it stays behind every app whose name really has the text.
fn usage_bonus(n: u32, score: u32) -> u32 {
    let most = if score < 300 { 60 } else { 225 };
    (n * 15).min(most)
}

/// Shown by the search.
const MOST_APPS: usize = 8;

impl Model {
    /// Pins of apps Windows does not know any more point to the app of the same shortcut (by its program or its
    /// name); `known` = the shell has a name for the key. True when changed.
    pub fn repair_stale(&mut self, known: impl Fn(&str) -> bool) -> bool {
        const PREFIX: &str = "shell:AppsFolder\\";
        let mut changed = false;
        for i in 0..self.pins.len() {
            let key = self.pins[i].clone();
            let shell_key = key
                .get(..PREFIX.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(PREFIX));
            if !shell_key
                || self.apps.iter().any(|a| a.key.eq_ignore_ascii_case(&key))
                || known(&key)
            {
                continue;
            }
            let file = shell::catalog::start_menu_file(&key);
            let name = shell::catalog::stem(&file);
            let app = self
                .apps
                .iter()
                .find(|a| {
                    a.exe
                        .as_deref()
                        .is_some_and(|e| e.eq_ignore_ascii_case(&file))
                })
                .or_else(|| self.apps.iter().find(|a| a.name.eq_ignore_ascii_case(name)));
            let Some(app) = app else { continue };
            if self.pins.iter().any(|k| k.eq_ignore_ascii_case(&app.key)) {
                continue;
            }
            crate::diag::write("Start", &format!("pin {key} now points to {}", app.key));
            self.pins[i] = app.key.clone();
            changed = true;
        }
        changed
    }

    /// The keys of the pinned apps, those in groups too (not the groups).
    pub fn pin_keys(&self) -> Vec<String> {
        let groups = self.own.values().flat_map(|o| o.items.iter());
        self.pins
            .iter()
            .chain(groups)
            .filter(|k| !is_group(k))
            .cloned()
            .collect()
    }

    /// Pinned to Start, alone or in a group.
    pub fn is_pinned(&self, key: &str) -> bool {
        let same = |k: &String| k.eq_ignore_ascii_case(key);
        self.pins.iter().any(same) || self.own.values().any(|o| o.items.iter().any(same))
    }

    /// Out of Start, also out of its group; a group of one app is no group any more.
    pub fn unpin(&mut self, key: &str) {
        let same = |k: &String| k.eq_ignore_ascii_case(key);
        self.pins.retain(|k| !same(k));
        let groups: Vec<String> = self.own.keys().filter(|k| is_group(k)).cloned().collect();
        for g in groups {
            let Some(own) = self.own.get_mut(&g) else {
                continue;
            };
            own.items.retain(|k| !same(k));
            if own.items.len() < 2 {
                let rest = std::mem::take(&mut own.items);
                self.own.remove(&g);
                if let Some(at) = self.pins.iter().position(|k| k.eq_ignore_ascii_case(&g)) {
                    self.pins.splice(at..=at, rest);
                }
            }
        }
        self.own.remove(&key.to_lowercase());
    }

    pub fn own(&self, key: &str) -> Option<&Own> {
        self.own.get(&key.to_lowercase())
    }

    /// The picture of a pin: its own one, else that of its app.
    /// Own name of a pin; empty: the name of the app again.
    pub fn rename(&mut self, key: &str, name: &str) {
        let name = name.trim();
        self.change_own(key, |o| {
            o.name = (!name.is_empty()).then(|| name.to_string())
        });
    }

    /// Own picture of a pin; None: the icon of the app again.
    pub fn set_icon(&mut self, key: &str, icon: Option<String>) {
        self.change_own(key, |o| o.icon = icon);
    }

    fn change_own(&mut self, key: &str, change: impl FnOnce(&mut Own)) {
        let key = key.to_lowercase();
        let own = self.own.entry(key.clone()).or_default();
        change(own);
        if own.name.is_none() && own.icon.is_none() && own.items.is_empty() {
            self.own.remove(&key);
        }
    }

    pub fn icon_key<'a>(&'a self, key: &'a str) -> &'a str {
        self.own(key).and_then(|o| o.icon.as_deref()).unwrap_or(key)
    }

    /// A pin, or a group with its apps under it when open.
    fn pinned_rows(&self, key: &str) -> Vec<Row> {
        if !is_group(key) {
            return self.pinned(key).map(Row::Item).into_iter().collect();
        }
        let Some(group) = self.own(key) else {
            return vec![];
        };
        let open = self.open.contains(key);
        let name = group.name.clone();
        let mut rows = vec![Row::Item(Item {
            name: name.unwrap_or_else(|| logic::text::t("Group").into()),
            key: key.to_string(),
            what: What::Folder(open),
            sub: None,
            indent: false,
        })];
        if open {
            let items = group.items.iter().filter_map(|k| self.pinned(k));
            rows.extend(items.map(|i| Row::Item(Item { indent: true, ..i })));
        }
        rows
    }

    fn pinned(&self, key: &str) -> Option<Item> {
        let app = self.apps.iter().find(|a| {
            a.key.eq_ignore_ascii_case(key)
                || a.exe
                    .as_deref()
                    .is_some_and(|e| e.eq_ignore_ascii_case(key))
        });
        let name = match app {
            Some(a) => a.name.clone(),
            // a group of pins comes later
            None if key.starts_with("group:") => return None,
            None => shell::programs::name(key)
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| shell::catalog::stem(key).to_string()),
        };
        let name = self.own(key).and_then(|o| o.name.clone()).unwrap_or(name);
        Some(Item {
            name,
            key: key.to_string(),
            what: What::App,
            sub: None,
            indent: false,
        })
    }

    /// An opened folder or group: "back" with its name, then its apps (rows in Modern, tiles in Full screen).
    fn folder_page(&self, key: &str) -> Vec<Row> {
        let (name, items): (String, Vec<Item>) = if is_group(key) {
            let Some(group) = self.own(key) else {
                return self.home();
            };
            let name = group
                .name
                .clone()
                .unwrap_or_else(|| logic::text::t("Group").into());
            (
                name,
                group.items.iter().filter_map(|k| self.pinned(k)).collect(),
            )
        } else {
            let Some(f) = self
                .folders
                .iter()
                .find(|f| f.path.to_string_lossy() == key)
            else {
                return self.home();
            };
            let apps = f
                .apps
                .iter()
                .filter_map(|a| match Self::app_item(a, false) {
                    Row::Item(i) => Some(i),
                    _ => None,
                });
            (f.name.clone(), apps.collect())
        };
        if self.look == Look::FullScreen {
            // a card in the middle (`ShowCard`): its name over at most five tiles in a row
            let mut rows = vec![Row::Heading(name)];
            let columns = items.len().clamp(1, 5);
            rows.extend(
                items
                    .chunks(columns)
                    .map(|c| Row::Tiles(c.to_vec(), self.tile)),
            );
            return rows;
        }
        let mut rows = vec![Row::Item(Item {
            name,
            key: key.to_string(),
            what: What::Back,
            sub: None,
            indent: false,
        })];
        rows.extend(items.into_iter().map(Row::Item));
        rows
    }

    fn app_item(a: &App, indent: bool) -> Row {
        Row::Item(Item {
            name: a.name.clone(),
            key: a.key.clone(),
            what: What::App,
            sub: None,
            indent,
        })
    }

    /// The items as rows of tiles.
    fn tiles(&self, items: Vec<Item>) -> Vec<Row> {
        items
            .chunks(self.columns.max(1))
            .map(|c| Row::Tiles(c.to_vec(), self.tile))
            .collect()
    }

    /// The one page of the looks Modern and Full screen: the pinned apps as tiles, all apps (as tiles too with
    /// `StartAppsGrid` in Modern), the recent files (Modern).
    /// The apps behind the card of a folder (full screen).
    pub fn home_rows(&self) -> Vec<Row> {
        self.home()
    }

    fn home(&self) -> Vec<Row> {
        let modern = self.look == Look::Modern;
        let mut rows = vec![];
        let pins: Vec<Item> = self
            .pins
            .iter()
            .flat_map(|k| self.pinned_rows(k))
            .filter_map(|r| match r {
                Row::Item(i) => Some(i),
                _ => None,
            })
            .collect();
        if modern {
            rows.push(Row::Heading(logic::text::t("Pinned").into()));
        }
        rows.extend(self.tiles(pins));
        if modern {
            rows.push(Row::Heading(logic::text::t("All apps").into()));
        } else {
            rows.push(Row::Small(String::new()));
        }
        let all = self.all();
        let items = |rows: &[Row]| -> Vec<Item> {
            rows.iter()
                .filter_map(|r| match r {
                    // with the apps of an opened folder after it
                    Row::Item(i) => Some(i.clone()),
                    _ => None,
                })
                .collect()
        };
        if !modern {
            // an app overview: one grid, no letters
            rows.extend(self.tiles(items(&all)));
        } else if self.apps_grid {
            // the letters stay, the apps under each as tiles
            let mut letter: Vec<Row> = vec![];
            for row in all {
                if matches!(row, Row::Letter(_) | Row::Note(_)) {
                    rows.extend(self.tiles(items(&letter)));
                    letter.clear();
                    rows.push(row);
                } else {
                    letter.push(row);
                }
            }
            rows.extend(self.tiles(items(&letter)));
        } else {
            rows.extend(all);
        }
        if modern && !self.recent.is_empty() {
            rows.push(Row::Heading(logic::text::t("Recent files").into()));
            rows.extend(self.recent.iter().map(|(name, key, time)| {
                Row::Item(Item {
                    name: name.clone(),
                    key: key.clone(),
                    what: What::App,
                    indent: false,
                    sub: Some(time.clone()),
                })
            }));
        }
        rows
    }

    fn all(&self) -> Vec<Row> {
        let in_folder: HashSet<&str> = self
            .folders
            .iter()
            .flat_map(|f| &f.apps)
            .map(|a| a.key.as_str())
            .collect();
        // apps and folders by name
        let mut all: Vec<(&str, Option<&Folder>, Option<&App>)> = self
            .apps
            .iter()
            .filter(|a| !in_folder.contains(a.key.as_str()))
            .map(|a| (a.name.as_str(), None, Some(a)))
            .chain(
                self.folders
                    .iter()
                    .map(|f| (f.name.as_str(), Some(f), None)),
            )
            .collect();
        all.sort_by(|a, b| {
            let (la, lb) = (letter_of(a.0), letter_of(b.0));
            // "#" goes first
            (la != "#")
                .cmp(&(lb != "#"))
                .then(la.cmp(&lb))
                .then(order(a.0, b.0))
        });
        let mut rows = vec![];
        if !self.loaded {
            rows.push(Row::Note(logic::text::t("Loading apps…").into()));
        }
        let mut letter = String::new();
        for (name, folder, app) in all {
            let l = letter_of(name);
            if l != letter {
                rows.push(Row::Letter(l.clone()));
                letter = l;
            }
            if let Some(a) = app {
                rows.push(Self::app_item(a, false));
            }
            if let Some(f) = folder {
                let path = f.path.to_string_lossy().into_owned();
                let open = self.open.contains(&path);
                rows.push(Row::Item(Item {
                    name: f.name.clone(),
                    key: path,
                    what: What::Folder(open),
                    sub: None,
                    indent: false,
                }));
                if open {
                    rows.extend(f.apps.iter().map(|a| Self::app_item(a, true)));
                }
            }
        }
        rows
    }

    /// `windows_program` once for each text: the rows are made again for each drawing.
    fn program_of(&self, typed: &str) -> Option<std::path::PathBuf> {
        let mut known = self.programs.borrow_mut();
        if let Some((text, found)) = known.as_ref()
            && text == typed
        {
            return found.clone();
        }
        let found = windows_program(typed);
        *known = Some((typed.to_string(), found.clone()));
        found
    }

    fn results(&self, query: &str) -> Vec<Row> {
        use logic::text::{t, t1};
        let mut rows = vec![];
        let item = |name: String, key: String, what: What, sub: Option<String>| {
            Row::Item(Item {
                name,
                key,
                what,
                sub,
                indent: false,
            })
        };
        // a path, also with variables: first, so Enter opens it in Explorer
        if let Some(path) = typed_path(query) {
            rows.push(Row::Heading(t("Open").into()));
            let kind = if std::path::Path::new(&path).is_dir() {
                "Folder"
            } else {
                "File"
            };
            rows.push(item(
                t1("Open {0}", &path),
                path,
                What::App,
                Some(t(kind).into()),
            ));
        }
        // the system controls first: "volume", "wifi", "lock" …
        let (asked, controls) = &self.controls;
        if asked == query && !controls.is_empty() {
            rows.push(Row::Heading(t("Quick controls").into()));
            for c in controls {
                let sub = (!c.sub.is_empty()).then(|| c.sub.clone());
                let what = What::Control(c.sign, c.widget.clone());
                rows.push(item(c.name.clone(), c.id.clone(), what, sub));
            }
        }
        let converted = || {
            let numbers = self.numbers.clone().unwrap_or(logic::number::Numbers {
                decimal: ".".into(),
                group: String::new(),
            });
            logic::convert::convert(query, self.rates.as_ref(), &numbers)
        };
        if let Some(value) = logic::number::calculate(query) {
            let plain = logic::number::Numbers {
                decimal: ".".into(),
                group: String::new(),
            };
            let text = self
                .numbers
                .as_ref()
                .unwrap_or(&plain)
                .write(value, 10, false, true);
            rows.push(Row::Item(Item {
                name: format!("= {text}"),
                key: text,
                what: What::Copy('\u{E8EF}'),
                sub: None,
                indent: false,
            }));
        } else if let Some(c) = converted().filter(|_| self.find.conversions) {
            rows.push(Row::Heading(t("Conversion").into()));
            let sub = format!("{}  ·  {}", c.expression, t("Enter copies the result"));
            rows.push(item(c.result, c.number, What::Copy('\u{E8AB}'), Some(sub)));
        }
        let typed = query;
        let query = search::simple(query);
        let mut found: Vec<(u32, &App)> = self
            .apps
            .iter()
            .filter_map(|a| {
                // the English name of the shortcut and the name of the program find the app as well
                let exe = a.exe.as_deref();
                let other = search::other_names(&a.name, &a.key, exe)
                    .iter()
                    .map(|n| search::score(&search::simple(n), &query).saturating_sub(50))
                    .max()
                    .unwrap_or(0);
                let mut score = search::score(&search::simple(&a.name), &query).max(other);
                // tools for developers, uninstallers, help and web links go to the end
                if score > 0 && search::minor(&a.name, &a.key, exe) {
                    score = score.saturating_sub(700).max(1);
                }
                let bonus = self
                    .usage
                    .get(&a.key)
                    .or_else(|| a.exe.as_ref().and_then(|e| self.usage.get(e)));
                (score > 0).then(|| (score + bonus.map_or(0, |&n| usage_bonus(n, score)), a))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(order(&a.1.name, &b.1.name)));
        if !self.find.apps {
            found.clear();
        }
        // a program without a shortcut typed by its name (winver, regedit, a tool in PATH): it runs like from
        // Win + R, also when some app fits the letters (2026-12-14: "winver" found only apps with w-i-n-v-e-r)
        let program = self.program_of(typed).filter(|_| self.find.apps);
        let program = program.filter(|p| {
            let p = p.to_string_lossy().to_lowercase();
            !found.iter().any(|(_, a)| {
                a.key.to_lowercase() == p || a.exe.as_ref().is_some_and(|e| e.to_lowercase() == p)
            })
        });
        let exact = program.is_some() && found.first().is_none_or(|(score, _)| *score < 1000);
        let mut program_row = program.map(|program| {
            let name = program
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
            let key = program.to_string_lossy().into_owned();
            item(name.unwrap_or_default(), key, What::App, None)
        });
        if exact && let Some(row) = program_row.take() {
            rows.push(Row::Heading(t("Tools").into()));
            rows.push(row);
        }
        if !found.is_empty() {
            rows.push(Row::Heading(logic::text::t("Apps").into()));
            rows.extend(
                found
                    .iter()
                    .take(MOST_APPS)
                    .map(|(_, a)| Self::app_item(a, false)),
            );
        }
        if let Some(row) = program_row {
            rows.push(Row::Heading(t("Tools").into()));
            rows.push(row);
        }
        if self.find.clipboard {
            let copied: Vec<&String> = self
                .clipboard
                .iter()
                .filter(|text| search::simple(text).contains(&query))
                .take(5)
                .collect();
            if !copied.is_empty() {
                rows.push(Row::Heading(t("Clipboard history").into()));
            }
            for text in copied {
                let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let sub = Some(t("Enter copies the text").into());
                rows.push(item(line, text.clone(), What::Copy('\u{E8C8}'), sub));
            }
        }
        if self.find.settings {
            let mut group = None;
            for d in logic::windows_settings::find(&query, |n| t(n).to_string()) {
                if group != Some(d.group()) {
                    group = Some(d.group());
                    let heading =
                        ["Windows settings", "Control Panel", "Tools"][d.group() as usize];
                    rows.push(Row::Heading(t(heading).into()));
                }
                let what = match d.group() {
                    0 => What::Setting,
                    1 => What::Tool(tool_file("control.exe")),
                    _ => What::Tool(tool_file(d.target)),
                };
                rows.push(item(t(d.name).into(), d.target.into(), what, None));
            }
        }
        let (asked, found) = &self.dock;
        if self.find.dock && asked == typed && !found.is_empty() {
            rows.push(Row::Heading(t("App settings").into()));
            for (title, place, key) in found {
                rows.push(item(
                    title.clone(),
                    key.clone(),
                    What::DockSetting,
                    Some(place.clone()),
                ));
            }
        }
        // files and folders of the index, once they came for this text
        let (asked, files) = &self.files;
        if self.find.files && asked == typed {
            for folders in [true, false] {
                let some: Vec<_> = files.iter().filter(|f| f.folder == folders).collect();
                if some.is_empty() {
                    continue;
                }
                rows.push(Row::Heading(
                    t(if folders { "Folders" } else { "Files" }).into(),
                ));
                for f in some {
                    let at = std::path::Path::new(&f.shown).parent();
                    let sub =
                        at.map_or_else(|| f.path.clone(), |p| p.to_string_lossy().into_owned());
                    rows.push(item(f.name.clone(), f.path.clone(), What::App, Some(sub)));
                }
            }
        }
        if rows.is_empty() {
            rows.push(Row::Note(logic::text::t("No results").into()));
        }
        rows
    }

    pub fn rows(&self, query: &str) -> Vec<Row> {
        if !query.trim().is_empty() {
            return self.results(query.trim());
        }
        if self.look != Look::TwoColumns {
            if let Some(key) = &self.folder {
                return self.folder_page(key);
            }
            return self.home();
        }
        match self.page {
            Page::Pinned => {
                let mut rows: Vec<Row> =
                    self.pins.iter().flat_map(|k| self.pinned_rows(k)).collect();
                if !self.recent.is_empty() {
                    rows.push(Row::Small(logic::text::t("Recent").into()));
                    rows.extend(self.recent.iter().map(|(name, key, time)| {
                        Row::Item(Item {
                            name: name.clone(),
                            key: key.clone(),
                            what: What::App,
                            indent: false,
                            sub: Some(time.clone()),
                        })
                    }));
                }
                rows
            }
            Page::All => self.all(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_pins_find_their_app() {
        let app = |name: &str, key: &str, exe: Option<&str>| App {
            name: name.into(),
            key: key.into(),
            exe: exe.map(Into::into),
        };
        let mut m = Model {
            pins: vec![
                r"shell:AppsFolder\C:\Old\Tool.exe".into(),
                r"shell:AppsFolder\{F38BF404-1D43-42F2-9305-67DE0B28FC23}\Notes.lnk".into(),
                r"shell:AppsFolder\gone".into(),
            ],
            apps: vec![
                app("Tool", r"C:\Old\Tool.exe", Some(r"C:\Old\Tool.exe")),
                app("notes", r"shell:AppsFolder\Notes.App", None),
            ],
            ..Default::default()
        };
        assert!(m.repair_stale(|_| false));
        assert_eq!(
            m.pins,
            [
                r"C:\Old\Tool.exe",
                r"shell:AppsFolder\Notes.App",
                r"shell:AppsFolder\gone"
            ]
        );
        // known to the shell: left alone
        assert!(!m.repair_stale(|_| true));
    }

    #[test]
    fn the_search_finds_more_than_apps() {
        let m = Model {
            find: Finding {
                clipboard: true,
                ..Finding::default()
            },
            clipboard: vec!["first line\n  second".into(), "other".into()],
            ..Model::default()
        };
        let names = |q: &str| -> Vec<(String, What)> {
            m.rows(q)
                .iter()
                .filter_map(|r| r.item().map(|i| (i.name.clone(), i.what.clone())))
                .collect()
        };
        let found = names("regedit");
        assert!(
            found
                .iter()
                .any(|(_, w)| matches!(w, What::Tool(f) if f.ends_with("regedit.exe")))
        );
        assert!(names("sound").iter().any(|(_, w)| *w == What::Setting));
        assert_eq!(
            names("line")[0],
            ("first line second".into(), What::Copy('\u{E8C8}'))
        );
        assert_eq!(names("10 km to m")[0].1, What::Copy('\u{E8AB}'));
        let windows = names("%SystemRoot%");
        assert!(
            windows[0].0.to_lowercase().contains("windows"),
            "{windows:?}"
        );
        assert_eq!(names("notepad")[0].0, "notepad.exe");
        // off: none of them
        let off = Model {
            find: Finding {
                apps: false,
                settings: false,
                conversions: false,
                clipboard: false,
                files: false,
                dock: false,
            },
            ..Model::default()
        };
        assert_eq!(off.rows("sound").len(), 1);
    }

    #[test]
    fn unpinning_dissolves_a_small_group() {
        let own = read_own(r#"{"group:ab":{"Name":"G","Items":["a","b"]}}"#);
        let mut m = Model {
            pins: vec!["x".into(), "group:ab".into()],
            own,
            ..Model::default()
        };
        assert!(m.is_pinned("A") && m.is_pinned("x"));
        m.unpin("a");
        assert_eq!(m.pins, ["x", "b"]);
        assert!(m.own.is_empty() && !m.is_pinned("a"));
    }

    #[test]
    fn own_names_are_kept_and_written() {
        let mut m = Model {
            pins: vec![r"C:\Note.exe".into()],
            ..Model::default()
        };
        m.rename(r"C:\Note.exe", " Poznámky ");
        m.set_icon(r"c:\note.exe", Some(r"C:\n.png".into()));
        assert_eq!(m.icon_key(r"C:\Note.exe"), r"C:\n.png");
        let text = write_own(&m.own).unwrap();
        assert_eq!(
            read_own(&text)[r"c:\note.exe"].name.as_deref(),
            Some("Poznámky")
        );
        m.rename(r"C:\Note.exe", "");
        m.set_icon(r"C:\Note.exe", None);
        assert!(m.own.is_empty() && write_own(&m.own).is_none());
    }

    #[test]
    fn groups_and_own_names() {
        let own = read_own(
            r#"{"group:ab":{"Name":"Hry","IconPath":null,"Items":["C:\\a.exe","C:\\b.exe"]},
                "C:\\Note.EXE":{"Name":"Poznámky","IconPath":"C:\\n.png","Items":null}}"#,
        );
        let mut m = Model {
            pins: vec!["group:ab".into(), r"C:\note.exe".into()],
            own,
            ..Model::default()
        };
        let names = |m: &Model| -> Vec<String> {
            m.rows("")
                .iter()
                .filter_map(|r| r.item().map(|i| i.name.clone()))
                .collect()
        };
        assert_eq!(names(&m), ["Hry", "Poznámky"]);
        assert_eq!(m.icon_key(r"C:\note.exe"), r"C:\n.png");
        m.open.insert("group:ab".into());
        assert_eq!(names(&m), ["Hry", "a", "b", "Poznámky"]);
        assert!(m.rows("")[1].item().unwrap().indent);
    }

    /// "winver" finds the program of Windows also when an app fits its letters (w-i-n-v-e-r).
    #[test]
    fn winver_is_found_next_to_apps() {
        let m = Model {
            apps: vec![app("Windows Driver Verifier Manager")],
            ..Model::default()
        };
        let rows = m.rows("winver");
        let names: Vec<&str> = rows
            .iter()
            .filter_map(Row::item)
            .map(|i| i.name.as_str())
            .collect();
        assert_eq!(names.first(), Some(&"winver.exe"), "{names:?}");
        assert!(names.contains(&"Windows Driver Verifier Manager"));
    }

    /// An app started very often that fits only by some letters stays behind an app whose name has the word.
    #[test]
    fn often_started_apps_keep_behind_real_matches() {
        // "tms": the first letters of Task Manager Settings (300); Teams only has the letters (100)
        let mut m = Model {
            apps: vec![app("Teams"), app("Task Manager Settings")],
            ..Model::default()
        };
        m.usage.insert(app("Teams").key, 200);
        let rows = m.rows("tms");
        let names: Vec<&str> = rows
            .iter()
            .filter_map(Row::item)
            .map(|i| i.name.as_str())
            .collect();
        assert_eq!(names[..2], ["Task Manager Settings", "Teams"]);
    }

    /// Many apps (a work laptop): all apps and the search stay quick, as the rows are made for each drawing.
    #[test]
    fn many_apps_stay_quick() {
        let words = [
            "Microsoft",
            "Visual",
            "Studio",
            "Office",
            "Žluťoučký",
            "Tool",
            "Configuration",
            "Manager",
        ];
        let mut m = Model {
            page: Page::All,
            loaded: true,
            look: Look::TwoColumns,
            ..Model::default()
        };
        m.apps = (0..1500)
            .map(|i| {
                let name = format!("{} {} {i}", words[i % 8], words[(i / 8) % 8]);
                App {
                    exe: Some(format!(r"C:\Program Files\x\{i}.exe")),
                    ..app(&name)
                }
            })
            .collect();
        let started = std::time::Instant::now();
        let all = m.rows("");
        let all_ms = started.elapsed().as_millis();
        let started = std::time::Instant::now();
        for q in [
            "w",
            "wi",
            "win",
            "winv",
            "winve",
            "winver",
            "visual studo",
            "zlutoucky",
        ] {
            assert!(!m.rows(q).is_empty());
        }
        let search_ms = started.elapsed().as_millis() / 8;
        eprintln!(
            "all apps {all_ms} ms ({} rows), one search {search_ms} ms",
            all.len()
        );
        // the debug build is many times slower than the release one
        assert!(all_ms < 400 && search_ms < 400, "{all_ms} {search_ms}");
    }

    fn app(name: &str) -> App {
        App {
            name: name.into(),
            key: format!(r"shell:AppsFolder\{name}"),
            exe: None,
        }
    }

    #[test]
    fn letters() {
        assert_eq!(letter_of("Číslo"), "C");
        assert_eq!(letter_of("7-Zip"), "#");
        assert_eq!(letter_of("žádný"), "Z");
        assert_eq!(letter_of("  ..."), "#");
    }

    #[test]
    fn all_apps_and_a_folder() {
        let mut m = Model {
            apps: vec![
                app("Zoom"),
                app("7-Zip"),
                app("Paint"),
                app("Python"),
                app("IDLE"),
            ],
            folders: vec![Folder {
                name: "Python 3.13".into(),
                path: r"C:\Start\Python 3.13".into(),
                apps: vec![app("IDLE"), app("Python")],
            }],
            loaded: true,
            page: Page::All,
            ..Model::default()
        };
        let names = |rows: &[Row]| -> Vec<String> {
            rows.iter()
                .map(|r| match r {
                    Row::Letter(l) => format!("[{l}]"),
                    Row::Item(i) if i.indent => format!("  {}", i.name),
                    Row::Item(i) => i.name.clone(),
                    Row::Heading(h) | Row::Note(h) | Row::Small(h) => h.clone(),
                    Row::Tiles(items, _) => {
                        let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
                        format!("{{{}}}", names.join("|"))
                    }
                })
                .collect()
        };
        assert_eq!(
            names(&m.rows("")),
            ["[#]", "7-Zip", "[P]", "Paint", "Python 3.13", "[Z]", "Zoom"]
        );
        // full screen: one overview of tiles under the line, no letters
        (m.look, m.columns, m.tile) = (Look::FullScreen, 3, 90.0);
        assert_eq!(
            names(&m.rows("")),
            ["", "{7-Zip|Paint|Python 3.13}", "{Zoom}"]
        );
        (m.look, m.apps_grid) = (Look::Modern, true);
        assert_eq!(
            names(&m.rows(""))[1..],
            [
                "All apps",
                "[#]",
                "{7-Zip}",
                "[P]",
                "{Paint|Python 3.13}",
                "[Z]",
                "{Zoom}"
            ]
        );
        // a folder of the looks Modern and Full screen: a page of its own with "back" first
        m.folder = Some(r"C:\Start\Python 3.13".into());
        assert_eq!(names(&m.rows("")), ["Python 3.13", "IDLE", "Python"]);
        assert!(matches!(m.rows("")[0].item().unwrap().what, What::Back));
        m.look = Look::FullScreen;
        assert_eq!(names(&m.rows("")), ["Python 3.13", "{IDLE|Python}"]);
        m.folder = None;
        (m.look, m.apps_grid) = (Look::TwoColumns, false);
        m.open.insert(r"C:\Start\Python 3.13".into());
        assert_eq!(
            names(&m.rows(""))[4..7],
            ["Python 3.13", "  IDLE", "  Python"]
        );
        // the search
        m.usage.insert(app("Python").key, 20);
        let found = names(&m.rows("p"));
        assert_eq!(found[1..3], ["Python", "Paint"]);
        assert_eq!(m.rows("2*3")[0].item().unwrap().key, "6");
        assert_eq!(names(&m.rows("qqqq")).len(), 1);
    }

    #[test]
    fn pins() {
        let m = Model {
            pins: vec![app("Paint").key, "group:abc".into()],
            apps: vec![app("Paint")],
            ..Model::default()
        };
        let rows = m.rows("");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].item().unwrap().name, "Paint");
    }
}
