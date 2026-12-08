//! Presses of the mouse anywhere, while a pop-up of the dock is open (the control center, the calendar, Start, the
//! hidden icons, a menu): as the flyouts of Windows, a press outside closes them. The dock never takes the keyboard, so
//! the pop-ups do not lose it when the dock is pressed, and its own message for the press did not always come (the
//! user, 2026-12-08: with the hand on a real mouse the pop-ups stayed open). The hook is there only while a pop-up is
//! open: it sees every move of the mouse of the whole system.

use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    /// The window told by a timer, and the timer.
    static TARGET: Cell<(isize, usize)> = const { Cell::new((0, 0)) };
    static PRESSES: RefCell<Vec<(POINT, ui::Button)>> = const { RefCell::new(vec![]) };
}

/// On (`watch`) while a pop-up is open; each press goes to `window` as its timer `timer`, read by `take`. On the thread of
/// the windows.
pub fn watch(on: bool, window: HWND, timer: usize) {
    TARGET.set((window.0 as isize, timer));
    match (on, HOOK.get()) {
        (true, None) => {
            // SAFETY: the procedure lives as long as the program; the hook is on this thread with its message loop.
            let hook = unsafe {
                GetModuleHandleW(None).ok().and_then(|m| {
                    SetWindowsHookExW(WH_MOUSE_LL, Some(procedure), Some(m.into()), 0).ok()
                })
            };
            HOOK.set(hook);
        }
        (false, Some(h)) => {
            // SAFETY: the own hook.
            let _ = unsafe { UnhookWindowsHookEx(h) };
            HOOK.set(None);
        }
        _ => {}
    }
}

/// The presses since the last time: the point on the screen and the button.
pub fn take() -> Vec<(POINT, ui::Button)> {
    PRESSES.with_borrow_mut(std::mem::take)
}

extern "system" fn procedure(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let button = match wp.0 as u32 {
            WM_LBUTTONDOWN => Some(ui::Button::Left),
            WM_RBUTTONDOWN => Some(ui::Button::Right),
            WM_MBUTTONDOWN => Some(ui::Button::Middle),
            _ => None,
        };
        if let Some(button) = button {
            // SAFETY: Windows passes this structure with these messages.
            let info = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
            PRESSES.with_borrow_mut(|p| p.push((info.pt, button)));
            let (window, timer) = TARGET.get();
            // only noted here: the hook has to return at once, the dock does the rest in a moment
            // SAFETY: a timer of the own window.
            unsafe { SetTimer(Some(HWND(window as *mut _)), timer, 1, None) };
        }
    }
    // SAFETY: the next hook gets the same.
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
