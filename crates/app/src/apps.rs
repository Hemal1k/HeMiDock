//! The icons of the dock: the pins in their order with their windows, then the other running apps.

use config::Pin;
use logic::text::t;
use shell::programs::{self, Link};
use shell::tasks::TaskWindow;
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    App,
    Space,
    Line,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub kind: Kind,
    pub name: String,
    /// The file or `shell:AppsFolder\…` whose icon is shown.
    pub icon: String,
    /// The own picture of a pin (an image or a program), shown instead.
    pub own_icon: Option<String>,
    /// The program, or `shell:AppsFolder\…`.
    pub program: Option<String>,
    /// The id the windows of the app carry.
    pub app_id: Option<String>,
    /// Its place among the pins.
    pub pin: Option<usize>,
    pub windows: Vec<TaskWindow>,
}

impl Entry {
    pub fn active(&self) -> bool {
        self.windows.iter().any(|w| w.active)
    }

    pub fn flashing(&self) -> bool {
        self.windows.iter().any(|w| w.flashing)
    }

    pub fn progress(&self) -> Option<f32> {
        let all = self.windows.iter().filter_map(|w| w.progress);
        all.reduce(f32::max)
    }

    /// The same icon in the same place, whatever its windows do.
    pub fn same_icon(&self, other: &Entry) -> bool {
        (self.kind, &self.icon, &self.program, &self.name)
            == (other.kind, &other.icon, &other.program, &other.name)
    }

    pub fn key(&self) -> &str {
        self.program.as_deref().unwrap_or(&self.icon)
    }
}

/// What Windows says about programs.
pub trait Programs {
    fn link(&self, path: &str) -> Link;
    fn name(&self, program: &str) -> Option<String>;
}

/// Remembers the answers, they are read from files.
#[derive(Default)]
pub struct Known {
    links: RefCell<HashMap<String, Link>>,
    names: RefCell<HashMap<String, Option<String>>>,
}

/// Nothing is borrowed while the shell reads: it can let other messages in.
fn remember<T: Clone>(all: &RefCell<HashMap<String, T>>, key: &str, read: impl Fn(&str) -> T) -> T {
    let known = all.borrow().get(key).cloned();
    known.unwrap_or_else(|| {
        let new = read(key);
        all.borrow_mut().insert(key.into(), new.clone());
        new
    })
}

impl Programs for Known {
    fn link(&self, path: &str) -> Link {
        remember(&self.links, path, programs::link)
    }

    fn name(&self, program: &str) -> Option<String> {
        remember(&self.names, program, programs::name)
    }
}

fn windows_folder() -> String {
    std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into())
}

pub fn explorer() -> String {
    windows_folder() + r"\explorer.exe"
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn ends(a: &str, end: &str) -> bool {
    a.to_lowercase().ends_with(end)
}

/// Without the folder of the version, which changes with every update (…\Discord\app-1.0.9187\Discord.exe).
fn without_version(program: &str) -> String {
    let parts = program.split('\\');
    let version = |p: &str| {
        let rest = p.strip_prefix("app-").unwrap_or_default();
        rest.starts_with(|c: char| c.is_ascii_digit())
    };
    let lower = parts.map(str::to_lowercase).filter(|p| !version(p));
    lower.collect::<Vec<_>>().join("\\")
}

fn same_program(a: &str, b: &str) -> bool {
    same(a, b) || without_version(a) == without_version(b)
}

/// A web app installed from a browser runs as the browser.
fn is_web_app(id: Option<&str>) -> bool {
    id.is_some_and(|id| id.to_lowercase().contains("_crx_"))
}

/// A name Windows gives File Explorer, not one the user chose.
fn is_explorer_name(name: &str) -> bool {
    [
        "File Explorer",
        "Průzkumník souborů",
        "Explorer",
        "Průzkumník",
        "Windows Explorer",
    ]
    .iter()
    .any(|n| same(n, name))
}

fn file_name(path: &str) -> &str {
    let name = path.rsplit('\\').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(n, _)| n)
}

