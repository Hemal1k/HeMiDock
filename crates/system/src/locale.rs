//! How Windows writes numbers.

use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL, LOCALE_STHOUSAND};
use windows::core::PCWSTR;

fn text(what: u32) -> Option<String> {
    let mut text = [0u16; 16];
    // SAFETY: the buffer passes its length; no name is the user's own locale.
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), what, Some(&mut text)) };
    (n > 1).then(|| String::from_utf16_lossy(&text[..n as usize - 1]))
}

/// The decimal sign and the sign between thousands.
pub fn number_signs() -> (String, String) {
    let decimal = text(LOCALE_SDECIMAL).unwrap_or_else(|| ".".into());
    let group = text(LOCALE_STHOUSAND).unwrap_or_default();
    (decimal, group)
}

/// A time as Windows writes it shortly: "5. 12. 2026 14:05".
pub fn short_date_time(at: std::time::SystemTime) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Globalization::{
        DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
    };
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let since = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let ticks = since.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let (mut date, mut time) = ([0u16; 64], [0u16; 64]);
    // SAFETY: local structs and buffers with their lengths.
    unsafe {
        if FileTimeToSystemTime(&file, &mut utc).is_err()
            || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err()
        {
            return String::new();
        }
        let d = GetDateFormatEx(
            PCWSTR::null(),
            DATE_SHORTDATE,
            Some(&local),
            PCWSTR::null(),
            Some(&mut date),
            PCWSTR::null(),
        );
        let t = GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(&local),
            PCWSTR::null(),
            Some(&mut time),
        );
        let part = |b: &[u16], n: i32| String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]);
        format!("{} {}", part(&date, d), part(&time, t))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_time() {
        let text = super::short_date_time(std::time::SystemTime::now());
        assert!(
            text.chars().filter(char::is_ascii_digit).count() >= 6,
            "{text}"
        );
    }

    #[test]
    fn signs() {
        let (decimal, _) = super::number_signs();
        assert!(decimal == "," || decimal == ".");
    }
}
