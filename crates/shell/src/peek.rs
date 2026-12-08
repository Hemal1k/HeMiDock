//! Aero Peek: one window shown alone on the desktop for a moment, the others as glass (as the taskbar does it over a
//! preview). The function of Windows has no name, only its number in dwmapi.dll.

use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::IsIconic;
use windows::core::{PCSTR, w};

type Live = unsafe extern "system" fn(u32, HWND, HWND, u32, *const core::ffi::c_void) -> i32;

fn live() -> Option<Live> {
    // SAFETY: dwmapi.dll stays loaded; number 113 is DwmpActivateLivePreview with this signature.
    unsafe {
        let module = LoadLibraryW(w!("dwmapi.dll")).ok()?;
        let f = GetProcAddress(module, PCSTR(113usize as *const u8))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            Live,
        >(f))
    }
}

/// Shows `window` alone; `over` (the preview) stays on top. Nothing for a minimized window.
pub fn start(window: HWND, over: HWND) -> bool {
    // SAFETY: plain calls.
    if unsafe { IsIconic(window) }.as_bool() {
        return false;
    }
    match live() {
        // SAFETY: the function of Windows with its arguments.
        Some(f) => unsafe { f(1, window, over, 1, std::ptr::null()) == 0 },
        None => false,
    }
}

/// Everything back as it was.
pub fn stop(over: HWND) {
    if let Some(f) = live() {
        // SAFETY: as in start.
        unsafe { f(0, HWND::default(), over, 1, std::ptr::null()) };
    }
}
