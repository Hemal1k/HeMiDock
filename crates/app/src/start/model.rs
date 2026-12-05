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
        Some(Item {
            name,
            key: key.to_string(),
            what: What::App,
            indent: false,
        })
    }

    fn app_item(a: &App, indent: bool) -> Row {
        Row::Item(Item {
            name: a.name.clone(),
            key: a.key.clone(),
            what: What::App,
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
            Page::Pinned => self
                .pins
                .iter()
                .filter_map(|k| self.pinned(k))
                .map(Row::Item)
                .collect(),
            Page::All => self.all(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    Row::Heading(h) | Row::Note(h) => h.clone(),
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