fn pinned(pin: &Pin, at: usize, all: &dyn Programs) -> Option<Entry> {
    let gap = |kind| Entry {
        kind,
        pin: Some(at),
        ..Default::default()
    };
    if pin.line {
        return Some(gap(Kind::Line));
    }
    if pin.spacer {
        return Some(gap(Kind::Space));
    }
    let (icon, link, program) = match (&pin.path, &pin.app_id) {
        (Some(path), _) if ends(path, ".lnk") => {
            let link = all.link(path);
            // the shortcut of File Explorer leads into the shell, not to a file
            let shell = is_explorer_name(file_name(path)).then(explorer);
            let program = link.target.clone().or(shell);
            (path.clone(), link, program)
        }
        (Some(path), _) => (path.clone(), Link::default(), Some(path.clone())),
        (None, Some(id)) => {
            let key = format!(r"shell:AppsFolder\{id}");
            let program = if same(id, "Microsoft.Windows.Explorer") {
                explorer()
            } else {
                key.clone()
            };
            (key, Link::default(), Some(program))
        }
        (None, None) => return None,
    };
    let is_explorer = program.as_deref().is_some_and(|p| same(p, &explorer()));
    let name = match &pin.name {
        Some(n) if !(is_explorer && is_explorer_name(n)) => n.clone(),
        _ if is_explorer => t("File Explorer").into(),
        _ => file_name(pin.path.as_ref().or(pin.app_id.as_ref())?).into(),
    };
    Some(Entry {
        name,
        icon,
        program,
        app_id: link.app_id,
        own_icon: pin.icon_path.clone().filter(|p| !p.trim().is_empty()),
        pin: Some(at),
        ..Default::default()
    })
}

/// The icon a window goes to: the pin with its id first, then one of the same program. A web app never joins its browser and
/// windows of the browser never join a web app.
fn place(entries: &[Entry], program: &str, id: Option<&str>) -> Option<usize> {
    let has_id = |e: &Entry| {
        let both = e.app_id.as_deref().zip(id);
        both.is_some_and(|(a, b)| same(a, b))
    };
    if let Some(i) = entries.iter().position(|e| e.pin.is_some() && has_id(e)) {
        return Some(i);
    }
    let of_program = |e: &Entry| {
        let p = e.program.as_deref();
        p.is_some_and(|p| same_program(p, program))
    };
    let exact = entries.iter().position(|e| of_program(e) && has_id(e));
    exact.or_else(|| {
        let mut all = entries.iter();
        let other = |e: &Entry| of_program(e) && !is_web_app(e.app_id.as_deref());
        all.position(other).filter(|_| !is_web_app(id))
    })
}

/// An app that is not pinned.
fn running(w: &TaskWindow, program: &str, all: &dyn Programs) -> Entry {
    let mut e = Entry {
        name: file_name(program).into(),
        icon: program.into(),
        program: Some(program.into()),
        app_id: w.app_id.clone(),
        ..Default::default()
    };
    let named = |n: &Option<String>| n.as_ref().is_some_and(|n| !n.trim().is_empty());
    if ends(program, r"\consent.exe") {
        e.name = t("Administrator rights").into();
        e.icon = windows_folder() + r"\System32\UserAccountControlSettings.exe";
        return e;
    }
    if let Some(id) = w.app_id.as_ref().filter(|id| is_web_app(Some(id))) {
        let key = format!(r"shell:AppsFolder\{id}");
        if let Some(name) = Some(all.name(&key)).filter(named).flatten()
            && name != *id
        {
            (e.name, e.icon) = (name, key);
            return e;
        }
    }
    if same(program, &explorer()) {
        e.name = t("File Explorer").into();
    } else if let Some(name) = Some(all.name(program)).filter(named).flatten() {
        e.name = name;
    }
    e
}

pub fn entries(pins: &[Pin], windows: Vec<TaskWindow>, all: &dyn Programs) -> Vec<Entry> {
    let each = pins.iter().enumerate();
    let mut list: Vec<Entry> = each.filter_map(|(i, p)| pinned(p, i, all)).collect();
    for w in windows {
        let known = |p: &str| {
            let mut programs = list.iter().filter_map(|e| e.program.as_deref());
            programs.any(|e| same_program(e, p))
        };
        // the window of a helper goes to its app
        let program = match &w.main {
            Some(main) if !known(&w.app) => main.clone(),
            _ => w.app.clone(),
        };
        let found = place(&list, &program, w.app_id.as_deref()).or_else(|| {
            // a packaged app pinned by its program
            let of = |e: &Entry| e.program.as_deref().is_some_and(|p| same(p, &w.program));
            let packaged = program.starts_with("shell:");
            list.iter().position(of).filter(|_| packaged)
        });
        let i = found.unwrap_or_else(|| {
            list.push(running(&w, &program, all));
            list.len() - 1
        });
        list[i].windows.push(w);
    }
    list
}

