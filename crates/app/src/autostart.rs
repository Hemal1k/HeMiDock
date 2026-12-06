//! The start at sign-in and "Pin to Start" in Explorer (`Autostart` and `ExplorerVerb` of the original), under the names
//! of HeMiDock. Only the production build writes them: the test version would take them away from the original
//! (docs/06_OTEVRENE_OTAZKY.md, answer of 2026-12-06), so there everything here does nothing.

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

fn run_command(exe: &str) -> String {
    format!("\"{exe}\" {STARTUP_ARG}")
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

pub fn disabled_by_user() -> bool {
    first_byte(APPROVED_KEY, VALUE_NAME).is_some_and(|b| b & 1 == 1)
}

/// On: the Run value is there (always written with the task) and the start is not switched off in Task Manager.
pub fn is_on() -> bool {
    PRODUCTION && !disabled_by_user() && read_text(RUN_KEY, VALUE_NAME).is_some()
}

/// Switched on or off in the settings: the task and the Run value, without the delay of Windows.
pub fn set(on: bool) {
    if !PRODUCTION {
        return;
    }
    // switched here: a switch-off of Task Manager is gone too
    delete_value(APPROVED_KEY, VALUE_NAME);
    no_startup_delay(on);
    if on {
        let exe = exe();
        // the task could not be made: the Run value alone
        register_task(&exe);
        write_text(RUN_KEY, VALUE_NAME, &run_command(&exe));
    } else {
        delete_task();
        delete_value(RUN_KEY, VALUE_NAME);
    }
}

/// At every start, when the start at sign-in is on: both ways point to this program with `--startup` (a program no
/// longer there, the betas, the WinUI version are replaced). A switch-off in Task Manager stays as it is.
pub fn take_over() {
    if !PRODUCTION {
        return;
    }
    let run = read_text(RUN_KEY, VALUE_NAME).or_else(|| read_text(RUN_KEY, BETA_NAME));
    let task = task_xml();
    if run.is_none() && task.is_none() {
        return;
    }
    let exe = exe();
    let task_ok = task
        .as_deref()
        .is_some_and(|x| x.contains(STARTUP_ARG) && x.to_lowercase().contains(&exe.to_lowercase()));
    if !task_ok {
        register_task(&exe);
    }
    delete_value(RUN_KEY, BETA_NAME);
    if run.as_deref() != Some(run_command(&exe).as_str()) {
        write_text(RUN_KEY, VALUE_NAME, &run_command(&exe));
    }
    no_startup_delay(true);
}

/// `schtasks.exe` without a window; its output when it ended well.
fn schtasks(args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The definition of the task; none without the task.
fn task_xml() -> Option<String> {
    schtasks(&["/Query", "/TN", &task_name(), "/XML"])
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The task: at the sign-in of this user, as this user without raised rights, normal priority, also on battery, never
/// ended after a time (as the original).
fn register_task(exe: &str) -> bool {
    let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(d), Ok(u)) => format!("{d}\\{u}"),
        (_, Ok(u)) => u,
        _ => return false,
    };
    let folder = std::path::Path::new(exe)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (user, exe_x, folder) = (escape(&user), escape(exe), escape(&folder));
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>HeMiDock at sign-in</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>"{exe_x}"</Command><Arguments>{STARTUP_ARG}</Arguments><WorkingDirectory>{folder}</WorkingDirectory></Exec></Actions>
</Task>
"#
    );
    // schtasks reads the definition from a file in UTF-16
    let file = std::env::temp_dir().join(format!("HeMiDock-task-{}.xml", std::process::id()));
    let bytes: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(xml.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    if std::fs::write(&file, bytes).is_err() {
        return false;
    }
    let made = schtasks(&[
        "/Create",
        "/TN",
        &task_name(),
        "/XML",
        &file.to_string_lossy(),
        "/F",
    ])
    .is_some();
    let _ = std::fs::remove_file(&file);
    if !made {
        crate::diag::error("Autostart task", "schtasks /Create failed");
    }
    made
}

fn delete_task() {
    // there may be none
    let _ = schtasks(&["/Delete", "/TN", &task_name(), "/F"]);
}

/// Windows delays the apps of sign-in by some seconds; without the delay the dock replaces the taskbar sooner. The value
/// there before is kept (`HKCU\Software\HeMi\HeMiDock\PrevStartupDelay`, -1: none) and put back when the start at sign-in
/// goes off (as the original).
fn no_startup_delay(on: bool) {
    const SERIALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize";
    const OWN: &str = r"Software\HeMi\HeMiDock";
    const VALUE: &str = "StartupDelayInMSec";
    const PREV: &str = "PrevStartupDelay";
    let now = read_dword(SERIALIZE, VALUE);
    if on {
        if read_dword(OWN, PREV).is_none() {
            let was = now.filter(|&n| n != 0).unwrap_or(u32::MAX);
            write_dword(OWN, PREV, was);
        }
        if now != Some(0) {
            write_dword(SERIALIZE, VALUE, 0);
        }
        return;
    }
    match read_dword(OWN, PREV) {
        Some(before) if before != u32::MAX => write_dword(SERIALIZE, VALUE, before),
        _ => delete_value(SERIALIZE, VALUE),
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
    for class in CLASSES {
        let key = format!("{class}{VERB}");
        if !on {
            delete_tree(&key);
            continue;
        }
        write_text(&key, "MUIVerb", logic::text::t("Pin to Start"));
        write_text(&key, "Icon", &format!("\"{exe}\""));
        write_text(
            &format!(r"{key}\command"),
            "",
            &format!("\"{exe}\" --pin-start \"%1\""),
        );
    }
}
