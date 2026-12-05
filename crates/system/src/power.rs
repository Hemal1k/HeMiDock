//! Sleep.

use windows::Win32::System::Power::SetSuspendState;

/// Straight to sleep, never to hibernation, on a thread of its own.
pub fn sleep() {
    std::thread::spawn(|| {
        // SAFETY: a plain call.
        let _ = unsafe { SetSuspendState(false, false, false) };
    });
}