/// Where a dragged pin goes when let go at `x`: its new index among the pins, and where the line between icons is drawn.
/// `places` are the icons of `entries`; the pins are left of the other apps.
pub fn drop_place(
    entries: &[Entry],
    places: &[ui::Rect],
    moved: usize,
    x: f32,
) -> Option<(usize, f32)> {
    let others: Vec<(usize, &ui::Rect)> = entries
        .iter()
        .zip(places)
        .filter_map(|(e, r)| e.pin.filter(|&p| p != moved).map(|p| (p, r)))
        .collect();
    let (_, last) = others.last()?;
    // the pins after the moved one move one place to the left
    let index = |p: usize| if p > moved { p - 1 } else { p };
    let gap = |r: &ui::Rect| {
        places
            .iter()
            .find(|o| o.x > r.x)
            .map_or(0.0, |o| (o.x - r.x - r.w) / 2.0)
    };
    Some(match others.iter().find(|(_, r)| r.x + r.w / 2.0 > x) {
        Some((p, r)) => (index(*p), r.x - gap(last)),
        None => (others.len(), last.x + last.w + gap(last)),
    })
}

/// Where a dragged running app that is not pinned goes among those (`PinPlace` with `pinned: false`): how many of them
/// are before the mouse (itself counted, as the original), and where the line goes.
pub fn running_place(entries: &[Entry], places: &[ui::Rect], x: f32) -> Option<(usize, f32)> {
    let running: Vec<&ui::Rect> = entries
        .iter()
        .zip(places)
        .filter(|(e, _)| e.pin.is_none() && e.kind == Kind::App && e.program.is_some())
        .map(|(_, r)| r)
        .collect();
    let last = running.last()?;
    let gap = |r: &ui::Rect| {
        places
            .iter()
            .find(|o| o.x > r.x)
            .map_or(0.0, |o| (o.x - r.x - r.w) / 2.0)
    };
    Some(match running.iter().position(|r| r.x + r.w / 2.0 > x) {
        Some(i) => (i, running[i].x - gap(last)),
        None => (running.len(), last.x + last.w + gap(last)),
    })
}

/// The new order of the running apps that are not pinned (`MoveRunning`): `shown` are their programs now.
pub fn moved_running(shown: &[String], program: &str, index: usize) -> Vec<String> {
    let mut order: Vec<String> = shown
        .iter()
        .filter(|p| !p.eq_ignore_ascii_case(program))
        .cloned()
        .collect();
    let from = shown.iter().position(|p| p.eq_ignore_ascii_case(program));
    let index = match from {
        Some(f) if f < index => index - 1,
        _ => index,
    };
    order.insert(index.min(order.len()), program.to_string());
    order
}

