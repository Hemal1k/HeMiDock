//! The system controls the search finds (`QuickControls` of the original): "wifi" gives its switch, "lock" the action.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Slider,
    Toggle,
    Choice,
    Action,
}

pub struct Control {
    pub id: &'static str,
    /// In English, shown through the translation.
    pub name: &'static str,
    pub glyph: char,
    pub kind: Kind,
    /// What finds it, in both languages, "|" between them, without accents.
    pub keywords: &'static str,
    /// Runs only after a second Enter (Restart, Shut down).
    pub confirm: bool,
}

const fn c(
    id: &'static str,
    name: &'static str,
    glyph: char,
    kind: Kind,
    keywords: &'static str,
    confirm: bool,
) -> Control {
    Control {
        id,
        name,
        glyph,
        kind,
        keywords,
        confirm,
    }
}

#[rustfmt::skip]
pub const ALL: &[Control] = &[
    c("volume", "Volume", '\u{E767}', Kind::Slider, "volume|sound|hlasitost|zvuk|hlas", false),
    c("brightness", "Brightness", '\u{E706}', Kind::Slider, "brightness|display|jas|displej", false),
    c("mute", "Mute the sound", '\u{E74F}', Kind::Toggle, "mute|sound|volume|ztlumit|zvuk|hlasitost", false),
    c("wifi", "Wi-Fi", '\u{E701}', Kind::Toggle, "wifi|wi-fi|wlan|wireless|sit|bezdratova", false),
    c("bluetooth", "Bluetooth", '\u{E702}', Kind::Toggle, "bluetooth|bt", false),
    c("airplane", "Airplane mode", '\u{E709}', Kind::Toggle, "airplane|flight|letadlo|rezim v letadle", false),
    c("dnd", "Do not disturb", '\u{E708}', Kind::Toggle, "do not disturb|dnd|focus|notifications|nerusit|oznameni", false),
    c("dark", "Dark mode", '\u{E793}', Kind::Toggle, "dark mode|dark|theme|light|tmavy rezim|tmavy|svetly|motiv", false),
    c("awake", "Sleep and shutdown", '\u{E7E8}', Kind::Toggle, "sleep and shutdown|spanek a vypnuti|spanek|sleep|scheduled shutdown|shutdown timer|planovane vypnuti|vypnuti|keep awake|awake|caffeine|no sleep|nespat|udrzet vzhuru|vzhuru", false),
    c("mic", "Mute the microphone", '\u{E720}', Kind::Toggle, "microphone|mic|mute|mikrofon|ztlumit", false),
    c("saver", "Battery saver", '\u{EBB4}', Kind::Toggle, "battery saver|energy saver|battery|uspora baterie|uspora energie|baterie", false),
    c("power", "Power mode", '\u{EC48}', Kind::Choice, "power mode|performance|efficiency|balanced|rezim napajeni|napajeni|vykon|usporny|vyvazeny", false),
    c("output", "Sound output", '\u{E7F5}', Kind::Choice, "sound output|output|speakers|headphones|audio device|zvukovy vystup|vystup|reproduktory|sluchatka|zvukove zarizeni", false),
    c("lock", "Lock", '\u{E72E}', Kind::Action, "lock|zamknout|zamek", false),
    c("sleep", "Sleep", '\u{E708}', Kind::Action, "sleep|suspend|uspat|spanek", false),
    c("signout", "Sign out", '\u{E7E8}', Kind::Action, "sign out|log off|logout|odhlasit", false),
    c("restart", "Restart", '\u{E777}', Kind::Action, "restart|reboot|restartovat", true),
    c("shutdown", "Shut down", '\u{E7E8}', Kind::Action, "shut down|shutdown|power off|vypnout pc|vypnout pocitac|vypnout", true),
    c("bin", "Empty the Recycle Bin", '\u{E74D}', Kind::Action, "empty recycle bin|recycle bin|bin|trash|vysypat kos|kos", false),
    c("screenshot", "Screenshot", '\u{E722}', Kind::Action, "screenshot|snip|print screen|snimek obrazovky|snimek|vystrizek", false),
    c("clipboard", "Clear the clipboard history", '\u{E77F}', Kind::Action, "clear clipboard|clipboard|vymazat schranku|schranka|historie schranky", false),
];

/// Whether the keywords find it: a word that starts with the text, or a longer text that names one (4 letters at
/// least). `text` through `search::simple`.
pub fn finds(keywords: &str, text: &str) -> bool {
    if text.chars().count() < 2 {
        return false;
    }
    let words = || keywords.split('|');
    words().any(|w| w.starts_with(text) || w.split(' ').any(|p| p.starts_with(text)))
        || words().any(|w| {
            w.chars().count() >= 4 && text.chars().count() > w.chars().count() && text.contains(w)
        })
}

/// The controls the text finds, in their order.
pub fn find(text: &str) -> Vec<&'static Control> {
    ALL.iter().filter(|c| finds(c.keywords, text)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_find_controls() {
        let ids = |t: &str| find(t).iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids("wifi"), ["wifi"]);
        assert!(ids("zamk").contains(&"lock"));
        assert!(ids("vypnout pocitac hned").contains(&"shutdown"));
        assert!(ids("x").is_empty());
        assert!(finds("workspace|pracovni prostor|prace", "prac"));
    }
}
