//! A second process that waits for the dock and brings the taskbar back when the dock crashed or was killed.
//!
//! The test version does not start the dock again (HeMiDock does): the installed dock would come back at the same time.

use crate::TaskbarState;
use std::process::{Command, Stdio};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::*;

pub const OPTION: &str = "--watchdog";

/// The dock starts its watchdog, before it hides the taskbar.
pub fn start(before: TaskbarState) -> std::io::Result<()> {
    let (dock, state) = (std::process::id().to_string(), before.0.to_string());
    Command::new(std::env::current_exe()?)
        .args([OPTION, &dock, &state])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

/// The watchdog itself. The dock ends with 0 only after it gave the taskbar back.
pub fn run(dock: u32, before: TaskbarState) {
    if !ended_well(dock) {
        before.restore();
        // the icons of the notification area go back to Explorer
        crate::tray::announce();
    }
}

fn ended_well(dock: u32) -> bool {
    let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: plain calls; the handle is closed after its use.
    unsafe {
        // gone already: nobody knows how it ended
        let Ok(process) = OpenProcess(access, false, dock) else {
            return false;
        };
        // it only waits: gives back its memory
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        WaitForSingleObject(process, INFINITE);
        let mut code = 1;
        let read = GetExitCodeProcess(process, &mut code);
        let _ = CloseHandle(process);
        read.is_ok() && code == 0
    }
}
