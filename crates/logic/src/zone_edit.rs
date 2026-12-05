//! The editor of own zone layouts (ZoneEditor of the original): a click divides a zone at the mouse, the lines between
//! zones are dragged; all in shares of the screen, by 1 %, no zone smaller than 5 %.

use crate::zones::{Zone, own_layouts};

/// Steps of 1 %.
pub const SNAP: f64 = 0.01;
/// No zone smaller than 5 %.
pub const SMALLEST: f64 = 0.05;

pub fn snap(v: f64) -> f64 {
    (v / SNAP).round() * SNAP
}

/// The whole screen as one zone.
pub fn whole() -> Vec<Zone> {
    vec![Zone {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    }]
}

/// The zone at a point in shares.
pub fn zone_at(zones: &[Zone], x: f64, y: f64) -> Option<usize> {
    zones
        .iter()
        .position(|z| x >= z.x && x < z.x + z.w && y >= z.y && y < z.y + z.h)
}

/// A line between zones near a point of a picture `w` × `h` (within `grab` of it): its place in shares and whether it
/// is upright (between columns).
pub fn line_at(zones: &[Zone], px: f64, py: f64, w: f64, h: f64, grab: f64) -> Option<(f64, bool)> {
    let (x, y) = (px / w, py / h);
    for z in zones {
        let in_rows = y >= z.y && y <= z.y + z.h;
        let in_columns = x >= z.x && x <= z.x + z.w;
        let (right, bottom) = (z.x + z.w, z.y + z.h);
        if in_rows && right < 0.999 && (px - right * w).abs() <= grab {
            return Some((right, true));
        }
        if in_columns && bottom < 0.999 && (py - bottom * h).abs() <= grab {
            return Some((bottom, false));
        }
    }
    None
}

/// The zone at the point divided there into two columns (`upright`) or rows; None when a part would be too small.
pub fn split(zones: &[Zone], x: f64, y: f64, upright: bool) -> Option<Vec<Zone>> {
    let i = zone_at(zones, x, y)?;
    let z = zones[i];
    let at = snap(if upright { x } else { y });
    let (first, size) = if upright {
        (at - z.x, z.w)
    } else {
        (at - z.y, z.h)
    };
    if first < SMALLEST || size - first < SMALLEST {
        return None;
    }
    let mut out = zones.to_vec();
    if upright {
        out[i].w = first;
        out.push(Zone {
            x: at,
            w: size - first,
            ..z
        });
    } else {
        out[i].h = first;
        out.push(Zone {
            y: at,
            h: size - first,
            ..z
        });
    }
    Some(out)
}

/// The line `(at, upright)` of the zones `before` dragged to `to` (in shares): every zone that ends or starts at it
/// follows; no zone on either side gets smaller than the smallest. Also where the line is now.
pub fn drag(before: &[Zone], line: (f64, bool), to: f64) -> (Vec<Zone>, f64) {
    let (at, upright) = line;
    let mut to = snap(to);
    let start = |z: &Zone| if upright { z.x } else { z.y };
    let size = |z: &Zone| if upright { z.w } else { z.h };
    let starts = |z: &Zone| (start(z) - at).abs() < 0.001;
    let ends = |z: &Zone| (start(z) + size(z) - at).abs() < 0.001;
    for z in before {
        if ends(z) {
            to = to.max(start(z) + SMALLEST);
        }
        if starts(z) {
            to = to.min(start(z) + size(z) - SMALLEST);
        }
    }
    let zones = before
        .iter()
        .map(|z| {
            let mut z = *z;
            let (s, n) = if upright {
                (&mut z.x, &mut z.w)
            } else {
                (&mut z.y, &mut z.h)
            };
            if (*s - at).abs() < 0.001 {
                *n = *s + *n - to;
                *s = to;
            } else if (*s + *n - at).abs() < 0.001 {
                *n = to - *s;
            }
            z
        })
        .collect();
    (zones, to)
}

