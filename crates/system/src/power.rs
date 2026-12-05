//! Sleep.

use windows::Win32::System::Power::*;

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
