//! Window zones: parts of the work area of a monitor a dragged window falls into.

/// A part of the work area, in shares of it (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

const fn z(x: f64, y: f64, w: f64, h: f64) -> Zone {
    Zone { x, y, w, h }
}

impl Zone {
    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// The names of the ready-made layouts in the order of the choice in the settings.
pub const NAMES: [&str; 5] = [
    "Two columns",
    "Three columns",
    "Four quarters",
    "Large on the left, two on the right",
    "Large on the right, two on the left",
];

/// Own zones: x,y,width,height in percent, separated by ;.
pub fn parse(stored: &str) -> Vec<Zone> {
    let mut list = vec![];
    for part in stored.split(';').filter(|p| !p.is_empty()) {
        let v: Vec<f64> = part
            .split(',')
            .map(|x| x.trim().parse::<f64>().map_or(-1.0, |d| d / 100.0))
            .collect();
        if v.len() == 4 && v.iter().all(|&x| x >= 0.0) && v[2] > 0.0 && v[3] > 0.0 {
            list.push(z(v[0], v[1], v[2], v[3]));
        }
    }
    list
}

/// The own layouts of `ZoneCustom`: one per line, "name TAB zones"; earlier versions had only the zones.
pub fn own_layouts(custom: &str) -> Vec<(String, String)> {
    custom
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|line| match line.split('\t').collect::<Vec<_>>()[..] {
            [name, zones] => (name.to_string(), zones.to_string()),
            _ => (String::new(), line.to_string()),
        })
        .filter(|(_, zones)| !zones.is_empty())
        .collect()
}

/// The own layout chosen by `ZoneLayout` (4 = the one own layout of earlier versions), else None.
fn own_number(layout: i32) -> Option<usize> {
    match layout {
        4 => Some(0),
        n if n >= 10 => Some((n - 10) as usize),
        _ => None,
    }
}

/// The zones of `ZoneLayout` and `ZoneCustom`.
pub fn layout(layout: i32, custom: &str) -> Vec<Zone> {
    let own = own_number(layout)
        .and_then(|n| own_layouts(custom).into_iter().nth(n))
        .map(|(_, zones)| parse(&zones))
        .filter(|z| !z.is_empty());
    if let Some(own) = own {
        return own;
    }
    let third = 1.0 / 3.0;
    match layout {
        1 => vec![
            z(0.0, 0.0, third, 1.0),
            z(third, 0.0, third, 1.0),
            z(2.0 * third, 0.0, third, 1.0),
        ],
        2 => vec![
            z(0.0, 0.0, 0.5, 0.5),
            z(0.5, 0.0, 0.5, 0.5),
            z(0.0, 0.5, 0.5, 0.5),
            z(0.5, 0.5, 0.5, 0.5),
        ],
        3 => vec![
            z(0.0, 0.0, 2.0 * third, 1.0),
            z(2.0 * third, 0.0, third, 0.5),
            z(2.0 * third, 0.5, third, 0.5),
        ],
        5 => vec![
            z(0.0, 0.0, third, 0.5),
            z(0.0, 0.5, third, 0.5),
            z(third, 0.0, 2.0 * third, 1.0),
        ],
        _ => vec![z(0.0, 0.0, 0.5, 1.0), z(0.5, 0.0, 0.5, 1.0)],
    }
}

/// The zone at a place of the work area given in shares of it (outside it: the nearest edge).
pub fn zone_at(zones: &[Zone], x: f64, y: f64) -> Option<usize> {
    let (x, y) = (x.clamp(0.0, 0.999), y.clamp(0.0, 0.999));
    zones.iter().position(|z| z.contains(x, y))
}

/// The choice in the settings for a `ZoneLayout`: the ready-made ones, then the own ones.
pub fn choice_of(layout: i32) -> usize {
    match own_number(layout) {
        Some(own) => NAMES.len() + own,
        None if layout == 5 => 4,
        None => layout.max(0) as usize,
    }
}

/// The `ZoneLayout` of a choice.
pub fn layout_of(choice: usize) -> i32 {
    match choice {
        c if c >= NAMES.len() => 10 + (c - NAMES.len()) as i32,
        4 => 5,
        c => c as i32,
    }
}

