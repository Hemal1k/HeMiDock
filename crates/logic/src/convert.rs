//! Conversions for the search: units ("10 km in mi", "5 kg") and currencies ("100 EUR in CZK", "50 $").

use crate::number::Numbers;
use std::collections::HashMap;

/// Its kind, sign, how much of the basic unit of its kind it is, and what it is turned into when nothing else is asked.
type Unit = (&'static str, &'static str, f64, &'static str);

#[rustfmt::skip]
const UNITS: &[Unit] = &[
    ("len", "mm", 0.001, ""),
    ("len", "cm", 0.01, "in"),
    ("len", "dm", 0.1, ""),
    ("len", "m", 1.0, "ft"),
    ("len", "km", 1000.0, "mi"),
    ("len", "in", 0.0254, "cm"),
    ("len", "ft", 0.3048, "m"),
    ("len", "yd", 0.9144, "m"),
    ("len", "mi", 1609.344, "km"),
    ("len", "nmi", 1852.0, "km"),
    ("mass", "mg", 1e-6, ""),
    ("mass", "g", 0.001, "oz"),
    ("mass", "dkg", 0.01, ""),
    ("mass", "kg", 1.0, "lb"),
    ("mass", "t", 1000.0, ""),
    ("mass", "oz", 0.028349523125, "g"),
    ("mass", "lb", 0.45359237, "kg"),
    ("mass", "st", 6.35029318, "kg"),
    ("vol", "ml", 0.001, ""),
    ("vol", "cl", 0.01, ""),
    ("vol", "dl", 0.1, ""),
    ("vol", "l", 1.0, "gal"),
    ("vol", "hl", 100.0, ""),
    ("vol", "m³", 1000.0, ""),
    ("vol", "gal", 3.785411784, "l"),
    ("vol", "qt", 0.946352946, "l"),
    ("vol", "pt", 0.473176473, "l"),
    ("vol", "fl oz", 0.0295735295625, "ml"),
    ("vol", "cup", 0.2365882365, "ml"),
    ("area", "cm²", 1e-4, ""),
    ("area", "m²", 1.0, "ft²"),
    ("area", "a", 100.0, ""),
    ("area", "ha", 10000.0, "ac"),
    ("area", "km²", 1e6, "mi²"),
    ("area", "in²", 0.00064516, ""),
    ("area", "ft²", 0.09290304, "m²"),
    ("area", "ac", 4046.8564224, "ha"),
    ("area", "mi²", 2589988.110336, "km²"),
    ("speed", "m/s", 1.0, "km/h"),
    ("speed", "km/h", 1.0 / 3.6, "mph"),
    ("speed", "mph", 0.44704, "km/h"),
    ("speed", "kn", 0.514444, "km/h"),
    ("time", "ms", 0.001, ""),
    ("time", "s", 1.0, ""),
    ("time", "min", 60.0, ""),
    ("time", "h", 3600.0, "min"),
    ("time", "d", 86400.0, "h"),
    ("time", "wk", 604800.0, "d"),
    ("data", "B", 1.0, ""),
    ("data", "kB", 1e3, ""),
    ("data", "MB", 1e6, "MiB"),
    ("data", "GB", 1e9, "GiB"),
    ("data", "TB", 1e12, "TiB"),
    ("data", "KiB", 1024.0, ""),
    ("data", "MiB", 1048576.0, "MB"),
    ("data", "GiB", 1073741824.0, "GB"),
    ("data", "TiB", 1099511627776.0, "TB"),
    ("energy", "J", 1.0, ""),
    ("energy", "kJ", 1000.0, "kcal"),
    ("energy", "kcal", 4184.0, "kJ"),
    ("energy", "Wh", 3600.0, ""),
    ("energy", "kWh", 3.6e6, "MJ"),
    ("energy", "MJ", 1e6, "kWh"),
    ("power", "W", 1.0, ""),
    ("power", "kW", 1000.0, "hp"),
    ("power", "hp", 745.69987158227, "kW"),
    ("temp", "°C", 0.0, "°F"),
    ("temp", "°F", 0.0, "°C"),
    ("temp", "K", 0.0, "°C"),
];

/// Other ways to write a unit, in small letters.
#[rustfmt::skip]
const ALIASES: &[(&str, &str)] = &[
    ("metr", "m"), ("metru", "m"), ("metrů", "m"), ("metry", "m"), ("kilometr", "km"), ("kilometrů", "km"),
    ("kilometry", "km"), ("inch", "in"), ("inches", "in"), ("palec", "in"), ("palců", "in"), ("palce", "in"),
    ("\"", "in"), ("foot", "ft"), ("feet", "ft"), ("stopa", "ft"), ("stop", "ft"), ("stopy", "ft"),
    ("yard", "yd"), ("yards", "yd"), ("mile", "mi"), ("miles", "mi"), ("míle", "mi"), ("mil", "mi"),
    ("mílí", "mi"), ("dag", "dkg"), ("gram", "g"), ("gramů", "g"), ("kilo", "kg"), ("kila", "kg"),
    ("tuna", "t"), ("tun", "t"), ("tuny", "t"), ("ounce", "oz"), ("ounces", "oz"), ("unce", "oz"),
    ("lbs", "lb"), ("pound", "lb"), ("pounds", "lb"), ("libra", "lb"), ("liber", "lb"), ("litr", "l"),
    ("litrů", "l"), ("litry", "l"), ("liter", "l"), ("liters", "l"), ("litre", "l"), ("m3", "m³"),
    ("gallon", "gal"), ("gallons", "gal"), ("galon", "gal"), ("galonů", "gal"), ("floz", "fl oz"),
    ("cups", "cup"), ("cm2", "cm²"), ("m2", "m²"), ("km2", "km²"), ("in2", "in²"), ("ft2", "ft²"),
    ("mi2", "mi²"), ("acre", "ac"), ("acres", "ac"), ("kmh", "km/h"), ("kph", "km/h"), ("kt", "kn"),
    ("knot", "kn"), ("knots", "kn"), ("uzel", "kn"), ("uzlů", "kn"), ("sec", "s"), ("sekund", "s"),
    ("minut", "min"), ("minuty", "min"), ("hod", "h"), ("hodin", "h"), ("hodiny", "h"), ("den", "d"),
    ("dní", "d"), ("dny", "d"), ("day", "d"), ("days", "d"), ("týden", "wk"), ("týdnů", "wk"), ("week", "wk"),
    ("weeks", "wk"), ("kb", "kB"), ("mb", "MB"), ("gb", "GB"), ("tb", "TB"), ("kib", "KiB"), ("mib", "MiB"),
    ("gib", "GiB"), ("tib", "TiB"), ("kj", "kJ"), ("kwh", "kWh"), ("wh", "Wh"), ("mj", "MJ"), ("kw", "kW"),
    ("ps", "hp"), ("koní", "hp"), ("k", "K"), ("c", "°C"), ("°c", "°C"), ("f", "°F"), ("°f", "°F"),
    ("celsius", "°C"), ("fahrenheit", "°F"), ("kelvin", "K"),
];

#[rustfmt::skip]
const MONEY: &[(&str, &str)] = &[
    ("€", "EUR"), ("euro", "EUR"), ("eura", "EUR"), ("eur", "EUR"), ("$", "USD"), ("dolar", "USD"),
    ("dolarů", "USD"), ("dolary", "USD"), ("dollar", "USD"), ("dollars", "USD"), ("£", "GBP"), ("¥", "JPY"),
    ("kč", "CZK"), ("kc", "CZK"), ("korun", "CZK"), ("koruna", "CZK"), ("koruny", "CZK"), ("zł", "PLN"),
    ("zlotý", "PLN"), ("zlotých", "PLN"), ("forint", "HUF"), ("forintů", "HUF"), ("frank", "CHF"),
    ("franků", "CHF"),
];

/// How much of a currency one euro is.
pub type Rates = HashMap<String, f64>;

/// The daily file of the European Central Bank.
pub fn read_rates(xml: &str) -> Option<Rates> {
    let value = |part: &str, name: &str| {
        let rest = &part[part.find(name)? + name.len()..];
        let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        rest[1..].split(quote).next().map(String::from)
    };
    let one = |part: &str| {
        let rate: f64 = value(part, "rate=")?.parse().ok()?;
        (rate > 0.0).then_some((value(part, "currency=")?, rate))
    };
    let mut all: Rates = xml.split('<').filter_map(one).collect();
    if all.is_empty() {
        return None;
    }
    all.insert("EUR".into(), 1.0);
    Some(all)
}

#[derive(Debug, PartialEq)]
pub struct Converted {
    /// "6,2137 mi"
    pub result: String,
    /// The number alone, for the clipboard.
    pub number: String,
    /// "10 km = 6,2137 mi"
    pub expression: String,
}

/// The number, the unit and the wanted unit of a question.
fn question(text: &str) -> Option<(f64, &str, Option<&str>)> {
    let text = text.trim();
    let signed = text.strip_prefix(['-', '+']).unwrap_or(text);
    if !signed.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let of_number = |c: char| c.is_ascii_digit() || c.is_whitespace() || matches!(c, '.' | ',');
    let end = signed.find(|c| !of_number(c))?;
    let (number, rest) = signed.split_at(end);
    let number: String = number.chars().filter(|c| !c.is_whitespace()).collect();
    let mut value: f64 = number.replace(',', ".").parse().ok()?;
    if text.starts_with('-') {
        value = -value;
    }
    // another number is a calculation, not a unit; a 2 or 3 right after a letter is a unit (m2, cm3), which the
    // original refused although it has their names (asked: the Rust version knows them)
    let chars: Vec<char> = rest.chars().collect();
    let power = |i: usize| {
        matches!(chars[i], '2' | '3')
            && i > 0
            && chars[i - 1].is_alphabetic()
            && chars.get(i + 1).is_none_or(|c| !c.is_ascii_digit())
    };
    if (0..chars.len()).any(|i| chars[i].is_ascii_digit() && !power(i)) {
        return None;
    }
    let words = ["to", "in", "into", "na", "v", "ve", "do"];
    // the first one after the unit
    let sign = |s: &&str| rest.find(*s).filter(|&i| i > 0).map(|i| (i, s.len()));
    let mut found = ["->", "=", "→"].iter().filter_map(sign).min();
    for (i, _) in rest.match_indices(char::is_whitespace) {
        let after = rest[i..].trim_start();
        let word = after.split(char::is_whitespace).next().unwrap_or_default();
        let at = rest.len() - after.len();
        let more = !after[word.len()..].trim().is_empty();
        if more && words.contains(&word.to_lowercase().as_str()) && found.is_none_or(|f| i < f.0) {
            found = Some((at, word.len()));
            break;
        }
    }
    match found {
        Some((i, length)) => {
            let to = rest[i + length..].trim();
            (!to.is_empty()).then_some((value, rest[..i].trim(), Some(to)))
        }
        None => Some((value, rest.trim(), None)),
    }
}

fn unit(text: &str) -> Option<&'static Unit> {
    let text = text.trim().trim_end_matches('.');
    let by_sign = |sign: &str| UNITS.iter().find(|u| u.1 == sign);
    // first as it is written: the size of letters matters only there
    if let Some(u) = by_sign(text) {
        return Some(u);
    }
    let lower = text.to_lowercase().replace(' ', "");
    match ALIASES.iter().find(|a| a.0 == lower) {
        Some(a) => by_sign(a.1),
        None => {
            let mut all = UNITS.iter();
            all.find(|u| u.1.replace(' ', "").to_lowercase() == lower)
        }
    }
}

