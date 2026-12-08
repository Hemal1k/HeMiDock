//! Questions of apps about the taskbar (`SHAppBarMessage`): they come to the tray first.

use super::forward;
use crate::taskbar::{explorer_taskbar, process_of};
use std::ffi::c_void;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// `APPBARDATA` as it goes between processes.
#[repr(C)]
#[derive(Clone, Copy)]
struct BarData {
    size: u32,
    window: u32,
    callback: u32,
    edge: u32,
    rect: RECT,
    param: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BarMessage {
    bar: BarData,
    message: u32,
    _pad1: u32,
    /// Memory for the answer, and the process it belongs to.
    shared: i64,
    process: u32,
    _pad2: u32,
}

impl BarMessage {
    fn read(data: &[u8]) -> Option<BarMessage> {
        if data.len() != size_of::<BarMessage>() {
            return None;
        }
        // SAFETY: the length fits and every bit pattern is a valid value.
        let m: BarMessage = unsafe { data.as_ptr().cast::<BarMessage>().read_unaligned() };
        (m.bar.size as usize == size_of::<BarData>()).then_some(m)
    }
}

/// None = the question is for Explorer, as it came.
pub fn answer(data: &[u8], tray: HWND, auto_hide: bool) -> Option<LRESULT> {
    let m = BarMessage::read(data)?;
    let explorer = explorer_taskbar();
    let state = if auto_hide { ABS_AUTOHIDE } else { 0 };
    match m.message {
        ABM_GETTASKBARPOS => {
            // where the dock really is (asked 2026-12-06: HeMiDock tells a thin bar at the top of the main monitor);
            // that bar only until the dock has told its place
            let mut bar = read_shared(m.shared, m.process)?;
            (bar.edge, bar.rect) = crate::appbar::shown().unwrap_or_else(|| {
                // SAFETY: a plain call.
                let right = unsafe { GetSystemMetrics(SM_CXSCREEN) };
                let top = RECT {
                    left: 0,
                    top: 0,
                    right,
                    bottom: 23,
                };
                (ABE_TOP, top)
            });
            write_shared(m.shared, m.process, &bar);
            Some(LRESULT(1))
        }
        ABM_QUERYPOS | ABM_SETPOS => ask_explorer(m, explorer?),
        // about the taskbar of Explorer itself: the dock asks before it hides it
        ABM_GETSTATE if explorer.is_some_and(|e| e.0 as usize as u32 == m.bar.window) => None,
        ABM_GETSTATE => Some(LRESULT(state as isize)),
        // some apps (Firefox) check that the class of the window is Shell_TrayWnd
        ABM_GETAUTOHIDEBAR | ABM_GETAUTOHIDEBAREX => {
            Some(LRESULT(if auto_hide { tray.0 as isize } else { 0 }))
        }
        ABM_ACTIVATE | ABM_WINDOWPOSCHANGED => Some(LRESULT(1)),
        _ => None,
    }
}

fn read_shared(memory: i64, process: u32) -> Option<BarData> {
    // SAFETY: the sender made the memory for this struct; it is unlocked after the copy.
    unsafe {
        let p = SHLockShared(HANDLE(memory as *mut c_void), process);
        if p.is_null() {
            return None;
        }
        let data = p.cast::<BarData>().read_unaligned();
        let _ = SHUnlockShared(p);
        Some(data)
    }
}

fn write_shared(memory: i64, process: u32, data: &BarData) {
    // SAFETY: as above.
    unsafe {
        let p = SHLockShared(HANDLE(memory as *mut c_void), process);
        if !p.is_null() {
            p.cast::<BarData>().write_unaligned(*data);
            let _ = SHUnlockShared(p);
        }
    }
}

/// Explorer cannot use the memory of the sender: it gets its own, and its answer is copied back.
fn ask_explorer(mut m: BarMessage, explorer: HWND) -> Option<LRESULT> {
    let process = process_of(explorer);
    let (memory, sender) = (m.shared, m.process);
    let question = read_shared(memory, sender)?;
    // SAFETY: the data has the size passed with it; the memory is freed below.
    let own = unsafe {
        let size = size_of::<BarData>() as u32;
        SHAllocShared(Some((&raw const question).cast()), size, process)
    };
    if own.is_invalid() {
        return None;
    }
    m.shared = own.0 as i64;
    m.process = process;
    let copy = COPYDATASTRUCT {
        dwData: 0,
        cbData: size_of::<BarMessage>() as u32,
        lpData: (&raw mut m).cast(),
    };
    let window = WPARAM(m.bar.window as usize);
    let result = forward(WM_COPYDATA, window, LPARAM(&raw const copy as isize));
    if let Some(answer) = read_shared(own.0 as i64, process) {
        write_shared(memory, sender, &answer);
    }
    // SAFETY: the own memory from above.
    let _ = unsafe { SHFreeShared(own, process) };
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_of_the_messages() {
        assert_eq!((size_of::<BarData>(), size_of::<BarMessage>()), (40, 64));
        assert!(BarMessage::read(&[0; 64]).is_none());
        let mut data = [0; 64];
        (data[0], data[40]) = (40, ABM_GETSTATE as u8);
        assert_eq!(BarMessage::read(&data).unwrap().message, ABM_GETSTATE);
        assert_eq!(answer(&data, HWND::default(), true), Some(LRESULT(1)));
    }
}
