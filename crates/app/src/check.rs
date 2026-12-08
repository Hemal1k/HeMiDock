//! `--check [FILE]`: the checks of the logic that needs no window, as `HeMiDock.exe --check`. The results go into the
//! file (else check.txt next to the exe); the exit code is the number of failed checks. Nothing of the user is read or
//! written.

use logic::number::Numbers;

struct Checks {
    lines: Vec<String>,
    failed: u8,
}

impl Checks {
    fn check(&mut self, name: &str, (ok, got): (bool, String)) {
        if !ok {
            self.failed = self.failed.saturating_add(1);
        }
        let got = if got.is_empty() {
            got
        } else {
            format!("   → {got}")
        };
        let mark = if ok { "ok  " } else { "FAIL" };
        self.lines.push(format!("{mark}  {name}{got}"));
    }
}

/// A number as written with a dot and no thousands.
fn number(s: &str) -> Option<f64> {
    s.replace([' ', '\u{a0}', '\u{202f}'], "").parse().ok()
}

fn run_all() -> Checks {
    let mut c = Checks {
        lines: vec![],
        failed: 0,
    };
    // the calculator of the search
    for (text, expect) in [
        ("2+3*4", 14.0),
        ("(10-4)/2", 3.0),
        ("7 x 6", 42.0),
        ("100 / 8", 12.5),
    ] {
        let got = logic::number::calculate(text);
        c.check(
            &format!("calculator \"{text}\" = {expect}"),
            (got == Some(expect), format!("{got:?}")),
        );
    }
    for text in ["2024-10", "123", "abc", "+420 777 123 456"] {
        let got = logic::number::calculate(text);
        c.check(
            &format!("calculator leaves \"{text}\" alone"),
            (got.is_none(), format!("{got:?}")),
        );
    }
    // the converter (units and temperatures; the currencies need the internet)
    let plain = Numbers {
        decimal: ".".into(),
        group: String::new(),
    };
    for (text, expect) in [
        ("10 km to m", 10000.0),
        ("100 °C to °F", 212.0),
        ("1 kg v g", 1000.0),
        ("2 h in min", 120.0),
    ] {
        let got = logic::convert::convert(text, None, &plain).map(|r| r.number);
        let ok = got.as_deref().and_then(number) == Some(expect);
        c.check(
            &format!("converter \"{text}\" = {expect}"),
            (ok, got.unwrap_or_default()),
        );
    }
    let wrong = logic::convert::convert("10 km to kg", None, &plain);
    c.check(
        "converter refuses \"10 km to kg\"",
        (wrong.is_none(), String::new()),
    );
    // the names of sound devices: a monitor without the number of its port and the driver, the others whole
    for (name, expect) in [
        (
            "4 - LG HDR 4K (AMD High Definition Audio Device)",
            "LG HDR 4K",
        ),
        (
            "12 - DELL U2723QE (NVIDIA High Definition Audio)",
            "DELL U2723QE",
        ),
        ("Speakers (Realtek(R) Audio)", "Speakers (Realtek(R) Audio)"),
        (
            "Headset (Fractal Scape Dongle)",
            "Headset (Fractal Scape Dongle)",
        ),
    ] {
        let got = logic::sound::shown(name);
        c.check(
            &format!("sound device \"{name}\" = \"{expect}\""),
            (got == expect, got.clone()),
        );
    }
    // the window zones of the settings
    let zones = logic::zones::parse("0,0,50,100;50,0,50,100;nonsense;10,10,0,50");
    let ok = zones.len() == 2 && (zones[1].x - 0.5).abs() < 1e-9 && (zones[1].h - 1.0).abs() < 1e-9;
    c.check(
        "zones: two halves, the broken one left out",
        (ok, format!("{} zones", zones.len())),
    );
    c.check(
        "zones: empty",
        (logic::zones::parse("").is_empty(), String::new()),
    );
    // the keyboard shortcuts as stored
    use shell::keys::{ACTIONS, ALT, parse_shortcuts};
    let map = parse_shortcuts("spotlight=1:32|settings=0:0|bad");
    let spotlight = ACTIONS.iter().position(|a| *a == "spotlight");
    let ok = map.len() == 1 && spotlight.is_some_and(|s| map[0] == (ALT << 16 | 0x20, s));
    c.check(
        "shortcuts: \"spotlight=1:32|settings=0:0|bad\"",
        (ok, format!("{map:?}")),
    );
    c
}

/// Runs the checks and writes them down; the number of failed ones.
pub fn run(file: Option<std::path::PathBuf>) -> u8 {
    let mut c = run_all();
    let verdict = match c.failed {
        0 => "all passed".to_string(),
        n => format!("{n} failed"),
    };
    let version = env!("CARGO_PKG_VERSION");
    c.lines.insert(
        0,
        format!(
            "{} {version} check of the logic: {verdict}",
            logic::brand::NAME
        ),
    );
    let exe = std::env::current_exe().ok();
    let beside = exe.and_then(|e| Some(e.parent()?.join("check.txt")));
    if let Some(file) = file.or(beside)
        && let Err(e) = std::fs::write(&file, c.lines.join("\n") + "\n")
    {
        eprintln!("{}: {e}", file.display());
    }
    c.failed
}

#[cfg(test)]
mod tests {
    #[test]
    fn all_the_checks_pass() {
        let c = super::run_all();
        assert_eq!(c.failed, 0, "{}", c.lines.join("\n"));
    }
}
