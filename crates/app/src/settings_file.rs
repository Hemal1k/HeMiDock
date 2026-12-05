//! The settings file of HeMiDock (Settings → Settings file): an export with the pinned apps of the dock and Start, and
//! the import of one. As PinTransfer of the original: files of the app the pins use go into the file itself, paths in
//! the folder of the app and in the user folder are written relative to them (the user name may differ on another PC).

use crate::start::model::Own;
use config::{Pin, Settings};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const DOCK_KEY: &str = "PinnedDock";
const START_KEY: &str = "PinnedStart";
const START_OWN_KEY: &str = "PinnedStartOwn";
const FILES_KEY: &str = "PinnedFiles";
const OWN: &str = "%HEMIDOCK%";
const HOME: &str = "%USERPROFILE%";
const MAX_FILE: u64 = 4 * 1024 * 1024;
/// Only pictures of an import go into the folder of the app (own icons); never programs, scripts or shortcuts.
const IMAGE_TYPES: [&str; 6] = ["png", "ico", "jpg", "jpeg", "bmp", "gif"];

/// The folders the paths are written relative to.
pub struct Places<'a> {
    /// The folder of the settings (the test copy).
    pub app: Option<&'a Path>,
    pub profile: &'a str,
}

fn under<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let head = path.get(..folder.len() + 1)?;
    (head[..folder.len()].eq_ignore_ascii_case(folder) && head.ends_with('\\'))
        .then(|| &path[folder.len()..])
}

impl Places<'_> {
    fn app(&self) -> Option<String> {
        self.app
            .map(|a| a.to_string_lossy().trim_end_matches('\\').to_string())
    }

    /// A path for another PC; a file of the app is put into `files` too.
    fn portable(&self, path: &str, files: &mut Map<String, Value>) -> String {
        if let Some(app) = self.app()
            && let Some(rest) = under(path, &app)
        {
            let name = format!("{OWN}{rest}");
            let small = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
            if small && let Ok(bytes) = std::fs::read(path) {
                files.insert(name.clone(), Value::String(base64(&bytes)));
            }
            return name;
        }
        match under(path, self.profile.trim_end_matches('\\')) {
            Some(rest) if !self.profile.is_empty() => format!("{HOME}{rest}"),
            _ => path.to_string(),
        }
    }

    /// A path of an import on this PC.
    fn local(&self, path: &str) -> String {
        let starts = |prefix: &str| {
            path.get(..prefix.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
        };
        if starts(OWN)
            && let Some(app) = self.app()
        {
            return format!("{app}{}", &path[OWN.len()..]);
        }
        if starts(HOME) {
            return format!(
                "{}{}",
                self.profile.trim_end_matches('\\'),
                &path[HOME.len()..]
            );
        }
        path.to_string()
    }
}

/// The exported file: the settings, the pins of the dock and Start with their own names and pictures, and the files.
pub fn export(
    s: &Settings,
    pins: &[Pin],
    start: &[String],
    own: &HashMap<String, Own>,
    at: &Places,
) -> String {
    let mut values: Map<String, Value> = serde_json::from_str(&s.to_json()).unwrap_or_default();
    let mut files = Map::new();
    let mut portable = |p: &Option<String>| p.as_ref().map(|p| at.portable(p, &mut files));
    let dock: Vec<Value> = pins
        .iter()
        .map(|p| {
            json!({
                "Path": portable(&p.path), "Arguments": p.arguments, "AppId": p.app_id, "Name": p.name,
                "IconPath": portable(&p.icon_path), "Spacer": p.spacer, "Line": p.line,
            })
        })
        .collect();
    let start: Vec<Value> = start
        .iter()
        .map(|k| Value::String(at.portable(k, &mut files)))
        .collect();
    let mut sorted: Vec<(&String, &Own)> = own.iter().collect();
    sorted.sort_by_key(|o| o.0);
    let own: Map<String, Value> = sorted
        .into_iter()
        .map(|(key, o)| {
            let items: Vec<String> = o.items.iter().map(|i| at.portable(i, &mut files)).collect();
            let look = json!({
                "Name": o.name,
                "IconPath": o.icon.as_ref().map(|i| at.portable(i, &mut files)),
                "Items": (!items.is_empty()).then_some(items),
            });
            (at.portable(key, &mut files), look)
        })
        .collect();
    values.insert(DOCK_KEY.into(), Value::Array(dock));
    values.insert(START_KEY.into(), Value::Array(start));
    values.insert(START_OWN_KEY.into(), Value::Object(own));
    values.insert(FILES_KEY.into(), Value::Object(files));
    serde_json::to_string_pretty(&Value::Object(values)).unwrap_or_default()
}

/// The pins of an export, taken over instead of the current ones.
#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    pub dock: Option<Vec<Pin>>,
    pub start: Option<Vec<String>>,
    pub own: HashMap<String, Own>,
    /// Pictures for the folder of the app.
    pub files: Vec<(PathBuf, Vec<u8>)>,
}

/// The file has pinned apps (an export with them).
pub fn has_pins(v: &Value) -> bool {
    v.get(DOCK_KEY).is_some() || v.get(START_KEY).is_some()
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(String::from)
}

