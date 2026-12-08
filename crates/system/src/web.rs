//! Text from the internet and the clock of the user.

use windows::Foundation::Uri;
use windows::Web::Http::Filters::HttpBaseProtocolFilter;
use windows::Web::Http::HttpClient;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};
use windows::core::{HSTRING, Result};

/// A client that asks for the text as it is: with compression WinINet fails on the `deflate` of Open-Meteo
/// (0x80072F8F); the `HttpClient` of .NET in the original does not ask for compression either.
fn client() -> Result<HttpClient> {
    let filter = HttpBaseProtocolFilter::new()?;
    filter.SetAutomaticDecompression(false)?;
    HttpClient::Create(&filter)
}

/// Waits for the answer: not on the thread of the windows.
pub fn get_text(address: &str) -> Result<String> {
    let uri = Uri::CreateUri(&HSTRING::from(address))?;
    let client = client()?;
    Ok(client.GetStringAsync(&uri)?.join()?.to_string())
}

/// Text from the API of GitHub, which wants a name of the client (`HeMiDock-Updater`, as the original) and its kind of
/// JSON. Waits for the answer: not on the thread of the windows.
pub fn get_github(address: &str) -> Result<String> {
    let uri = Uri::CreateUri(&HSTRING::from(address))?;
    let client = client()?;
    let headers = client.DefaultRequestHeaders()?;
    headers
        .UserAgent()?
        .TryParseAdd(&HSTRING::from("HeMiDock-Updater"))?;
    headers
        .Accept()?
        .TryParseAdd(&HSTRING::from("application/vnd.github+json"))?;
    Ok(client.GetStringAsync(&uri)?.join()?.to_string())
}

/// The SHA-256 of the bytes in small hex digits (the checksums of a release).
pub fn sha256_hex(bytes: &[u8]) -> Result<String> {
    use windows::Security::Cryptography::Core::HashAlgorithmProvider;
    use windows::Security::Cryptography::CryptographicBuffer;
    let provider = HashAlgorithmProvider::OpenAlgorithm(&HSTRING::from("SHA256"))?;
    let buffer = CryptographicBuffer::CreateFromByteArray(bytes)?;
    let hash = provider.HashData(&buffer)?;
    Ok(CryptographicBuffer::EncodeToHexString(&hash)?
        .to_string()
        .to_lowercase())
}

/// The bytes at an address (a picture); waits for them: not on the thread of the windows.
pub fn get_bytes(address: &str) -> Result<Vec<u8>> {
    let uri = Uri::CreateUri(&HSTRING::from(address))?;
    let client = client()?;
    let buffer = client.GetBufferAsync(&uri)?.join()?;
    let reader = windows::Storage::Streams::DataReader::FromBuffer(&buffer)?;
    let mut bytes = vec![0u8; buffer.Length()? as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

/// The place of a city (latitude, longitude) by the geocoding of Open-Meteo, as the weather of HeMiDock looks it up.
pub fn find_place(name: &str, czech: bool) -> Option<(f64, f64)> {
    let name = name.trim();
    if name.chars().count() < 2 {
        return None;
    }
    let escaped = Uri::EscapeComponent(&HSTRING::from(name)).ok()?;
    let language = if czech { "cs" } else { "en" };
    let address = format!(
        "https://geocoding-api.open-meteo.com/v1/search?count=1&language={language}&name={escaped}"
    );
    let text = get_text(&address).ok()?;
    Some((
        number_after(&text, "\"latitude\":")?,
        number_after(&text, "\"longitude\":")?,
    ))
}

/// The first number after a key of JSON.
fn number_after(text: &str, key: &str) -> Option<f64> {
    let rest = text[text.find(key)? + key.len()..].trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || "-+.eE".contains(c)))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// Between 1601 and 1970 in seconds.
const EPOCH: i64 = 11_644_473_600;

/// Seconds since 1970 on the clock of the user to UTC (the offset of that moment).
pub fn local_to_utc(local: i64) -> i64 {
    local - (utc_to_local(local) - local)
}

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
    fn numbers_of_json() {
        let text =
            r#"{"results":[{"name":"Plzeň","latitude":49.74747,"longitude":13.37759,"x":1}]}"#;
        assert_eq!(number_after(text, "\"latitude\":"), Some(49.74747));
        assert_eq!(number_after(text, "\"longitude\":"), Some(13.37759));
        assert_eq!(number_after("{}", "\"latitude\":"), None);
    }

    #[test]
    fn the_local_clock_is_near() {
        let utc = 1_796_472_000;
        let local = utc_to_local(utc);
        assert!((local - utc).abs() <= 14 * 3600, "{local}");
        assert_eq!(local % 60, 0);
    }
}