/// A share as percent with at most two decimals ("0.##").
fn percent(v: f64) -> String {
    let text = format!("{:.2}", v * 100.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

/// The zones as stored: "x,y,w,h;…" in percent.
pub fn store(zones: &[Zone]) -> String {
    zones
        .iter()
        .map(|z| {
            format!(
                "{},{},{},{}",
                percent(z.x),
                percent(z.y),
                percent(z.w),
                percent(z.h)
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn join(layouts: &[(String, String)]) -> String {
    layouts
        .iter()
        .map(|(name, zones)| {
            let name = name.replace(['\t', '\n'], " ");
            format!("{}\t{zones}", name.trim())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The own layout `index` (None = a new one) with its name and zones in `ZoneCustom`; also its `ZoneLayout`.
pub fn put(custom: &str, index: Option<usize>, name: &str, zones: &str) -> (String, i32) {
    let mut layouts = own_layouts(custom);
    let entry = (name.to_string(), zones.to_string());
    let n = match index.filter(|&i| i < layouts.len()) {
        Some(i) => {
            layouts[i] = entry;
            i
        }
        None => {
            layouts.push(entry);
            layouts.len() - 1
        }
    };
    (join(&layouts), 10 + n as i32)
}

/// Removes the own layout `index`; the choice stays on the same layout (or goes to the first one when it was the removed
/// one). The new `ZoneCustom` and `ZoneLayout`.
pub fn remove(custom: &str, layout: i32, index: usize) -> (String, i32) {
    let mut layouts = own_layouts(custom);
    if index >= layouts.len() {
        return (custom.to_string(), layout);
    }
    let chosen = match layout {
        4 => Some(0),
        n if n >= 10 => Some((n - 10) as usize),
        _ => None,
    };
    layouts.remove(index);
    let layout = match chosen {
        Some(c) if c == index => 0,
        Some(c) if c > index => 10 + c as i32 - 1,
        Some(c) => 10 + c as i32,
        None => layout,
    };
    (join(&layouts), layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zones::parse;

    #[test]
    fn divide_drag_and_store() {
        let two = split(&whole(), 0.404, 0.5, true).unwrap();
        assert_eq!(store(&two), "0,0,40,100;40,0,60,100");
        // too near the edge
        assert!(split(&two, 0.02, 0.5, true).is_none());
        let three = split(&two, 0.7, 0.25, false).unwrap();
        assert_eq!(store(&three), "0,0,40,100;40,0,60,25;40,25,60,75");
        let line = line_at(&three, 0.4 * 560.0 + 3.0, 100.0, 560.0, 300.0, 6.0).unwrap();
        assert!(line.1 && (line.0 - 0.4).abs() < 1e-9);
        let (moved, at) = drag(&three, line, 0.333);
        assert!((at - 0.33).abs() < 1e-9);
        assert_eq!(store(&moved), "0,0,33,100;33,0,67,25;33,25,67,75");
        // not past the smallest zone
        let (_, at) = drag(&three, line, 0.99);
        assert!((at - 0.95).abs() < 1e-9);
        assert_eq!(parse(&store(&moved)).len(), 3);
    }

    #[test]
    fn own_layouts_put_and_removed() {
        let (custom, layout) = put("", None, "A\tb", "0,0,50,100;50,0,50,100");
        assert_eq!(
            (custom.as_str(), layout),
            ("A b\t0,0,50,100;50,0,50,100", 10)
        );
        let (custom, layout) = put(&custom, None, "B", "0,0,100,100");
        assert_eq!(layout, 11);
        let (custom, _) = put(&custom, Some(0), "C", "0,0,100,100");
        assert!(custom.starts_with("C\t"));
        assert_eq!(remove(&custom, 11, 0).1, 10);
        assert_eq!(remove(&custom, 10, 0).1, 0);
        assert_eq!(remove(&custom, 2, 0).1, 2);
        assert_eq!(remove(&custom, 11, 0).0, "B\t0,0,100,100");
    }
}
