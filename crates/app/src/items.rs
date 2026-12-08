//! Lists of items in groups that the settings show, hide and order: the menu of the Start button, the power items and
//! the side column of Start. Stored as in HeMiDock: the hidden ids joined by '|', the order as groups "a|b;c|d".

/// The menu of the Start button (right click, Win + X) without the power items: the tools, more tools, Desktop.
pub const MENU: [&[&str]; 3] = [
    &[
        "Installed apps",
        "Power options",
        "Event Viewer",
        "System",
        "Device Manager",
        "Network connections",
        "Disk Management",
        "Computer Management",
        "Terminal",
        "Terminal (Admin)",
    ],
    &["Task Manager", "Settings", "File Explorer", "Search", "Run"],
    &["Desktop"],
];

/// The ids of a list joined by '|', without empty ones.
pub fn split(list: &str) -> Vec<&str> {
    list.split('|').filter(|s| !s.is_empty()).collect()
}

/// The hidden list with the item shown or hidden.
pub fn with_shown(list: &str, id: &str, shown: bool) -> String {
    let mut hidden: Vec<&str> = split(list).into_iter().filter(|h| *h != id).collect();
    if !shown {
        hidden.push(id);
    }
    hidden.join("|")
}

/// The groups in the stored order: an item stays in its group, items not in the stored order come after the others.
pub fn ordered(groups: &[&[&'static str]], stored: &str) -> Vec<Vec<&'static str>> {
    let order: Vec<Vec<&str>> = stored.split(';').map(split).collect();
    groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let mut sorted: Vec<&'static str> = vec![];
            for want in order.get(i).map_or(&[][..], Vec::as_slice) {
                if let Some(&id) = group.iter().find(|id| *id == want)
                    && !sorted.contains(&id)
                {
                    sorted.push(id);
                }
            }
            let rest: Vec<&'static str> = group
                .iter()
                .copied()
                .filter(|id| !sorted.contains(id))
                .collect();
            sorted.extend(rest);
            sorted
        })
        .collect()
}

/// The stored order with one item moved by `delta` places inside its group.
pub fn moved(groups: &[&[&'static str]], stored: &str, id: &str, delta: isize) -> String {
    let mut all = ordered(groups, stored);
    if let Some(group) = all.iter_mut().find(|g| g.contains(&id)) {
        let i = group.iter().position(|x| *x == id).unwrap_or_default();
        let j = i as isize + delta;
        if j >= 0 && (j as usize) < group.len() {
            group.swap(i, j as usize);
        }
    }
    let groups: Vec<String> = all.iter().map(|g| g.join("|")).collect();
    groups.join(";")
}

/// The groups as stored with the mouse, where items may move between the groups (the side column of Start); items not
/// in the stored order stay in their default group.
pub fn regrouped(groups: &[&[&'static str]], stored: &str) -> Vec<Vec<&'static str>> {
    let all: Vec<&'static str> = groups.concat();
    let mut placed: Vec<&'static str> = vec![];
    let mut out: Vec<Vec<&'static str>> = stored
        .split(';')
        .filter(|g| !g.is_empty())
        .map(|g| {
            let mut group = vec![];
            for id in g.split('|') {
                if let Some(&known) = all.iter().find(|a| **a == id)
                    && !placed.contains(&known)
                {
                    placed.push(known);
                    group.push(known);
                }
            }
            group
        })
        .collect();
    while out.len() < groups.len() {
        out.push(vec![]);
    }
    for (i, group) in groups.iter().enumerate() {
        for id in group.iter().filter(|id| !placed.contains(id)) {
            out[i].push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUPS: [&[&str]; 2] = [&["a", "b", "c"], &["d", "e"]];

    #[test]
    fn order_and_moves() {
        assert_eq!(ordered(&GROUPS, ""), [vec!["a", "b", "c"], vec!["d", "e"]]);
        assert_eq!(
            ordered(&GROUPS, "c|x|a;e"),
            [vec!["c", "a", "b"], vec!["e", "d"]]
        );
        let once = moved(&GROUPS, "", "b", -1);
        assert_eq!(once, "b|a|c;d|e");
        assert_eq!(moved(&GROUPS, &once, "b", -1), once);
        assert_eq!(moved(&GROUPS, "", "e", -1), "a|b|c;e|d");
    }

    #[test]
    fn hidden_and_regrouped() {
        assert_eq!(with_shown("a|b", "c", false), "a|b|c");
        assert_eq!(with_shown("a|b|c", "b", true), "a|c");
        assert_eq!(with_shown("", "a", true), "");
        assert_eq!(
            regrouped(&GROUPS, "d|a;;"),
            [vec!["d", "a", "b", "c"], vec!["e"]]
        );
        assert_eq!(
            regrouped(&GROUPS, "b;c|e"),
            [vec!["b", "a"], vec!["c", "e", "d"]]
        );
    }
}
