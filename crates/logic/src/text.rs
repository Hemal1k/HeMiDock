//! Texts in the language of the user. The English text is the key.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

static CZECH: AtomicBool = AtomicBool::new(false);

/// A line for each text: English, a tab, Czech.
static CS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    let lines = include_str!("cs.txt").lines();
    lines.filter_map(|l| l.split_once('\t')).collect()
});

pub fn set_czech(on: bool) {
    CZECH.store(on, Ordering::Relaxed);
}

pub fn is_czech() -> bool {
    CZECH.load(Ordering::Relaxed)
}

/// English when there is no translation.
pub fn t(english: &'static str) -> &'static str {
    if CZECH.load(Ordering::Relaxed) {
        CS.get(english).copied().unwrap_or(english)
    } else {
        english
    }
}

/// With `value` in place of `{0}`.
pub fn t1(english: &'static str, value: impl ToString) -> String {
    t(english).replace("{0}", &value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn czech_texts() {
        assert_eq!(t("Open"), "Open");
        set_czech(true);
        assert_eq!(t("Open"), "Otevřít");
        assert_eq!(t1("Close all windows ({0})", 3), "Zavřít všechna okna (3)");
        assert_eq!(t("No such text"), "No such text");
        set_czech(false);
        assert_eq!(CS.len(), include_str!("cs.txt").lines().count());
        for (en, cs) in CS.iter() {
            assert_eq!(en.contains("{0}"), cs.contains("{0}"), "{en}");
        }
    }
}
