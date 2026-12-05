//! The dialogs of Windows: a file to open or to save, and short questions over a window.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
    OPENFILENAMEW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDNO, IDOK, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_OKCANCEL, MB_YESNOCANCEL,
    MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// `filter`: its name and the patterns ("*.png;*.jpg"). `save`: the name offered, with `extension` ("json").
fn file(owner: HWND, filter: (&str, &str), save: Option<(&str, &str)>) -> Option<String> {
    let filter: Vec<u16> = format!("{}\0{}\0\0", filter.0, filter.1)
        .encode_utf16()
        .collect();
    let mut file = vec![0u16; 1024];
    let mut extension: Vec<u16> = vec![0];
    if let Some((name, ext)) = save {
        for (i, c) in name.encode_utf16().take(1000).enumerate() {
            file[i] = c;
        }
        extension = ext.encode_utf16().chain([0]).collect();
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrDefExt: if save.is_some() {
            PCWSTR(extension.as_ptr())
        } else {
            PCWSTR::null()
        },
        Flags: OFN_NOCHANGEDIR
            | if save.is_some() {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    // SAFETY: the struct, the filter, the extension and the buffer live during the call.
    let chosen = unsafe {
        if save.is_some() {
            GetSaveFileNameW(&mut dialog)
        } else {
            GetOpenFileNameW(&mut dialog)
        }
    }
    .as_bool();
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    chosen.then(|| String::from_utf16_lossy(&file[..end]))
}

pub fn open_file(owner: HWND, filter: (&str, &str)) -> Option<String> {
    file(owner, filter, None)
}

/// `name` offered without its extension.
pub fn save_file(owner: HWND, filter: (&str, &str), name: &str, extension: &str) -> Option<String> {
    file(owner, filter, Some((name, extension)))
}

fn message(owner: HWND, title: &str, text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    // SAFETY: plain texts that live during the call.
    unsafe {
        MessageBoxW(
            Some(owner),
            &HSTRING::from(text),
            &HSTRING::from(title),
            style,
        )
    }
    .0
}

pub fn info(owner: HWND, title: &str, text: &str) {
    message(owner, title, text, MB_OK | MB_ICONINFORMATION);
}

/// True for OK.
pub fn confirm(owner: HWND, title: &str, text: &str) -> bool {
    message(owner, title, text, MB_OKCANCEL | MB_ICONQUESTION) == IDOK.0
}

/// Yes, No or Cancel: Some(true), Some(false), None.
pub fn choose(owner: HWND, title: &str, text: &str) -> Option<bool> {
    match message(owner, title, text, MB_YESNOCANCEL | MB_ICONQUESTION) {
        v if v == IDYES.0 => Some(true),
        v if v == IDNO.0 => Some(false),
        _ => None,
    }
}
