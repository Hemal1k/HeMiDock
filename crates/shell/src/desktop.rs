//! Show desktop and an active window kept on top, for the own shortcuts.

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{IShellDispatch4, Shell};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Through the shell, not by pressing Win+D: the keys of the shortcut may still be held, and Ctrl+Win+D makes a new
/// virtual desktop. Again brings the windows back.
pub fn toggle_desktop() {
    // SAFETY: a COM object of the shell, on the thread of the windows (COM is ready there).
    unsafe {
        if let Ok(shell) =
            CoCreateInstance::<_, IShellDispatch4>(&Shell, None, CLSCTX_INPROC_SERVER)
        {
            let _ = shell.ToggleDesktop();
        }
    }
}

/// The windows kept on top by the dock (their line has the accent colour; the outlines leave them).
static MARKED: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(vec![]);

/// The window is kept on top by the dock.
pub fn is_marked(h: HWND) -> bool {
    MARKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(&(h.0 as isize))
}

/// The active window stays above the others (again: no more); while it does, its border has the colour of `accent`
/// (0x00BBGGRR). `outline`: the other windows keep the border of Windows.
pub fn toggle_topmost(accent: u32, outline: bool) {
    // SAFETY: plain calls on a window of another program, which may be gone meanwhile: they fail then.
    unsafe {
        let h = GetForegroundWindow();
        if h.is_invalid() {
            return;
        }
        let on = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let after = if on { HWND_NOTOPMOST } else { HWND_TOPMOST };
        {
            let mut marked = MARKED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            marked.retain(|&m| m != h.0 as isize && IsWindow(Some(HWND(m as _))).as_bool());
            if !on {
                marked.push(h.0 as isize);
            }
        }
        let _ = SetWindowPos(
            h,
            Some(after),
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
        // DWMWA_COLOR_DEFAULT and DWMWA_COLOR_NONE
        let color = match (on, outline) {
            (false, _) => accent,
            (true, true) => 0xFFFF_FFFF,
            (true, false) => 0xFFFF_FFFE,
        };
        let color = COLORREF(color);
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_BORDER_COLOR,
            (&raw const color).cast(),
            size_of::<COLORREF>() as u32,
        );
    }
}

/// The place of a window on the screen in pixels (left, top, width, height) and whether it is maximized.
pub fn window_place(handle: isize) -> Option<(i32, i32, i32, i32, bool)> {
    let hwnd = HWND(handle as *mut _);
    let mut r = windows::Win32::Foundation::RECT::default();
    // SAFETY: plain calls on a window of another program, which may be gone: they fail then.
    unsafe {
        GetWindowRect(hwnd, &mut r).ok()?;
        let max = IsZoomed(hwnd).as_bool();
        Some((r.left, r.top, r.right - r.left, r.bottom - r.top, max))
    }
}

/// A window back to its place: restored, moved, maximized again when it was.
pub fn move_window(handle: isize, x: i32, y: i32, w: i32, h: i32, max: bool) {
    let hwnd = HWND(handle as *mut _);
    // SAFETY: plain calls on a window of another program, which may be gone: they fail then.
    unsafe {
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        if max {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
    }
}
