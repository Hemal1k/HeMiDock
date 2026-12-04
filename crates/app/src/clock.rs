//! The time and the date as the settings of the dock say.

use config::Settings;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::{HSTRING, PCWSTR};

pub fn now() -> SYSTEMTIME {
    // SAFETY: a plain call.
    unsafe { GetLocalTime() }
}

/// The text without its closing zero, which `len` counts.
fn text(buffer: &[u16], len: i32) -> String {
    String::from_utf16_lossy(&buffer[..(len - 1).max(0) as usize])
}

/// None = the format of Windows.
fn pointer(format: &Option<HSTRING>) -> PCWSTR {
    format
        .as_ref()
        .map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()))
}

pub fn time(s: &Settings, now: &SYSTEMTIME) -> String {
    let format = match (s.clock_mode, s.show_seconds) {
        (1, false) => Some("H:mm"),
        (1, true) => Some("H:mm:ss"),
        (2, false) => Some("h:mm tt"),
        (2, true) => Some("h:mm:ss tt"),
        _ => None,
    }
    .map(HSTRING::from);
    let flags = if format.is_none() && !s.show_seconds {
        TIME_NOSECONDS
    } else {
        TIME_FORMAT_FLAGS(0)
    };
    let mut b = [0; 80];
    // SAFETY: the format lives through the call, the buffer passes its length.
    let len = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            flags,
            Some(now),
            pointer(&format),
            Some(&mut b),
        )
    };
    text(&b, len)
}

fn month_first(s: &Settings) -> bool {
    if s.date_order != 0 {
        return s.date_order == 2;
    }
    let mut b = [0; 80];
    // SAFETY: the buffer passes its length.
    let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTDATE, Some(&mut b)) };
    text(&b, len).starts_with('M')
}

pub fn date(s: &Settings, now: &SYSTEMTIME) -> String {
    let (month, by_region) = (month_first(s), s.date_order == 0);
    let format = match s.date_mode {
        0 if month => Some("ddd M/d"),
        0 => Some("ddd d. M."),
        3 => Some(s.custom_date_format.as_str()),
        _ if by_region => None,
        1 if month => Some("dddd, MMMM d, yyyy"),
        1 => Some("dddd d. MMMM yyyy"),
        _ if month => Some("MM/dd/yyyy"),
        _ => Some("d. M. yyyy"),
    }
    .map(HSTRING::from);
    let flags = match (&format, s.date_mode) {
        (Some(_), _) => ENUM_DATE_FORMATS_FLAGS(0),
        (None, 1) => DATE_LONGDATE,
        _ => DATE_SHORTDATE,
    };
    let mut b = [0; 128];
    // SAFETY: the format lives through the call, the buffer passes its length.
    let len = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            flags,
            Some(now),
            pointer(&format),
            Some(&mut b),
            PCWSTR::null(),
        )
    };
    text(&b, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_formats() {
        let t = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 4,
            wHour: 3,
            wMinute: 8,
            wSecond: 5,
            ..Default::default()
        };
        let mut s = Settings {
            clock_mode: 1,
            date_order: 1,
            date_mode: 2,
            ..Default::default()
        };
        assert_eq!(time(&s, &t), "3:08");
        assert_eq!(date(&s, &t), "4. 12. 2026");
        s.show_seconds = true;
        s.date_order = 2;
        assert_eq!(time(&s, &t), "3:08:05");
        assert_eq!(date(&s, &t), "12/04/2026");
    }
}
