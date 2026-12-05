//! The Recycle Bin of all drives: how many items it holds, opening and emptying it.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW};
use windows::core::PCWSTR;

/// What the icon of the Recycle Bin is made from (empty or full, as Windows draws it now).
pub const ICON: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

/// The number of items in the Recycle Bin of all drives, -1 when unknown.
pub fn count() -> i64 {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the struct lives during the call and says its size.
    match unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) } {
        Ok(()) => info.i64NumItems,
        Err(_) => -1,
    }
}

pub fn open() {
    crate::programs::open("explorer.exe", "shell:RecycleBinFolder", false);
}

/// Empties it; Windows asks first.
pub fn empty(owner: HWND) {
    // SAFETY: a plain call; Windows shows its question over the owner.
    if let Err(e) = unsafe { SHEmptyRecycleBinW(Some(owner), PCWSTR::null(), 0) } {
        eprintln!("empty the recycle bin: {e}");
    }
}
