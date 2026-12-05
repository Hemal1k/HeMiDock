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

#[cfg(test)]
mod tests {
    #[test]
    fn signs() {
        let (decimal, _) = super::number_signs();
        assert!(decimal == "," || decimal == ".");
    }
}
