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

/// The local time of a moment.
fn local(at: std::time::SystemTime) -> Option<windows::Win32::Foundation::SYSTEMTIME> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let since = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let ticks = since.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: local structs.
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(local)
}

/// .NET counts from the year 1, Windows from 1601.
const DOTNET_1601: i64 = 504_911_232_000_000_000;

/// The moment as `DateTime.Now.Ticks` of .NET: the local time in 100 ns from the year 1.
pub fn local_ticks(at: std::time::SystemTime) -> Option<i64> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Time::SystemTimeToFileTime;
    let local = local(at)?;
    let mut file = FILETIME::default();
    // SAFETY: local structs.
    unsafe { SystemTimeToFileTime(&local, &mut file) }.ok()?;
    let ticks = (u64::from(file.dwHighDateTime) << 32) | u64::from(file.dwLowDateTime);
    Some(ticks as i64 + DOTNET_1601)
}

/// The moment of `DateTime.Ticks` of .NET in the local time.
pub fn from_local_ticks(ticks: i64) -> Option<std::time::SystemTime> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime,
    };
    let windows = u64::try_from(ticks - DOTNET_1601).ok()?;
    let file = FILETIME {
        dwLowDateTime: windows as u32,
        dwHighDateTime: (windows >> 32) as u32,
    };
    let (mut local, mut utc, mut out) = (
        SYSTEMTIME::default(),
        SYSTEMTIME::default(),
        FILETIME::default(),
    );
    // SAFETY: local structs.
    unsafe {
        FileTimeToSystemTime(&file, &mut local).ok()?;
        TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut out).ok()?;
    }
    let utc = (u64::from(out.dwHighDateTime) << 32) | u64::from(out.dwLowDateTime);
    let unix = utc.checked_sub(116_444_736_000_000_000)?;
    Some(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(unix * 100))
}

/// The hour and minute as Windows writes them: "14:05".
pub fn short_time(at: std::time::SystemTime) -> String {
    use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
    let Some(local) = local(at) else {
        return String::new();
    };
    let mut time = [0u16; 64];
    // SAFETY: a local struct and a buffer with its length.
    let n = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(&local),
            PCWSTR::null(),
            Some(&mut time),
        )
    };
    String::from_utf16_lossy(&time[..(n - 1).max(0) as usize])
}

/// A time as Windows writes it shortly: "5. 12. 2026 14:05".
pub fn short_date_time(at: std::time::SystemTime) -> String {
    use windows::Win32::Globalization::{DATE_SHORTDATE, GetDateFormatEx};
    let Some(local) = local(at) else {
        return String::new();
    };
    let mut date = [0u16; 64];
    // SAFETY: a local struct and a buffer with its length.
    let n = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            DATE_SHORTDATE,
            Some(&local),
            PCWSTR::null(),
            Some(&mut date),
            PCWSTR::null(),
        )
    };
    let date = String::from_utf16_lossy(&date[..(n - 1).max(0) as usize]);
    format!("{date} {}", short_time(at))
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
