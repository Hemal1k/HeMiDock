//! Which apps use the microphone, the camera or the location now, as Windows writes it down.

use std::time::{Duration, SystemTime};
use windows::Win32::System::Registry::*;
use windows_core::{HSTRING, PCWSTR, PWSTR, w};

const STORE: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

fn keys(path: &str) -> Vec<String> {
    let mut all = vec![];
    let mut key = HKEY::default();
    let path = HSTRING::from(path);
    // SAFETY: the buffer passes its length; the key is closed in the end.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_READ, &mut key).is_err() {
            return all;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let out = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumKeyExW(key, i, out, &mut len, None, None, None, None).is_err() {
                break;
            }
            all.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(key);
    }
    all
}

fn number(path: &str, name: PCWSTR) -> Option<u64> {
    let mut value = 0u64;
    let mut size = 8;
    let out = Some((&raw mut value).cast());
    // SAFETY: a local value with its size.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(path),
            name,
            RRF_RT_REG_QWORD,
            None,
            out,
            Some(&mut size),
        )
    };
    r.is_ok().then_some(value)
}

/// When the app began, if it did not end yet.
fn began(path: &str) -> Option<u64> {
    let start = number(path, w!("LastUsedTimeStart")).filter(|&t| t > 0)?;
    (number(path, w!("LastUsedTimeStop")) == Some(0)).then_some(start)
}

/// Windows counts in 100 nanoseconds from 1601.
fn recent(start: u64) -> bool {
    let start = Duration::from_micros(start / 10);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.unwrap_or_default() + Duration::from_secs(11_644_473_600);
    now.saturating_sub(start) < Duration::from_secs(24 * 3600)
}

/// `Microsoft.WindowsCamera_8wekyb3d8bbwe` is `WindowsCamera`.
fn short_name(package: &str) -> &str {
    let name = package.split('_').next().unwrap_or(package);
    name.rsplit('.').next().unwrap_or(name)
}

/// The names of the apps. One that crashed never wrote its end: only those that can still run count.
pub fn in_use(what: &str) -> Vec<String> {
    const PROGRAMS: &str = "NonPackaged";
    let root = format!(r"{STORE}\{what}");
    let mut all = vec![];
    for name in keys(&root) {
        let path = format!(r"{root}\{name}");
        if name != PROGRAMS {
            if began(&path).is_some_and(recent) {
                all.push(short_name(&name).into());
            }
            continue;
        }
        for program in keys(&path) {
            if began(&format!(r"{path}\{program}")).is_none() {
                continue;
            }
            let file = program.replace('#', r"\");
            if shell::programs::runs(&file) {
                let name = file.rsplit('\\').next().unwrap_or(&file);
                all.push(name.trim_end_matches(".exe").into());
            }
        }
    }
    all.sort();
    all.dedup();
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_times() {
        assert_eq!(
            short_name("Microsoft.WindowsCamera_8wekyb3d8bbwe"),
            "WindowsCamera"
        );
        assert!(!recent(132_000_000_000_000_000));
        assert!(keys(STORE).iter().any(|k| k == "microphone"));
        assert!(keys(r"Software\Nothing here").is_empty());
    }
}