/// The running apps that are not pinned in the order they were dragged to; the others after them as they came.
pub fn order_running(list: &mut [Entry], order: &[String]) {
    if order.is_empty() {
        return;
    }
    let Some(first) = list.iter().position(|e| e.pin.is_none()) else {
        return;
    };
    let rank = |e: &Entry| {
        e.program
            .as_deref()
            .and_then(|p| order.iter().position(|o| o.eq_ignore_ascii_case(p)))
            .unwrap_or(usize::MAX)
    };
    list[first..].sort_by_key(rank);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_apps_move() {
        let shown = ["a", "b", "c"].map(String::from);
        assert_eq!(moved_running(&shown, "a", 3), ["b", "c", "a"]);
        assert_eq!(moved_running(&shown, "c", 0), ["c", "a", "b"]);
        assert_eq!(moved_running(&shown, "b", 2), ["a", "b", "c"]);
        let app = |p: &str, pin| Entry {
            program: Some(p.into()),
            pin,
            ..Default::default()
        };
        let mut list = vec![
            app("p", Some(0)),
            app("a", None),
            app("b", None),
            app("c", None),
        ];
        order_running(&mut list, &["c".into(), "a".into()]);
        let names: Vec<_> = list.iter().map(|e| e.program.clone().unwrap()).collect();
        assert_eq!(names, ["p", "c", "a", "b"]);
        let places: Vec<ui::Rect> = (0..4)
            .map(|i| ui::Rect::new(i as f32 * 50.0, 0.0, 40.0, 40.0))
            .collect();
        assert_eq!(running_place(&list, &places, 0.0).map(|p| p.0), Some(0));
        assert_eq!(running_place(&list, &places, 125.0).map(|p| p.0), Some(2));
        assert_eq!(running_place(&list, &places, 999.0), Some((3, 190.0)));
    }

    #[test]
    fn a_pin_moves() {
        let pin = |p| Entry {
            pin: Some(p),
            ..Entry::default()
        };
        let entries = [pin(0), pin(1), pin(2), Entry::default()];
        let places: Vec<ui::Rect> = (0..4)
            .map(|i| ui::Rect::new(i as f32 * 50.0, 0.0, 40.0, 40.0))
            .collect();
        // the first one after the second
        assert_eq!(drop_place(&entries, &places, 0, 90.0), Some((1, 95.0)));
        // the last one to the front
        assert_eq!(drop_place(&entries, &places, 2, 5.0), Some((0, -5.0)));
        // to the end, past the running app
        assert_eq!(drop_place(&entries, &places, 0, 300.0), Some((2, 145.0)));
        assert_eq!(drop_place(&entries[..1], &places, 0, 5.0), None);
    }

    struct Fake;

    impl Programs for Fake {
        fn link(&self, path: &str) -> Link {
            let target = match file_name(path) {
                "Discord" => Some(r"C:\Discord\app-1.0.1\Discord.exe".into()),
                "Mail" => Some(r"C:\Brave\brave.exe".into()),
                _ => None,
            };
            Link {
                target,
                app_id: path.contains("Mail").then(|| "Brave._crx_mail".into()),
            }
        }
        fn name(&self, program: &str) -> Option<String> {
            (program == r"C:\a\notes.exe").then(|| "My notes".into())
        }
    }

    fn pin(path: &str) -> Pin {
        Pin {
            path: Some(path.into()),
            ..Default::default()
        }
    }

    fn window(program: &str, id: Option<&str>) -> TaskWindow {
        TaskWindow {
            app: program.into(),
            program: program.into(),
            app_id: id.map(Into::into),
            ..Default::default()
        }
    }

    #[test]
    fn windows_go_to_their_icons() {
        let pins = [
            pin(r"C:\Links\Discord.lnk"),
            pin(r"C:\Links\File Explorer.lnk"),
            Pin {
                line: true,
                ..Default::default()
            },
            pin(r"C:\Links\Mail.lnk"),
            pin(r"C:\Steam\steam.exe"),
        ];
        let mut helper = window(r"C:\Steam\bin\web.exe", None);
        helper.main = Some(r"C:\steam\steam.exe".into());
        let windows = vec![
            window(r"C:\Discord\app-1.0.2\Discord.exe", Some("discord")),
            window(&explorer().to_uppercase(), None),
            window(r"C:\Brave\brave.exe", Some("Brave")),
            window(r"C:\Brave\brave.exe", Some("brave._crx_mail")),
            window(r"C:\Brave\brave.exe", Some("Brave._crx_news")),
            window(r"C:\a\notes.exe", None),
            window(r"C:\a\notes.exe", None),
            helper,
        ];
        let all = entries(&pins, windows, &Fake);
        let shown: Vec<_> = all.iter().map(|e| (&*e.name, e.windows.len())).collect();
        let wanted = [
            ("Discord", 1),
            ("File Explorer", 1),
            ("", 0),
            ("Mail", 1),
            ("steam", 1),
            ("brave", 1),
            ("brave", 1),
            ("My notes", 2),
        ];
        assert_eq!(shown, wanted);
        assert_eq!(all[2].kind, Kind::Line);
        assert_eq!(all[7].pin, None);
    }

    #[test]
    fn packaged_app_pinned_by_its_program() {
        let program = r"C:\Program Files\WindowsApps\Photos\Photos.exe";
        let mut w = window(program, Some("Photos!App"));
        w.app = r"shell:AppsFolder\Photos!App".into();
        let all = entries(&[pin(program)], vec![w.clone()], &Fake);
        assert_eq!((all.len(), all[0].windows.len()), (1, 1));
        let all = entries(&[], vec![w], &Fake);
        assert_eq!(all[0].icon, r"shell:AppsFolder\Photos!App");
    }
}
