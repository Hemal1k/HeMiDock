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
    let mut rest = name.chars();
    if length >= 3 && query.chars().all(|q| rest.any(|c| c == q)) {
        return 100;
    }
    if length >= 4 && words().any(|w| typo(w, query)) {
        return 80;
    }
    0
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
            ("chrome", "chorme", 80),
            ("excel", "word", 0),
        ] {
            assert_eq!(score(name, query), wanted, "{name} {query}");
        }
    }
}
