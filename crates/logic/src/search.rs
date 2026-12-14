//! How well a name fits what the user types.

/// Small letters without accents: "cafe" finds "Café".
pub fn simple(text: &str) -> String {
    let mark = |c: &char| !('\u{300}'..='\u{36F}').contains(c);
    let lower = text.chars().flat_map(char::to_lowercase).filter(mark);
    lower
        .map(|c| if c.is_ascii() { c } else { plain(c) })
        .collect()
}

/// The letter under the accent.
fn plain(c: char) -> char {
    const LETTERS: [(char, &str); 25] = [
        ('a', "àáâãäåāăąǎǟǡǻȁȃȧḁạảấầẩẫậắằẳẵặ"),
        ('b', "ḃḅḇ"),
        ('c', "çćĉċčḉ"),
        ('d', "ďḋḍḏḑḓ"),
        ('e', "èéêëēĕėęěȅȇȩḕḗḙḛḝẹẻẽếềểễệ"),
        ('f', "ḟ"),
        ('g', "ĝğġģǧǵḡ"),
        ('h', "ĥȟḣḥḧḩḫẖ"),
        ('i', "ìíîïĩīĭįǐȉȋḭḯỉị"),
        ('j', "ĵǰ"),
        ('k', "ķǩḱḳḵ"),
        ('l', "ĺļľḷḹḻḽ"),
        ('m', "ḿṁṃ"),
        ('n', "ñńņňǹṅṇṉṋ"),
        ('o', "òóôõöōŏőơǒǫǭȍȏȫȭȯȱṍṏṑṓọỏốồổỗộớờởỡợ"),
        ('p', "ṕṗ"),
        ('r', "ŕŗřȑȓṙṛṝṟ"),
        ('s', "śŝşšșṡṣṥṧṩ"),
        ('t', "ţťțṫṭṯṱẗ"),
        ('u', "ùúûüũūŭůűųưǔǖǘǚǜȕȗṳṵṷṹṻụủứừửữự"),
        ('v', "ṽṿ"),
        ('w', "ŵẁẃẅẇẉẘ"),
        ('x', "ẋẍ"),
        ('y', "ýÿŷȳẏẙỳỵỷỹ"),
        ('z', "źżžẑẓẕ"),
    ];
    let found = LETTERS.iter().find(|(_, all)| all.contains(c));
    found.map_or(c, |(letter, _)| *letter)
}

/// Both texts through `simple`. 0 = it does not fit.
pub fn score(name: &str, query: &str) -> u32 {
    let length = query.chars().count();
    let words = || name.split([' ', '-', '_', '.', '(', ')', ':', '&', '/', '\\']);
    if name == query {
        return 1000;
    }
    if name.starts_with(query) {
        return 800;
    }
    if words().any(|w| w.starts_with(query)) {
        return 600;
    }
    if name.contains(query) {
        return 400;
    }
    // "vs" finds Visual Studio
    let first: String = words().filter_map(|w| w.chars().next()).collect();
    if length >= 2 && first.starts_with(query) {
        return 300;
    }
    // the letters in their order, close together ("ntp" finds Notepad): spread over a long name they fit by chance
    if length >= 3 && close_letters(name, query) {
        return 100;
    }
    if length >= 4 && words().any(|w| typo(w, query)) {
        return 80;
    }
    0
}

/// The letters of `query` in their order within a part of `name` at most three times as long as `query`.
fn close_letters(name: &str, query: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    let query: Vec<char> = query.chars().collect();
    let most = query.len() * 3;
    (0..name.len())
        .filter(|&i| name[i] == query[0])
        .any(|start| {
            let mut at = start;
            for &q in &query[1..] {
                match name[at + 1..].iter().position(|&c| c == q) {
                    Some(p) => at += 1 + p,
                    None => return false,
                }
            }
            at + 1 - start <= most
        })
}

/// Words of apps hardly anyone looks for: SDK and developer tools, uninstallers, help, readme and web links.
const MINOR_WORDS: &[&str] = &[
    "Application Verifier",
    "Windows Kits",
    "Windows SDK",
    "WinDbg",
    "Debuggable Package",
    "Developer Command Prompt",
    "Developer PowerShell",
    "Native Tools Command Prompt",
    "Cross Tools Command Prompt",
    "Debugging Tools",
    "Windows Performance",
    "Windows App Cert",
    "App Certification Kit",
    "Uninstall",
    "Odinstal",
    "Readme",
    "Read me",
    "Release Notes",
    "Documentation",
    "Dokumentace",
    "Help",
    "Nápověda",
    "Manual",
    "Website",
    "Web site",
    "License",
    "Licence",
    "Changelog",
    "What's New",
    "Support",
    "Podpora",
    "Tools for Unity",
    "Recovery Media",
    "Character Map Help",
];

