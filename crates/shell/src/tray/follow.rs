//! The window or menu an app opens from its tray icon (OneDrive): such apps place it by the taskbar of Windows, which is
//! hidden – it is moved next to the icon.

use super::TrayIcon;
use crate::taskbar::process_of;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

fn visible_of(process: u32) -> Vec<isize> {
    extern "system" fn each(h: HWND, list: LPARAM) -> BOOL {
        // SAFETY: the list lives through EnumWindows below.
        unsafe { (*(list.0 as *mut Vec<isize>)).push(h.0 as isize) };
        true.into()
    }
    let mut all: Vec<isize> = vec![];
    // SAFETY: the function gets the pointer to the list only during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    all.retain(|&h| {
        let h = HWND(h as *mut _);
        // SAFETY: a plain call.
        process_of(h) == process && unsafe { IsWindowVisible(h) }.as_bool()
    });
    all
}

/// Where the window belongs, or None when it is fine as it is. The dock is at the bottom.
fn better_place(window: RECT, icon: RECT, work: RECT) -> Option<(i32, i32)> {
    const GAP: i32 = 8;
    let size = |r: RECT| (r.right - r.left, r.bottom - r.top);
    let ((w, h), (ww, wh)) = (size(window), size(work));
    // too small to be a window, or a big one that only happened to open now
    if w < 40 || h < 40 || w * 10 > ww * 7 || h * 100 > wh * 95 {
        return None;
    }
    let middle = (icon.left + icon.right) / 2;
    let inside = window.left >= work.left
        && window.right <= work.right
        && window.top >= work.top
        && window.bottom <= work.bottom;
    let near = ((window.left + window.right) / 2 - middle).abs() <= w / 2 + 60
        && work.bottom - window.bottom <= 120;
    if inside && near {
        return None;
    }
    let right = (work.right - w - GAP).max(work.left + GAP);
    let x = (middle - w / 2).clamp(work.left + GAP, right);
    let y = work.bottom - h - GAP;
    ((x, y) != (window.left, window.top)).then_some((x, y))
}

/// Call right before the click goes to the icon: what is open by then is not its pop-up.
pub fn follow(icon: &TrayIcon, place: RECT, work: RECT) {
    let process = process_of(icon.window());
    if process == 0 {
        return;
    }
    let mut before = visible_of(process);
    before.retain(|&h| h != icon.window().0 as isize);
    std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(30));
            for h in visible_of(process) {
                if !before.contains(&h) {
                    correct(HWND(h as *mut _), place, work);
                }
            }
        }
    });
}

fn correct(window: HWND, icon: RECT, work: RECT) {
    let mut r = RECT::default();
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: plain calls, they fail for a window that is gone.
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongW(window, GWL_STYLE) as u32);
        // a normal window with a title stays where it is
        if style.contains(WS_CAPTION) || GetWindowRect(window, &mut r).is_err() {
            return;
        }
        if let Some((x, y)) = better_place(r, icon, work) {
            let _ = SetWindowPos(window, None, x, y, 0, 0, flags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(left: i32, top: i32, w: i32, h: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    #[test]
    fn popups_go_to_their_icon() {
        let (work, icon) = (rect(0, 0, 1920, 1030), rect(1500, 1040, 24, 24));
        let place = |r| better_place(r, icon, work);
        // at the top, where the app thinks the taskbar is
        assert_eq!(place(rect(1600, 23, 300, 400)), Some((1362, 622)));
        assert_eq!(place(rect(1400, 600, 300, 400)), None);
        assert_eq!(place(rect(0, 0, 1900, 1000)), None);
        assert_eq!(place(rect(0, 0, 10, 10)), None);
        // not out of the monitor
        let corner = better_place(rect(0, 0, 300, 400), rect(1900, 1040, 20, 20), work);
        assert_eq!(corner, Some((1612, 622)));
    }
}