fn currency(text: &str, rates: Option<&Rates>) -> Option<String> {
    let text = text.trim().trim_end_matches('.');
    let lower = text.to_lowercase();
    if let Some(m) = MONEY.iter().find(|m| m.0 == lower) {
        return Some(m.1.into());
    }
    let upper = text.to_uppercase();
    (upper.chars().count() == 3 && rates?.contains_key(&upper)).then_some(upper)
}

fn temperature(value: f64, from: &str, to: &str) -> f64 {
    let celsius = match from {
        "°F" => (value - 32.0) * 5.0 / 9.0,
        "K" => value - 273.15,
        _ => value,
    };
    match to {
        "°F" => celsius * 9.0 / 5.0 + 32.0,
        "K" => celsius + 273.15,
        _ => celsius,
    }
}

pub fn convert(text: &str, rates: Option<&Rates>, n: &Numbers) -> Option<Converted> {
    let (value, from, to) = question(text)?;
    let (number, from, to) = if let Some(from) = currency(from, rates) {
        let usual = if from == "CZK" { "EUR" } else { "CZK" };
        let to = match to {
            Some(to) => currency(to, rates)?,
            None => usual.into(),
        };
        let rates = rates.filter(|_| from != to)?;
        let money = value / rates.get(&from)? * rates.get(&to)?;
        (n.write(money, 2, true, true), from, to)
    } else {
        let from = unit(from)?;
        let to = unit(to.unwrap_or(from.3))?;
        if from.0 != to.0 || from.1 == to.1 {
            return None;
        }
        let new = if from.0 == "temp" {
            temperature(value, from.1, to.1)
        } else {
            value * from.2 / to.2
        };
        (n.short(new), from.1.into(), to.1.into())
    };
    let result = format!("{number} {to}");
    Some(Converted {
        expression: format!("{} {from} = {result}", n.short(value)),
        result,
        number,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(text: &str) -> String {
        let rates = read_rates(
            "<Cube time='2026-12-04'><Cube currency='USD' rate='1.25'/><Cube currency='CZK' rate='25'/></Cube>",
        );
        let n = Numbers {
            decimal: ",".into(),
            group: " ".into(),
        };
        convert(text, rates.as_ref(), &n).map_or(String::new(), |c| c.result)
    }

    #[test]
    fn units() {
        for (text, wanted) in [
            ("10 km in mi", "6,2137 mi"),
            ("10km", "6,2137 mi"),
            ("1 000 m -> km", "1 km"),
            ("1,5 h = min", "90 min"),
            ("20 °C", "68 °F"),
            ("-40 f na c", "-40 °C"),
            ("5 in in cm", "12,7 cm"),
            ("2 stopy v palce", "24 in"),
            ("8 GB", "7,4506 GiB"),
            ("1 fl oz", "29,5735 ml"),
            ("10 km in kg", ""),
            ("10 km in", ""),
            ("10", ""),
            ("km", ""),
            ("5 xyz", ""),
            ("5 m2 na cm2", "50 000 cm²"),
            ("2 m3 v l", "2 000 l"),
            ("5 m2 + 3", ""),
            ("5 m22", ""),
        ] {
            assert_eq!(result(text), wanted, "{text}");
        }
        // every default and alias leads to a unit
        for u in UNITS {
            assert!(
                u.3.is_empty() || unit(u.3).is_some_and(|d| d.0 == u.0),
                "{u:?}"
            );
        }
        for a in ALIASES {
            assert!(UNITS.iter().any(|u| u.1 == a.1), "{a:?}");
        }
    }

    #[test]
    fn money() {
        assert_eq!(result("100 EUR"), "2 500,00 CZK");
        assert_eq!(result("50 $ v Kč"), "1 000,00 CZK");
        assert_eq!(result("250 korun na usd"), "12,50 USD");
        assert_eq!(result("5 eur in eur"), "");
        assert_eq!(read_rates("<html>"), None);
    }
}
