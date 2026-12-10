//! The start at sign-in and "Pin to Start" in Explorer (`Autostart` and `ExplorerVerb` of the original), under the names
//! of HeMiDock. Only the production build writes them: a test build would take them away from the installed dock, so
//! there everything here does nothing.

use logic::brand::PRODUCTION;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_DWORD, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_BINARY,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::core::HSTRING;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE_NAME: &str = "HeMiDock";
const APPROVED_FOLDER: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const LINK: &str = "HeMiDock.lnk";
const BETA_NAME: &str = "HeMiDock.WinUI";
pub const STARTUP_ARG: &str = "--startup";

// ───────────────────────── the registry of the user ─────────────────────────

fn read_text(key: &str, name: &str) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: the buffer passes its size in bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    read.is_ok().then(|| {
        let units = (size as usize / 2).saturating_sub(1);
        String::from_utf16_lossy(&buffer[..units.min(buffer.len())])
    })
}

fn read_dword(key: &str, name: &str) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4u32;
    // SAFETY: a value of 4 bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok().then_some(value)
}

fn first_byte(key: &str, name: &str) -> Option<u8> {
    let mut buffer = [0u8; 64];
    let mut size = buffer.len() as u32;
    // SAFETY: the buffer passes its size.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_BINARY,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    (read.is_ok() && size > 0).then_some(buffer[0])
}

fn write(key: &str, name: &str, kind: REG_VALUE_TYPE, bytes: &[u8]) {
    // SAFETY: the bytes pass their size.
    let written = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            kind.0,
            Some(bytes.as_ptr().cast()),
            bytes.len() as u32,
        )
    };
    if written.is_err() {
        crate::diag::error("Autostart", &format!("{key}\\{name}: {written:?}"));
    }
}

fn write_text(key: &str, name: &str, text: &str) {
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    write(key, name, REG_SZ, &bytes);
}

fn write_dword(key: &str, name: &str, value: u32) {
    write(key, name, REG_DWORD, &value.to_le_bytes());
}

fn delete_value(key: &str, name: &str) {
    // SAFETY: plain calls with live texts.
    let _ =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
}

fn delete_tree(key: &str) {
    let root: HKEY = HKEY_CURRENT_USER;
    // SAFETY: a plain call with a live text.
    let _ = unsafe { RegDeleteTreeW(root, &HSTRING::from(key)) };
}

// ───────────────────────── the start at sign-in ─────────────────────────

fn exe() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// One task per user (tasks of all users share one folder).
fn task_name() -> String {
    format!(
        "HeMiDock ({})",
        std::env::var("USERNAME").unwrap_or_default()
    )
}

/// Switched off in Task Manager → Startup apps: Windows keeps the Run value and marks it (the first byte odd = off).
/// What was chosen in the installer (Updates: look for them, install them): it writes it to HKCU\Software\HeMi\HeMiDock
/// instead of starting the app; taken into the settings once and removed (`TakeSetupChoice` of the original). True when
/// something was taken.
pub fn take_setup_choice(check: &mut bool, install: &mut bool) -> bool {
    if !PRODUCTION {
        return false;
    }
    const KEY: &str = r"Software\HeMi\HeMiDock";
    let mut took = false;
    if let Some(v) = read_dword(KEY, "SetupCheckUpdates") {
        *check = v != 0;
        took = true;
    }
    if let Some(v) = read_dword(KEY, "SetupInstallUpdates") {
        *install = v != 0;
        took = true;
    }
    delete_value(KEY, "SetupCheckUpdates");
    delete_value(KEY, "SetupInstallUpdates");
    took
}

/// Switched off in Task Manager → Startup apps: Windows marks the shortcut (or the Run value of older versions) – the
/// first byte odd = off.
pub fn disabled_by_user() -> bool {
    first_byte(APPROVED_FOLDER, LINK).is_some_and(|b| b & 1 == 1)
        || first_byte(APPROVED_KEY, VALUE_NAME).is_some_and(|b| b & 1 == 1)
}

/// The shortcut in the folder Startup that starts the dock at sign-in.
fn link_path() -> Option<String> {
    shell::catalog::startup_folder().map(|f| f.join(LINK).to_string_lossy().into_owned())
}

/// On: the shortcut is there and the start is not switched off in Task Manager.
pub fn is_on() -> bool {
    PRODUCTION
        && !disabled_by_user()
        && link_path().is_some_and(|l| std::path::Path::new(&l).exists())
}

/// The start at sign-in is a shortcut in the folder Startup, as for any app: no Run value, no task, nothing changed in
/// the settings of Windows. Older versions wrote a Run value, a task at sign-in and "no delay" for the startup apps;
/// Microsoft Defender took that together with the keyboard hook for malware (the user, 2026-12-10).
fn write_startup_link(exe: &str) {
    let Some(link) = link_path() else { return };
    com();
    if let Err(e) = shell::programs::write_link(&link, exe, STARTUP_ARG) {
        crate::diag::error("Autostart", &e.to_string());
    }
}

