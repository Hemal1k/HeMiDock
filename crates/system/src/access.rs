//! Sticky keys and filter keys of the accessibility settings.

use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn sticky() -> STICKYKEYS {
    let mut s = STICKYKEYS {
        cbSize: size_of::<STICKYKEYS>() as u32,
        ..Default::default()
    };
    // SAFETY: a local struct with its size.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETSTICKYKEYS,
            s.cbSize,
            Some((&raw mut s).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    s
}

fn filter() -> FILTERKEYS {
    let mut f = FILTERKEYS {
        cbSize: size_of::<FILTERKEYS>() as u32,
        ..Default::default()
    };
    // SAFETY: a local struct with its size.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETFILTERKEYS,
            f.cbSize,
            Some((&raw mut f).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    f
}

/// Stored for this user and told to the other programs.
const SAVE: SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS =
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(SPIF_UPDATEINIFILE.0 | SPIF_SENDCHANGE.0);

pub fn sticky_keys() -> bool {
    sticky().dwFlags.0 & SKF_STICKYKEYSON.0 != 0
}

pub fn set_sticky_keys(on: bool) {
    let mut s = sticky();
    s.dwFlags = if on {
        s.dwFlags | SKF_STICKYKEYSON
    } else {
        STICKYKEYS_FLAGS(s.dwFlags.0 & !SKF_STICKYKEYSON.0)
    };
    // SAFETY: a local struct with its size.
    let _ = unsafe {
        SystemParametersInfoW(SPI_SETSTICKYKEYS, s.cbSize, Some((&raw mut s).cast()), SAVE)
    };
}

pub fn filter_keys() -> bool {
    filter().dwFlags & FKF_FILTERKEYSON != 0
}

pub fn set_filter_keys(on: bool) {
    let mut f = filter();
    f.dwFlags = if on {
        f.dwFlags | FKF_FILTERKEYSON
    } else {
        f.dwFlags & !FKF_FILTERKEYSON
    };
    // SAFETY: a local struct with its size.
    let _ = unsafe {
        SystemParametersInfoW(SPI_SETFILTERKEYS, f.cbSize, Some((&raw mut f).cast()), SAVE)
    };
}
