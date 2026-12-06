//! Sleep, keeping awake and the power mode.

use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::*;
use windows::core::{GUID, s, w};

/// The power mode of Windows 11 (Settings → System → Power).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Efficiency,
    Balanced,
    Performance,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Efficiency, Mode::Balanced, Mode::Performance];

    fn guid(self) -> GUID {
        match self {
            Mode::Efficiency => GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a),
            Mode::Balanced => GUID::zeroed(),
            Mode::Performance => GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238),
        }
    }

    fn of(g: GUID) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.guid() == g)
    }
}

type Get = unsafe extern "system" fn(*mut GUID) -> u32;
type Set = unsafe extern "system" fn(*const GUID) -> u32;
type SetOverlay = unsafe extern "system" fn(GUID) -> u32;

/// A function of powrprof.dll that Windows does not document: looked up, so the dock starts also where it is missing.
fn function<T>(name: windows::core::PCSTR) -> Option<T> {
    // SAFETY: powrprof.dll stays loaded; T is the type of the function with this name.
    unsafe {
        let module = LoadLibraryW(w!("powrprof.dll")).ok()?;
        let f = GetProcAddress(module, name)?;
        Some(std::mem::transmute_copy(&f))
    }
}

/// On the charger, or a PC without a battery.
fn on_charger() -> bool {
    let mut st = SYSTEM_POWER_STATUS::default();
    // SAFETY: a local struct.
    unsafe { GetSystemPowerStatus(&mut st) }.is_err() || st.ACLineStatus != 0
}

/// The mode chosen for the current source of power (the overlay in force may differ for a while); None when this PC or
/// its power plan has no modes. Takes about 100 ms: not on the thread of the windows.
pub fn mode() -> Option<Mode> {
    let name = if on_charger() {
        s!("PowerGetUserConfiguredACPowerMode")
    } else {
        s!("PowerGetUserConfiguredDCPowerMode")
    };
    let get =
        function::<Get>(name).or_else(|| function::<Get>(s!("PowerGetEffectiveOverlayScheme")))?;
    let mut g = GUID::zeroed();
    // SAFETY: a local GUID.
    let r = unsafe { get(&mut g) };
    if r == 0 { Mode::of(g) } else { None }
}

/// As Settings does it: the mode for the current source of power, and in force now.
pub fn set_mode(mode: Mode) {
    let g = mode.guid();
    let name = if on_charger() {
        s!("PowerSetUserConfiguredACPowerMode")
    } else {
        s!("PowerSetUserConfiguredDCPowerMode")
    };
    // SAFETY: a local GUID passed to the functions of Windows.
    unsafe {
        if let Some(set) = function::<Set>(name) {
            set(&g);
        }
        if let Some(set) = function::<SetOverlay>(s!("PowerSetActiveOverlayScheme")) {
            set(g);
        }
    }
}

/// The PC and its screen stay awake while on. Call it on a thread that lives as long as the program.
pub fn keep_awake(on: bool) {
    let state = if on {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: a plain call.
    unsafe { SetThreadExecutionState(state) };
}

/// Straight to sleep, never to hibernation, on a thread of its own.
pub fn sleep() {
    std::thread::spawn(|| {
        // SAFETY: a plain call.
        let _ = unsafe { SetSuspendState(false, false, false) };
    });
}

/// Runs `shutdown.exe` of Windows without a window of its own.
pub(crate) fn shutdown_exe(args: &[&str]) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let run = std::process::Command::new("shutdown.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(err) = run {
        eprintln!("shutdown.exe: {err}");
    }
}

/// Windows shuts the PC down after this many seconds (it warns before).
pub fn shutdown_in(seconds: u64) {
    shutdown_exe(&["/s", "/t", &seconds.to_string()]);
}

pub fn cancel_shutdown() {
    shutdown_exe(&["/a"]);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_mode_is_one_of_three_or_none() {
        let mode = super::mode();
        assert!(mode.is_none() || super::Mode::ALL.contains(&mode.unwrap()));
    }
}