/// An app found, but after the real ones: a developer tool, an uninstaller, help, a readme or a web link.
pub fn minor(name: &str, key: &str, exe: Option<&str>) -> bool {
    let lower = |s: &str| s.to_lowercase();
    let (name, key, exe) = (lower(name), lower(key), exe.map(lower));
    let has = |w: &&str| {
        let w = lower(w);
        name.contains(&w) || key.contains(&w) || exe.as_ref().is_some_and(|e| e.contains(&w))
    };
    MINOR_WORDS.iter().any(has)
        || [".url", ".chm", ".txt", ".pdf", ".htm", ".html"]
            .iter()
            .any(|e| key.ends_with(e))
}

/// Other names of an app than the one shown: the name of its shortcut file (English in a translated Windows: "Disk
/// Cleanup"), the name of its program ("cleanmgr") and the short name of a Store app ("Photos").
pub fn other_names(name: &str, key: &str, exe: Option<&str>) -> Vec<String> {
    let stem = |p: &str| {
        let file = p.rsplit(['\\', '/']).next().unwrap_or(p);
        file.rsplit_once('.').map_or(file, |(s, _)| s).to_string()
    };
    let mut names = vec![];
    const APPS: &str = "shell:appsfolder\\";
    if key.to_lowercase().starts_with(APPS) {
        let rel = &key[APPS.len()..];
        if rel.contains('\\') {
            names.push(stem(rel));
        } else if let Some((id, _)) = rel.split_once('!') {
            // Microsoft.Windows.Photos_8wekyb3d8bbwe!App
            let family = id.split('_').next().unwrap_or(id);
            names.push(family.rsplit('.').next().unwrap_or(family).to_string());
        }
    }
    if let Some(exe) = exe {
        names.push(stem(exe));
    }
    let mut seen: Vec<String> = vec![];
    names.retain(|n| {
        let l = n.to_lowercase();
        let keep = n.chars().count() > 1 && l != name.to_lowercase() && !seen.contains(&l);
        seen.push(l);
        keep
    });
    names
}

/// One wrong, missing, extra or swapped letter in the beginning of the word, two in longer ones.
fn typo(word: &str, query: &str) -> bool {
    let q: Vec<char> = query.chars().collect();
    let allowed = if q.len() >= 7 { 2 } else { 1 };
    let w: Vec<char> = word.chars().take(q.len()).collect();
    if w.len() + allowed < q.len() {
        return false;
    }
    let mut d = vec![vec![0; q.len() + 1]; w.len() + 1];
    for i in 0..=w.len() {
        for j in 0..=q.len() {
            d[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let change = d[i - 1][j - 1] + usize::from(w[i - 1] != q[j - 1]);
                let best = change.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
                if i > 1 && j > 1 && w[i - 1] == q[j - 2] && w[i - 2] == q[j - 1] {
                    best.min(d[i - 2][j - 2] + 1)
                } else {
                    best
                }
            };
        }
    }
    d[w.len()][q.len()] <= allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minor_apps_and_other_names() {
        assert!(minor("Uninstall Foo", r"C:\x.lnk", None));
        assert!(minor("Foo site", r"C:\Foo.url", None));
        assert!(!minor(
            "Visual Studio Code",
            r"C:\code.lnk",
            Some(r"C:\Code.exe")
        ));
        assert_eq!(
            other_names(
                "Vyčištění disku",
                r"shell:AppsFolder\Windows Tools\Disk Cleanup.lnk",
                Some(r"C:\Windows\cleanmgr.exe")
            ),
            ["Disk Cleanup", "cleanmgr"]
        );
        assert_eq!(
            other_names(
                "Fotky",
                r"shell:AppsFolder\Microsoft.Windows.Photos_8wekyb3d8bbwe!App",
                None
            ),
            ["Photos"]
        );
        assert!(other_names("Code", "x", Some(r"C:\code.exe")).is_empty());
    }

    #[test]
    fn letters_without_accents() {
        assert_eq!(simple("Příliš ŽLUŤOUČKÝ kůň"), "prilis zlutoucky kun");
        assert_eq!(simple("Cafe\u{301} Größe Łódź"), "cafe große łodz");
    }

    #[test]
    fn better_names_come_first() {
        for (name, query, wanted) in [
            ("word", "word", 1000),
            ("wordpad", "word", 800),
            ("microsoft word", "word", 600),
            ("password", "word", 400),
            ("visual studio", "vs", 300),
            ("notepad", "ntp", 100),
            ("windows security center", "winver", 0),
            ("chrome", "chorme", 80),
            ("excel", "word", 0),
        ] {
            assert_eq!(score(name, query), wanted, "{name} {query}");
        }
    }
}
