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
    /// The result of the calculator, copied by Enter.
    Number,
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

/// Own name and picture of a pin, or a group of pins (`startpins-own.json`, edit mode of the original).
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
    /// How often an app was started from the dock (`app-usage.json`).
    pub usage: HashMap<String, u32>,
    /// The signs of numbers in Windows.
    pub numbers: Option<logic::number::Numbers>,
    /// Own names and pictures of the pins and the groups, by the key in small letters.
    pub own: HashMap<String, Own>,
    /// Recent files under the pinned apps (`StartShowRecent`): name, shortcut and time.
    pub recent: Vec<(String, String, String)>,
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

/// The bonus of an app that is started often: 15 for a start, at most 225.
fn usage_bonus(n: u32) -> u32 {
    (n * 15).min(225)
}

/// Shown by the search.
const MOST_APPS: usize = 8;

impl Model {
    /// The name of a pinned app: from the list of apps, else as the shell calls it.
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
            None => shell::programs::name(key).or_else(|| {
                let file = key.rsplit('\\').next()?;
                Some(file.trim_end_matches(".exe").to_string())
            })?,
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

    fn app_item(a: &App, indent: bool) -> Row {
        Row::Item(Item {
            name: a.name.clone(),
            key: a.key.clone(),
            what: What::App,
            sub: None,
            indent,
        })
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

    fn results(&self, query: &str) -> Vec<Row> {
        let mut rows = vec![];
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
                what: What::Number,
                sub: None,
                indent: false,
            }));
        }
        let query = search::simple(query);
        let mut found: Vec<(u32, &App)> = self
            .apps
            .iter()
            .filter_map(|a| {
                let score = search::score(&search::simple(&a.name), &query);
                let bonus = self
                    .usage
                    .get(&a.key)
                    .or_else(|| a.exe.as_ref().and_then(|e| self.usage.get(e)));
                (score > 0).then(|| (score + bonus.map_or(0, |&n| usage_bonus(n)), a))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(order(&a.1.name, &b.1.name)));
        if !found.is_empty() {
            rows.push(Row::Heading(logic::text::t("Apps").into()));
            rows.extend(
                found
                    .iter()
                    .take(MOST_APPS)
                    .map(|(_, a)| Self::app_item(a, false)),
            );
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
                })
                .collect()
        };
        assert_eq!(
            names(&m.rows("")),
            ["[#]", "7-Zip", "[P]", "Paint", "Python 3.13", "[Z]", "Zoom"]
        );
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