pub fn pins_of(v: &Value, at: &Places) -> Imported {
    let local = |p: Option<String>| p.map(|p| at.local(&p));
    let dock = v.get(DOCK_KEY).and_then(Value::as_array).map(|list| {
        list.iter()
            .map(|p| Pin {
                path: local(text(p, "Path")),
                arguments: text(p, "Arguments"),
                app_id: text(p, "AppId"),
                name: text(p, "Name"),
                icon_path: local(text(p, "IconPath")),
                spacer: p.get("Spacer").and_then(Value::as_bool).unwrap_or(false),
                line: p.get("Line").and_then(Value::as_bool).unwrap_or(false),
            })
            .collect()
    });
    let start = v.get(START_KEY).and_then(Value::as_array).map(|list| {
        list.iter()
            .filter_map(Value::as_str)
            .map(|k| at.local(k))
            .collect()
    });
    let mut own = HashMap::new();
    if let Some(map) = v.get(START_OWN_KEY).and_then(Value::as_object) {
        for (key, look) in map {
            let items = look.get("Items").and_then(Value::as_array);
            let items = items.map_or(vec![], |i| {
                i.iter()
                    .filter_map(Value::as_str)
                    .map(|k| at.local(k))
                    .collect()
            });
            let o = Own {
                name: text(look, "Name"),
                icon: local(text(look, "IconPath")),
                items,
            };
            own.insert(at.local(key).to_lowercase(), o);
        }
    }
    let mut files = vec![];
    if let (Some(map), Some(app)) = (v.get(FILES_KEY).and_then(Value::as_object), at.app()) {
        for (name, data) in map {
            let starts = name
                .get(..OWN.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(OWN));
            let path = PathBuf::from(at.local(name));
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            // only into the folder of the app, whatever the name in the file says
            let inside = !name.contains("..") && under(&path.to_string_lossy(), &app).is_some();
            if starts
                && inside
                && IMAGE_TYPES.contains(&ext.as_str())
                && let Some(bytes) = data.as_str().and_then(unbase64)
            {
                files.push((path, bytes));
            }
        }
    }
    Imported {
        dock,
        start,
        own,
        files,
    }
}

/// What the pins of an import start, one line each: the name and the program or path with its arguments.
pub fn describe(v: &Value, at: &Places) -> String {
    let i = pins_of(v, at);
    let mut lines: Vec<String> = vec![];
    let mut line = |name: Option<&str>, what: &str| {
        if what.trim().is_empty() {
            return;
        }
        let name = name
            .filter(|n| !n.trim().is_empty())
            .map(|n| format!("{n}: "))
            .unwrap_or_default();
        let text = format!("• {name}{what}");
        if !lines.contains(&text) {
            lines.push(text);
        }
    };
    for p in i.dock.iter().flatten().filter(|p| !p.spacer) {
        let what = match &p.app_id {
            Some(id) if !id.is_empty() => format!(r"shell:AppsFolder\{id}"),
            _ => format!(
                "{} {}",
                p.path.as_deref().unwrap_or(""),
                p.arguments.as_deref().unwrap_or("")
            ),
        };
        line(p.name.as_deref(), what.trim());
    }
    for key in i.start.iter().flatten() {
        line(None, key);
    }
    let mut groups: Vec<&Own> = i.own.values().collect();
    groups.sort_by_key(|o| o.name.clone());
    for o in groups {
        for item in &o.items {
            line(o.name.as_deref(), item);
        }
    }
    const MOST: usize = 30;
    if lines.len() > MOST {
        let more = lines.len() - MOST;
        lines.truncate(MOST);
        lines.push(logic::text::t1("… and {0} more", more));
    }
    lines.join("\n")
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(LETTERS[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut out = vec![];
    let (mut n, mut bits) = (0u32, 0);
    for c in text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        let v = LETTERS.iter().position(|l| *l == c)? as u32;
        n = n << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits & 0xFF) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_both_ways() {
        for text in ["", "a", "ab", "abc", "abcd", "Poznámky"] {
            let coded = base64(text.as_bytes());
            assert_eq!(unbase64(&coded).unwrap(), text.as_bytes());
        }
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
    }

    #[test]
    fn pins_go_to_another_pc() {
        let app = Path::new(r"C:\Users\a\AppData\Local\HeMiDock");
        let here = Places {
            app: Some(app),
            profile: r"C:\Users\a",
        };
        let pins = vec![
            Pin {
                path: Some(r"C:\Users\a\Tools\x.exe".into()),
                name: Some("X".into()),
                ..Pin::default()
            },
            Pin {
                spacer: true,
                ..Pin::default()
            },
        ];
        let start = vec![r"C:\Windows\notepad.exe".to_string()];
        let text = export(&Settings::default(), &pins, &start, &HashMap::new(), &here);
        let v: Value = serde_json::from_str(&text).unwrap();
        assert!(has_pins(&v) && v.get("IconSize").is_some());
        assert_eq!(v["PinnedDock"][0]["Path"], r"%USERPROFILE%\Tools\x.exe");
        let there = Places {
            app: Some(Path::new(r"D:\b\HeMiDock")),
            profile: r"D:\b",
        };
        let i = pins_of(&v, &there);
        assert_eq!(
            i.dock.as_ref().unwrap()[0].path.as_deref(),
            Some(r"D:\b\Tools\x.exe")
        );
        assert!(i.dock.unwrap()[1].spacer);
        assert_eq!(i.start.unwrap(), start);
        assert_eq!(
            describe(&v, &there),
            "• X: D:\\b\\Tools\\x.exe\n• C:\\Windows\\notepad.exe"
        );
    }

    #[test]
    fn only_pictures_into_the_folder_of_the_app() {
        let v = json!({ "PinnedFiles": {
            r"%HEMIDOCK%\Icons\a.png": base64(b"png"),
            r"%HEMIDOCK%\run.exe": base64(b"MZ"),
            r"%HEMIDOCK%\..\x.png": base64(b"png"),
            r"C:\Windows\b.png": base64(b"png"),
        }});
        let at = Places {
            app: Some(Path::new(r"C:\app")),
            profile: r"C:\Users\a",
        };
        let files = pins_of(&v, &at).files;
        assert_eq!(
            files,
            [(PathBuf::from(r"C:\app\Icons\a.png"), b"png".to_vec())]
        );
    }
}
