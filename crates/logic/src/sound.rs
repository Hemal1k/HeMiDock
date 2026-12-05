//! Names of sound devices.

/// The name of a device as shown: the sound of a monitor comes from Windows as "4 - LG HDR 4K (AMD High Definition
/// Audio Device)", the number of its port and the driver; shown is only "LG HDR 4K". Other names stay whole:
/// "Speakers (Fractal Scape Dongle)" needs its brackets.
pub fn shown(name: &str) -> String {
    let digits = name.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return name.to_string();
    }
    let Some(rest) = name[digits..].trim_start().strip_prefix('-') else {
        return name.to_string();
    };
    let mut rest = rest.trim();
    // the driver in brackets at the end, with one more pair of brackets inside it
    if rest.ends_with(')') {
        let mut depth = 0;
        for (i, ch) in rest.char_indices().rev() {
            match ch {
                ')' => depth += 1,
                '(' => {
                    depth -= 1;
                    if depth == 0 {
                        rest = rest[..i].trim_end();
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    if rest.is_empty() {
        name.to_string()
    } else {
        rest.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn a_monitor_without_its_port_and_driver() {
        let names = [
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
        ];
        for (name, expect) in names {
            assert_eq!(shown(name), expect);
        }
    }
}
