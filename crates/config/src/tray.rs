//! The icons of the notification area kept in the dock (`tray.json`).

use crate::json;

/// None when the text is not such a list.
pub fn read(text: &str) -> Option<Vec<String>> {
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// The text of the file, exactly as HeMiDock writes it.
pub fn write(icons: &[String]) -> String {
    let mut out = String::from("[");
    for (i, icon) in icons.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        json::text(&mut out, icon);
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of the real file, when there is one (it is not in git).
    #[test]
    fn the_real_file_stays_the_same() {
        if let Ok(text) = std::fs::read_to_string(crate::test_folder().join("tray.json")) {
            assert_eq!(write(&read(&text).expect("icons")), text);
        }
        assert_eq!(write(&[]), "[]");
        assert_eq!(read("{}"), None);
    }
}
