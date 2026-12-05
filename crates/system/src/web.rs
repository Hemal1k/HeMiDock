//! Text from the internet and the clock of the user.

use windows::Foundation::Uri;
use windows::Web::Http::HttpClient;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};
use windows::core::{HSTRING, Result};

/// Waits for the answer: not on the thread of the windows.
pub fn get_text(address: &str) -> Result<String> {
    let uri = Uri::CreateUri(&HSTRING::from(address))?;
    let client = HttpClient::new()?;
    Ok(client.GetStringAsync(&uri)?.join()?.to_string())
}

/// Between 1601 and 1970 in seconds.
const EPOCH: i64 = 11_644_473_600;

/// Seconds since 1970 in UTC to the same on the clock of the user (with summer time of that day).
pub fn utc_to_local(utc: i64) -> i64 {
    let ticks = (utc + EPOCH) * 10_000_000;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut system, mut local, mut back) = (
        SYSTEMTIME::default(),
        SYSTEMTIME::default(),
        FILETIME::default(),
    );
    // SAFETY: local structs.
    unsafe {
        if FileTimeToSystemTime(&file, &mut system).is_err()
            || SystemTimeToTzSpecificLocalTime(None, &system, &mut local).is_err()
            || SystemTimeToFileTime(&local, &mut back).is_err()
        {
            return utc;
        }
    }
    let ticks = (i64::from(back.dwHighDateTime) << 32) | i64::from(back.dwLowDateTime);
    ticks / 10_000_000 - EPOCH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_clock_is_near() {
        let utc = 1_796_472_000;
        let local = utc_to_local(utc);
        assert!((local - utc).abs() <= 14 * 3600, "{local}");
        assert_eq!(local % 60, 0);
    }
}
