//! `workspaces.json`: the open apps and the places of their windows under a name (WindowManager of the original).

use serde_json::{Map, Value, json};

/// A window of a workspace: its program and its place on the screen, in pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub path: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub max: bool,
}

pub type Workspaces = Vec<(String, Vec<Place>)>;

/// The workspaces in their order; nothing from a file that is not one.
pub fn read(text: &str) -> Workspaces {
    let text = text.trim_start_matches('\u{feff}');
    let Ok(Value::Object(all)) = serde_json::from_str(text) else {
        return vec![];
    };
    let number = |p: &Value, k: &str| p.get(k).and_then(Value::as_i64).unwrap_or(0) as i32;
    all.into_iter()
        .map(|(name, places)| {
            let list = places.as_array().map_or(vec![], |list| {
                list.iter()
                    .filter_map(|p| {
                        Some(Place {
                            path: p.get("Path")?.as_str()?.to_string(),
                            x: number(p, "X"),
                            y: number(p, "Y"),
                            w: number(p, "W"),
                            h: number(p, "H"),
                            max: p.get("Max").and_then(Value::as_bool).unwrap_or(false),
                        })
                    })
                    .collect()
            });
            (name, list)
        })
        .collect()
}

/// The text of the file, in one line as HeMiDock writes it.
pub fn write(all: &Workspaces) -> String {
    let mut map = Map::new();
    for (name, places) in all {
        let list: Vec<Value> = places
            .iter()
            .map(
                |p| json!({ "Path": p.path, "X": p.x, "Y": p.y, "W": p.w, "H": p.h, "Max": p.max }),
            )
            .collect();
        map.insert(name.clone(), Value::Array(list));
    }
    Value::Object(map).to_string()
}

/// `name` with these places: in its place when it is there, else at the end.
pub fn put(all: &mut Workspaces, name: &str, places: Vec<Place>) {
    match all.iter_mut().find(|w| w.0 == name) {
        Some(w) => w.1 = places,
        None => all.push((name.to_string(), places)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_in_order() {
        let text =
            r#"{"Práce":[{"Path":"C:\\a.exe","X":-8,"Y":0,"W":800,"H":600,"Max":true}],"B":[]}"#;
        let mut all = read(text);
        assert_eq!(all[0].0, "Práce");
        assert_eq!(all[0].1[0].x, -8);
        assert!(all[0].1[0].max);
        assert_eq!(write(&all), text);
        put(&mut all, "A", vec![]);
        put(&mut all, "Práce", vec![]);
        let names: Vec<&str> = all.iter().map(|w| w.0.as_str()).collect();
        assert_eq!(names, ["Práce", "B", "A"]);
        assert!(read("[1]").is_empty());
    }
}