fn com() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    // SAFETY: a plain call; COM may be there already on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

/// What older versions wrote goes: the Run values, the task, and the delay of the startup apps gets its value back.
fn remove_old() {
    delete_value(RUN_KEY, VALUE_NAME);
    delete_value(RUN_KEY, BETA_NAME);
    delete_value(APPROVED_KEY, VALUE_NAME);
    delete_task();
    restore_startup_delay();
}

/// Switched on or off in the settings (or by the installer).
pub fn set(on: bool) {
    if !PRODUCTION {
        return;
    }
    // switched here: a switch-off of Task Manager is gone too
    delete_value(APPROVED_FOLDER, LINK);
    if read_text(RUN_KEY, VALUE_NAME).is_some() || read_text(RUN_KEY, BETA_NAME).is_some() {
        remove_old();
    }
    if on {
        write_startup_link(&exe());
    } else if let Some(link) = link_path() {
        let _ = std::fs::remove_file(link);
    }
}

/// At every start: the start at sign-in of an older version becomes the shortcut (switched off in Task Manager stays
/// off), and the shortcut points to this program.
pub fn take_over() {
    if !PRODUCTION {
        return;
    }
    let exe = exe();
    let old = read_text(RUN_KEY, VALUE_NAME).or_else(|| read_text(RUN_KEY, BETA_NAME));
    if old.is_some() {
        let off = first_byte(APPROVED_KEY, VALUE_NAME).is_some_and(|b| b & 1 == 1);
        remove_old();
        if !off {
            write_startup_link(&exe);
        }
        return;
    }
    let Some(link) = link_path() else { return };
    if !std::path::Path::new(&link).exists() {
        return;
    }
    com();
    let target = shell::programs::link(&link).target;
    if !target.is_some_and(|t| t.eq_ignore_ascii_case(&exe)) {
        write_startup_link(&exe);
    }
}

/// `schtasks.exe` without a window; true when it ended well.
fn schtasks(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The task at sign-in of older versions (there may be none).
fn delete_task() {
    let _ = schtasks(&["/Delete", "/TN", &task_name(), "/F"]);
}

/// Older versions switched off the delay of the startup apps of Windows and kept the value there before
/// (`HKCU\Software\HeMi\HeMiDock\PrevStartupDelay`, -1: none): it is put back once.
fn restore_startup_delay() {
    const SERIALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize";
    const OWN: &str = r"Software\HeMi\HeMiDock";
    const VALUE: &str = "StartupDelayInMSec";
    const PREV: &str = "PrevStartupDelay";
    let Some(before) = read_dword(OWN, PREV) else {
        return;
    };
    if before == u32::MAX {
        delete_value(SERIALIZE, VALUE);
    } else {
        write_dword(SERIALIZE, VALUE, before);
    }
    delete_value(OWN, PREV);
}

// ───────────────────────── "Pin to Start" of Explorer ─────────────────────────

const VERB: &str = "HeMiDock.PinToStart";
const CLASSES: [&str; 2] = [
    r"Software\Classes\*\shell\",
    r"Software\Classes\Directory\shell\",
];

/// Adds (with the path of this program) or removes the item "Pin to Start" in the menu of files and folders; it takes
/// the place of the one of Windows (which pins to the Start of Windows).
pub fn explorer_verb(on: bool) {
    if !PRODUCTION {
        return;
    }
    const BLOCKED: &str = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked";
    const PIN_TO_START: &str = "{470C0EBD-5D73-4d58-9CED-E91E22E23282}";
    if on {
        write_text(BLOCKED, PIN_TO_START, "HeMiDock");
    } else {
        delete_value(BLOCKED, PIN_TO_START);
    }
    let exe = exe();
    // written only when something differs: not at every start
    let command = format!("\"{exe}\" --pin-start \"%1\"");
    let same = |class: &str| {
        read_text(&format!(r"{class}{VERB}\command"), "").as_deref() == Some(command.as_str())
    };
    if on && read_text(BLOCKED, PIN_TO_START).is_some() && CLASSES.iter().all(|c| same(c)) {
        return;
    }
    if !on && read_text(BLOCKED, PIN_TO_START).is_none() && !CLASSES.iter().any(|c| same(c)) {
        let left = CLASSES
            .iter()
            .any(|c| read_text(&format!("{c}{VERB}"), "MUIVerb").is_some());
        if !left {
            return;
        }
    }
    for class in CLASSES {
        let key = format!("{class}{VERB}");
        if !on {
            delete_tree(&key);
            continue;
        }
        write_text(&key, "MUIVerb", logic::text::t("Pin to Start"));
        write_text(&key, "Icon", &format!("\"{exe}\""));
        write_text(&format!(r"{key}\command"), "", &command);
    }
}
