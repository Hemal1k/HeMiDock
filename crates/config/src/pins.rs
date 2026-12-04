//! The pinned apps of the dock (`pinned.json`).

use crate::json;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pin {
    pub path: Option<String>,
    pub arguments: Option<String>,
    /// The app id of a packaged app.
    pub app_id: Option<String>,
    pub name: Option<String>,
    /// An own picture.
    pub icon_path: Option<String>,
    /// An empty place between icons.
    pub spacer: bool,
    /// A line between icons.
    pub line: bool,
}

impl Pin {
    /// None when the text is not a list of pins.
    pub fn read_all(text: &str) -> Option<Vec<Pin>> {
        let list: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
        let read = |p: &Value| {
            let text = |k: &str| p[k].as_str().map(String::from);
            let on = |k: &str| p[k].as_bool().unwrap_or(false);
            Pin {
                path: text("Path"),
                arguments: text("Arguments"),
                app_id: text("AppId"),
                name: text("Name"),
                icon_path: text("IconPath"),
                spacer: on("Spacer"),
                line: on("Line"),
            }
        };
        Some(list.as_array()?.iter().map(read).collect())
    }

    /// The text of the file, exactly as HeMiDock writes it.
    pub fn write_all(pins: &[Pin]) -> String {
        let mut out = String::from("[");
        for p in pins {
            json::line(&mut out, 1);
            out.push('{');
            for (name, value) in [
                ("Path", &p.path),
                ("Arguments", &p.arguments),
                ("AppId", &p.app_id),
                ("Name", &p.name),
                ("IconPath", &p.icon_path),
            ] {
                json::key(&mut out, name, 2);
                match value {
                    Some(v) => json::text(&mut out, v),
                    None => out.push_str("null"),
                }
            }
            for (name, on) in [("Spacer", p.spacer), ("Line", p.line)] {
                json::key(&mut out, name, 2);
                out.push_str(if on { "true" } else { "false" });
            }
            json::close(&mut out, '}', 1);
        }
        json::close(&mut out, ']', 0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of the real file, when there is one (it is not in git).
    #[test]
    fn the_real_file_stays_the_same() {
        let file = crate::test_folder().join("pinned.json");
        if let Ok(text) = std::fs::read_to_string(file) {
            let pins = Pin::read_all(&text).expect("pins");
            assert_eq!(Pin::write_all(&pins), text);
        }
    }

    #[test]
    fn empty_and_wrong_files() {
        assert_eq!(Pin::read_all("[]"), Some(vec![]));
        assert_eq!(Pin::write_all(&[]), "[]");
        assert_eq!(Pin::read_all("{}"), None);
    }
}
