//! The weather of a chosen city among the status icons, from the free service Open-Meteo (only while it is switched on),
//! as Weather of the original: the place is looked up once for each city, the weather every 30 minutes.

use logic::text::{t, t1};
use serde_json::Value;

/// The line of the weather now for the settings (empty before it came).
static TIP: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn tip() -> String {
    TIP.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

pub fn set_tip(text: &str) {
    *TIP.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = text.to_string();
}

/// What the status icons show: the sign and "12 °C", and the line of the tooltip and the settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weather {
    pub glyph: Option<char>,
    pub text: String,
    pub tip: String,
}

/// "Praha, Hlavní město Praha, Česko" and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub label: String,
    pub lat: f64,
    pub lon: f64,
}

/// The places of the answer of the geocoding, each label once.
fn places(text: &str) -> Vec<Place> {
    let Ok(json) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    let mut list: Vec<Place> = vec![];
    for r in json["results"].as_array().into_iter().flatten() {
        let part = |key: &str| r[key].as_str().map(str::trim).filter(|p| !p.is_empty());
        let mut parts: Vec<&str> = vec![];
        for p in ["name", "admin1", "country"].into_iter().filter_map(part) {
            if !parts.contains(&p) {
                parts.push(p);
            }
        }
        let label = parts.join(", ");
        let (Some(lat), Some(lon)) = (r["latitude"].as_f64(), r["longitude"].as_f64()) else {
            continue;
        };
        if !list.iter().any(|p| p.label == label) {
            list.push(Place { label, lat, lon });
        }
    }
    list
}

/// Places whose name starts with the text, in the language of the app. Waits for the service: not on the thread of the
/// windows.
pub fn search(name: &str, count: usize) -> Vec<Place> {
    let name = name.trim();
    if name.chars().count() < 2 {
        return vec![];
    }
    let language = if logic::text::is_czech() { "cs" } else { "en" };
    let escaped = name
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect::<String>();
    let address = format!(
        "https://geocoding-api.open-meteo.com/v1/search?count={count}&language={language}&name={escaped}"
    );
    system::web::get_text(&address).map_or(vec![], |text| places(&text))
}

/// The weather codes of WMO, which the service uses: the sign and what it means.
fn describe(code: i64) -> (char, &'static str) {
    match code {
        0 | 1 => ('\u{E706}', "clear"),
        2 => ('\u{E753}', "partly cloudy"),
        3 => ('\u{E753}', "cloudy"),
        45 | 48 => ('\u{E753}', "fog"),
        71..=77 | 85 | 86 => ('\u{E753}', "snow"),
        95.. => ('\u{E753}', "storm"),
        _ => ('\u{E753}', "rain"),
    }
}

/// The temperature and the code from the answer of the forecast.
fn current(text: &str) -> Option<(i64, i64)> {
    let json: Value = serde_json::from_str(text).ok()?;
    let now = &json["current"];
    let temp = now["temperature_2m"].as_f64()?.round() as i64;
    Some((temp, now["weather_code"].as_i64()?))
}

/// The place of the city ("Name, Region, Country" chosen from the suggestions: that region, several towns share a name).
pub fn place_of(city: &str) -> Option<Place> {
    let first = city.split(',').map(str::trim).find(|p| !p.is_empty())?;
    let found = search(first, 10);
    let same = found
        .iter()
        .find(|p| p.label.eq_ignore_ascii_case(city.trim()));
    same.or(found.first()).cloned()
}

/// The weather now at a place. Waits for the service: not on the thread of the windows.
pub fn now(city: &str, place: &Place) -> Weather {
    let address = format!(
        "https://api.open-meteo.com/v1/forecast?current=temperature_2m,weather_code&latitude={}&longitude={}",
        place.lat, place.lon
    );
    let Some((temp, code)) = system::web::get_text(&address)
        .ok()
        .and_then(|text| current(&text))
    else {
        return failed();
    };
    let (glyph, what) = describe(code);
    Weather {
        glyph: Some(glyph),
        text: format!("{temp} °C"),
        tip: format!("{city}: {temp} °C, {}", t(what)),
    }
}

pub fn not_found(city: &str) -> Weather {
    Weather {
        tip: t1("City not found: {0}", city),
        ..Weather::default()
    }
}

pub fn failed() -> Weather {
    Weather {
        tip: t("The weather could not be loaded.").into(),
        ..Weather::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_the_service() {
        let found = r#"{"results":[
            {"name":"Plzeň","admin1":"Plzeňský kraj","country":"Česko","latitude":49.74747,"longitude":13.37759},
            {"name":"Plzeň","admin1":"Plzeňský kraj","country":"Česko","latitude":1.0,"longitude":2.0},
            {"name":"Praha","admin1":"Praha","country":"Česko","latitude":50.08,"longitude":14.42}]}"#;
        let list = places(found);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].label, "Plzeň, Plzeňský kraj, Česko");
        assert_eq!(list[1].label, "Praha, Česko");
        assert!(places("{}").is_empty());
        let forecast =
            r#"{"current":{"time":"2026-12-05T10:00","temperature_2m":-2.6,"weather_code":71}}"#;
        assert_eq!(current(forecast), Some((-3, 71)));
        assert_eq!(describe(71).1, "snow");
        assert_eq!(describe(0).0, '\u{E706}');
    }
}