/// The next layout of the shortcut "Switch the zone layout", with its name.
pub fn next(layout: i32, custom: &str) -> (i32, String) {
    let own = own_layouts(custom);
    let count = NAMES.len() + own.len();
    let choice = (choice_of(layout) + 1) % count;
    let name = match choice.checked_sub(NAMES.len()) {
        Some(n) => {
            let name = &own[n].0;
            if name.is_empty() {
                "Custom".into()
            } else {
                name.clone()
            }
        }
        None => NAMES[choice].into(),
    };
    (layout_of(choice), name)
}

/// The place of a rule for an app: maximized instead of a zone.
pub const MAXIMIZED: &str = "max";

/// Where the windows of apps open (`AppRules`, "chrome.exe=1|code.exe=max"): program and place, in their order; the
/// names of the programs without regard to case, a later one wins.
pub fn rules(stored: &str) -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = vec![];
    for part in stored.split('|').filter(|p| !p.is_empty()) {
        let Some(eq) = part.find('=').filter(|&eq| eq > 0) else {
            continue;
        };
        let (exe, place) = (&part[..eq], &part[eq + 1..]);
        match list.iter_mut().find(|r| r.0.eq_ignore_ascii_case(exe)) {
            Some(rule) => rule.1 = place.to_string(),
            None => list.push((exe.to_string(), place.to_string())),
        }
    }
    list
}

/// The rules with the place of `exe` set, or its rule gone (None).
pub fn set_rule(stored: &str, exe: &str, place: Option<&str>) -> String {
    let mut list = rules(stored);
    let at = list.iter().position(|r| r.0.eq_ignore_ascii_case(exe));
    match (at, place) {
        (Some(i), Some(p)) => list[i].1 = p.to_string(),
        (None, Some(p)) => list.push((exe.to_string(), p.to_string())),
        (Some(i), None) => {
            list.remove(i);
        }
        (None, None) => {}
    }
    let parts: Vec<String> = list.iter().map(|(e, p)| format!("{e}={p}")).collect();
    parts.join("|")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_made_and_own() {
        assert_eq!(layout(0, "").len(), 2);
        assert_eq!(layout(2, "").len(), 4);
        assert_eq!(layout(5, "")[2], z(1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0));
        let custom = "Mine\t0,0,25,100;25,0,75,100\n50,0,50,100";
        assert_eq!(
            layout(10, custom),
            vec![z(0.0, 0.0, 0.25, 1.0), z(0.25, 0.0, 0.75, 1.0)]
        );
        assert_eq!(layout(4, custom).len(), 2);
        assert_eq!(layout(11, custom), vec![z(0.5, 0.0, 0.5, 1.0)]);
        // a missing own layout: two columns
        assert_eq!(layout(15, custom).len(), 2);
        assert_eq!(parse("1,2,x,4;0,0,10,10").len(), 1);
    }

    #[test]
    fn the_zone_under_the_mouse() {
        let zones = layout(2, "");
        assert_eq!(zone_at(&zones, 0.7, 0.2), Some(1));
        assert_eq!(zone_at(&zones, 1.5, 1.2), Some(3));
        assert_eq!(zone_at(&zones, -0.1, 0.6), Some(2));
    }

    #[test]
    fn the_next_layout() {
        assert_eq!(next(0, ""), (1, "Three columns".into()));
        assert_eq!(
            next(3, ""),
            (5, "Large on the right, two on the left".into())
        );
        assert_eq!(next(5, ""), (0, "Two columns".into()));
        assert_eq!(next(5, "A\t0,0,50,100"), (10, "A".into()));
        assert_eq!(next(10, "A\t0,0,50,100"), (0, "Two columns".into()));
    }

    #[test]
    fn rules_for_apps() {
        let stored = "chrome.exe=1|code.exe=max|=2|bad|Chrome.exe=0";
        assert_eq!(
            rules(stored),
            [
                ("chrome.exe".into(), "0".into()),
                ("code.exe".into(), MAXIMIZED.into())
            ]
        );
        assert_eq!(
            set_rule(stored, "CODE.EXE", Some("2")),
            "chrome.exe=0|code.exe=2"
        );
        assert_eq!(set_rule(stored, "chrome.exe", None), "code.exe=max");
        assert_eq!(set_rule("", "a.exe", Some("0")), "a.exe=0");
    }
}
