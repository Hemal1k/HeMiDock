//! Hides the taskbar of Windows and brings it back.

use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{
    ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// Whether the taskbar hides by itself (the number of Windows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskbarState(pub u32);

impl TaskbarState {
    pub fn now() -> TaskbarState {
        let mut data = taskbar_data();
        // SAFETY: a local struct with its size.
        TaskbarState(unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32)
    }

    fn set(self) {
        let mut data = taskbar_data();
        data.lParam = LPARAM(self.0 as isize);
        // SAFETY: a local struct with its size.
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
    }

    /// Shows the taskbar again, in this state. Also from another process than the one that hid it.
    pub fn restore(self) {
        self.set();
        show_all(true);
    }
}

fn taskbar_data() -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: explorer_taskbar().unwrap_or_default(),
        ..Default::default()
    }
}

pub(crate) fn process_of(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: a local value.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// The taskbar of Explorer, not the window the tray here has.
pub(crate) fn explorer_taskbar() -> Option<HWND> {
    windows_of(w!("Shell_TrayWnd")).next()
}

/// All top windows of the class that are not from this process.
fn windows_of(class: PCWSTR) -> impl Iterator<Item = HWND> {
    // SAFETY: the class is a text constant; a window that is gone meanwhile ends the search.
    let next = move |after: &Option<HWND>| unsafe { FindWindowExW(None, *after, class, None).ok() };
    let first = next(&None);
    std::iter::successors(first, move |h| next(&Some(*h)))
        // SAFETY: a plain call.
        .filter(|h| process_of(*h) != unsafe { GetCurrentProcessId() })
}

/// Of the main monitor and of the others.
fn taskbars() -> impl Iterator<Item = HWND> {
    windows_of(w!("Shell_TrayWnd")).chain(windows_of(w!("Shell_SecondaryTrayWnd")))
}

fn show_all(show: bool) {
    let how = if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
    // an Explorer that does not answer must not stop the dock
    let flags = how | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS;
    for h in taskbars() {
        // SAFETY: a plain call, it fails for a window that is gone.
        unsafe {
            if IsWindowVisible(h).as_bool() != show {
                let _ = SetWindowPos(h, None, 0, 0, 0, 0, flags);
            }
        }
    }
}

/// The taskbar is hidden as long as this value lives.
pub struct HiddenTaskbar {
    before: TaskbarState,
    /// Explorer and the hook that tells when it shows something.
    hook: Cell<(u32, HWINEVENTHOOK)>,
}

impl HiddenTaskbar {
    /// `before` = the state to come back to.
    pub fn new(before: TaskbarState) -> HiddenTaskbar {
        let hidden = HiddenTaskbar {
            before,
            hook: Cell::default(),
        };
        // a taskbar that hides by itself gives its place on the screen to windows
        TaskbarState(ABS_AUTOHIDE).set();
        hidden.check();
        hidden
    }

    /// The monitors changed: Explorer may have given the taskbars their place again; they hide by themselves again.
    pub fn screens_changed(&self) {
        TaskbarState(ABS_AUTOHIDE).set();
        show_all(false);
    }

    /// Once in a while: Explorer may have started again, with a new taskbar.
    pub fn check(&self) {
        let explorer = explorer_taskbar().map_or(0, process_of);
        let (known, old) = self.hook.get();
        if explorer != known {
            unhook(old);
            let (first, last) = (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW);
            // SAFETY: the function lives as long as the program. The process 0 would mean all programs.
            let new = if explorer == 0 {
                HWINEVENTHOOK::default()
            } else {
                TaskbarState(ABS_AUTOHIDE).set();
                unsafe {
                    SetWinEventHook(
                        first,
                        last,
                        None,
                        Some(shown),
                        explorer,
                        0,
                        WINEVENT_OUTOFCONTEXT,
                    )
                }
            };
            self.hook.set((explorer, new));
        }
        show_all(false);
    }
}

impl Drop for HiddenTaskbar {
    fn drop(&mut self) {
        // first the hook: it would hide the taskbar again
        unhook(self.hook.get().1);
        self.before.restore();
    }
}

fn unhook(hook: HWINEVENTHOOK) {
    if !hook.is_invalid() {
        // SAFETY: the hook was made on this thread.
        let _ = unsafe { UnhookWinEvent(hook) };
    }
}

/// Explorer showed something: the taskbar is hidden at once.
extern "system" fn shown(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if object == OBJID_WINDOW.0 && taskbars().any(|h| h == window) {
        show_all(false);
    }
}
