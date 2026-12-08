//! One language for all HeMi apps (`SharedLanguage` of the original): `%AppData%\HeMi\language.txt` holds auto, en or
//! cs. A language picked in any HeMi app is written there and the running apps switch to it at once, without a restart.
//! At the start the shared language wins over the own setting. Only the production build writes the file: it is the
//! real file of all HeMi apps, the test version only reads it.

use std::cell::Cell;
use std::path::PathBuf;
use std::time::SystemTime;
use windows::Win32::Globalization::GetUserDefaultUILanguage;

const KEYS: [&str; 3] = ["auto", "en", "cs"];

thread_local! {
    /// The time of the file when it was last read or written: a change by another app is noticed by it.
    static SEEN: Cell<Option<SystemTime>> = const { Cell::new(None) };
}

fn file() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(r"HeMi\language.txt"))
}

fn modified() -> Option<SystemTime> {
    std::fs::metadata(file()?).ok()?.modified().ok()
}

/// The shared language as the value of the setting (0 automatic, 1 English, 2 Czech), none without the file.
pub fn shared() -> Option<i32> {
    let text = std::fs::read_to_string(file()?).ok()?;
    SEEN.set(modified());
    let key = text.trim().to_ascii_lowercase();
    KEYS.iter().position(|k| *k == key).map(|i| i as i32)
}

/// The texts in Czech for the value of the setting: automatic follows the language of Windows (Czech or Slovak).
pub fn czech(language: i32) -> bool {
    match language {
        1 => false,
        2 => true,
        // SAFETY: a plain call; the low bits are the language.
        _ => matches!(unsafe { GetUserDefaultUILanguage() } & 0x3FF, 0x05 | 0x1B),
    }
}

/// At the start: the language of the texts, the shared one first. Returns the language to keep in the settings.
pub fn start(own: i32) -> i32 {
    let language = match shared() {
        Some(l) => l,
        None => {
            write(own);
            own
        }
    };
    logic::text::set_czech(czech(language));
    language
}

/// The language was changed in the settings: the texts switch at once and the other HeMi apps follow.
pub fn changed(language: i32) {
    logic::text::set_czech(czech(language));
    write(language);
}

/// Written for the other HeMi apps (the production build only).
fn write(language: i32) {
    if !logic::brand::PRODUCTION || shared() == Some(language) {
        return;
    }
    let Some(f) = file() else {
        return;
    };
    if let Some(folder) = f.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let key = KEYS[language.clamp(0, 2) as usize];
    if let Err(e) = std::fs::write(&f, key) {
        crate::diag::error("Shared language", &e.to_string());
    }
    SEEN.set(modified());
}

/// Another HeMi app changed the shared language since the last look (checked once a second): its value.
pub fn poll() -> Option<i32> {
    let now = modified();
    if now.is_none() || now == SEEN.get() {
        return None;
    }
    shared()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_by_the_setting() {
        assert!(!czech(1));
        assert!(czech(2));
        assert_eq!(KEYS[2], "cs");
    }
}
