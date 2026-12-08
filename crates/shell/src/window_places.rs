//! Two watches of the windows of other apps on a thread of its own, as `WindowPlaces` and `WindowOutlines` of the
//! original:
//!
//! - Windows keeps a window that opens out of the strip the dock reserves: a window closed reaching into it (Outlook,
//!   File Explorer by the bottom edge) came back moved up. The last place of every window is kept; a new window of the
//!   same program that Windows moved only for the dock (the same size and left edge, its bottom right at the edge of the
//!   work area, the old one below it) goes back to that place within 30 minutes. Maximized windows still stop at the dock.
//! - The thin line Windows 11 draws around windows (Settings → General → Outline). Off: every framed window of other
//!   apps gets no line when it appears and when it becomes active; nothing is stored in Windows, back on (and at the end)
//!   the line is as before.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

static PLACES: AtomicBool = AtomicBool::new(false);
static NO_OUTLINES: AtomicBool = AtomicBool::new(false);
/// The thread of the hooks, 0 = none, `STARTING` while it starts.
static THREAD: AtomicU32 = AtomicU32::new(0);
const STARTING: u32 = u32::MAX;

/// DWMWA_COLOR_NONE and DWMWA_COLOR_DEFAULT.
const COLOR_NONE: u32 = 0xFFFF_FFFE;
const COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

#[derive(Default)]
struct Places {
    /// The place of each open window: its program and its last normal rectangle (the visible frame).
    open: HashMap<isize, (Option<String>, RECT)>,
    /// The last place of a closed window, by its program (lower case), with when it closed.
    closed: HashMap<String, (RECT, Instant)>,
}

static STATE: Mutex<Option<Places>> = Mutex::new(None);

fn with_places<T>(work: impl FnOnce(&mut Places) -> T) -> T {
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    work(s.get_or_insert_with(Places::default))
}

/// Switches the watches (the thread of the windows): windows put back, and no outline around the windows.
pub fn apply(places: bool, no_outlines: bool) {
    PLACES.store(places, Ordering::Relaxed);
    if !places {
        *STATE.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
    if NO_OUTLINES.swap(no_outlines, Ordering::Relaxed) != no_outlines {
        set_all(if no_outlines {
            COLOR_NONE
        } else {
            COLOR_DEFAULT
        });
    }
    let running = THREAD.load(Ordering::Relaxed) != 0;
    if (places || no_outlines) && !running {
        THREAD.store(STARTING, Ordering::Relaxed);
        std::thread::Builder::new()
            .name("Window places".into())
            .spawn(run)
            .ok();
    } else if !places && !no_outlines && running {
        stop_thread();
    }
}

/// At the end of the dock: the outlines as before, the hooks gone.
pub fn stop() {
    apply(false, false);
}

fn stop_thread() {
    let thread = THREAD.swap(0, Ordering::Relaxed);
    if thread != 0 && thread != STARTING {
        // SAFETY: a message to the own thread.
        let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

fn run() {
    // SAFETY: hooks of this thread, removed when its loop ends.
    unsafe {
        if THREAD
            .compare_exchange(
                STARTING,
                GetCurrentThreadId(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .is_err()
        {
            return;
        }
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        // not with every change of a location: that comes hundreds of times a second
        let hooks: Vec<HWINEVENTHOOK> = [
            EVENT_OBJECT_DESTROY,
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_HIDE,
            EVENT_SYSTEM_MOVESIZEEND,
            EVENT_SYSTEM_FOREGROUND,
        ]
        .into_iter()
        .map(|e| SetWinEventHook(e, e, None, Some(on_event), 0, 0, flags))
        .filter(|h| !h.is_invalid())
        .collect();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
    }
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    // the window itself, not a part of it
    if object != 0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    if NO_OUTLINES.load(Ordering::Relaxed)
        && matches!(event, EVENT_OBJECT_SHOW | EVENT_SYSTEM_FOREGROUND)
    {
        set_outline(hwnd, COLOR_NONE);
    }
    if PLACES.load(Ordering::Relaxed) {
        places_event(event, hwnd);
    }
}

fn places_event(event: u32, h: HWND) {
    let key = h.0 as isize;
    match event {
        EVENT_SYSTEM_MOVESIZEEND | EVENT_SYSTEM_FOREGROUND => remember(h, true),
        EVENT_OBJECT_HIDE => {
            // just hidden: its rectangle is still there
            remember(h, false);
            close(key);
        }
        EVENT_OBJECT_DESTROY => close(key),
        EVENT_OBJECT_SHOW => {
            let exe = exe_of(h);
            let before = exe.as_ref().and_then(|e| {
                with_places(|p| p.closed.get(e).copied())
                    .filter(|(_, at)| at.elapsed() < Duration::from_secs(30 * 60))
            });
            if let (Some(exe), Some((was, _))) = (exe, before) {
                // a moment after it shows (the app places it first)
                later(h, 300, move |h| put_back(h, &exe, was));
            } else if is_app_window(h, false) {
                // its own place, once the app has put it there
                later(h, 500, |h| remember(h, true));
            }
        }
        _ => {}
    }
}

fn close(key: isize) {
    with_places(|p| {
        if let Some((Some(exe), rect)) = p.open.remove(&key) {
            p.closed.insert(exe, (rect, Instant::now()));
        }
    });
}

fn later(h: HWND, ms: u64, work: impl FnOnce(HWND) + Send + 'static) {
    let key = h.0 as isize;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        if PLACES.load(Ordering::Relaxed) {
            work(HWND(key as _));
        }
    });
}

/// A normal window of an app: top level, (visible,) with a title bar, no tool window, not maximized or minimized.
fn is_app_window(h: HWND, visible: bool) -> bool {
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        (!visible || IsWindowVisible(h).as_bool())
            && GetAncestor(h, GA_ROOT) == h
            && style & WS_CAPTION.0 == WS_CAPTION.0
            && ex & WS_EX_TOOLWINDOW.0 == 0
            && !IsZoomed(h).as_bool()
            && !IsIconic(h).as_bool()
    }
}

/// The visible frame of a window (without the invisible resize border).
fn visible_bounds(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    // SAFETY: a local out value with its size.
    unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut r).cast(),
            size_of::<RECT>() as u32,
        )
        .ok()?;
    }
    Some(r)
}

fn exe_of(h: HWND) -> Option<String> {
    let mut pid = 0;
    // SAFETY: a local out value.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    crate::programs::program(pid).map(|p| p.to_lowercase())
}

fn remember(h: HWND, visible: bool) {
    if !is_app_window(h, visible) {
        return;
    }
    let Some(r) = visible_bounds(h) else { return };
    let key = h.0 as isize;
    let known = with_places(|p| p.open.get(&key).map(|o| o.0.clone()));
    let exe = known.unwrap_or_else(|| exe_of(h));
    with_places(|p| p.open.insert(key, (exe, r)));
}

/// The monitor under the middle of a rectangle: its bounds and its work area.
fn monitor_of(r: &RECT) -> Option<(RECT, RECT)> {
    let middle = POINT {
        x: (r.left + r.right) / 2,
        y: (r.top + r.bottom) / 2,
    };
    // SAFETY: a local structure with its size.
    unsafe {
        let m = windows::Win32::Graphics::Gdi::MonitorFromPoint(middle, MONITOR_DEFAULTTONULL);
        if m.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(m, &mut info).ok().ok()?;
        Some((info.rcMonitor, info.rcWork))
    }
}

/// Moved by Windows only for the dock: the same size and left edge, the whole window (with its invisible border)
/// right at the bottom of the work area, the old place lower and still on the screen.
pub fn pushed_up(
    was: RECT,
    now: RECT,
    outer_bottom: i32,
    work_bottom: i32,
    screen_bottom: i32,
) -> bool {
    let near = |a: i32, b: i32| (a - b).abs() <= 2;
    let same_size = near(now.right - now.left, was.right - was.left)
        && near(now.bottom - now.top, was.bottom - was.top);
    same_size
        && near(now.left, was.left)
        && now.top < was.top
        && near(outer_bottom, work_bottom)
        && was.bottom > now.bottom
        && was.top < screen_bottom
}

fn put_back(h: HWND, exe: &str, was: RECT) {
    if !is_app_window(h, true) {
        return;
    }
    let Some(now) = visible_bounds(h) else { return };
    let mut outer = RECT::default();
    // SAFETY: a local out value.
    if unsafe { GetWindowRect(h, &mut outer) }.is_err() {
        return;
    }
    let Some((screen, work)) = monitor_of(&now) else {
        return;
    };
    if !pushed_up(was, now, outer.bottom, work.bottom, screen.bottom) {
        return;
    }
    let (x, y) = (
        outer.left + (was.left - now.left),
        outer.top + (was.top - now.top),
    );
    // SAFETY: a plain call on a window that may be gone: it fails then.
    let _ = unsafe {
        SetWindowPos(
            h,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    with_places(|p| p.closed.remove(exe));
}

/// Every window of other apps without its outline, or with it again.
fn set_all(color: u32) {
    unsafe extern "system" fn each(h: HWND, color: LPARAM) -> windows::core::BOOL {
        set_outline(h, color.0 as u32);
        TRUE
    }
    // SAFETY: the callback only lives during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(color as isize)) };
}

/// Only windows with a frame of other apps: not menus, pop-ups or borderless full-screen games; not a window kept on
/// top by the dock (its line has the accent colour).
fn set_outline(h: HWND, color: u32) {
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        if style & WS_CHILD.0 != 0 {
            return;
        }
        if style & (WS_CAPTION.0 | WS_THICKFRAME.0) == 0 {
            // apps that draw their own frame: their main window counts too, not tool windows, owned windows or full screens
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            let mut r = RECT::default();
            if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0
                || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())
                || GetWindowRect(h, &mut r).is_err()
            {
                return;
            }
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let m = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            if !GetMonitorInfoW(m, &mut info).as_bool() {
                return;
            }
            let s = info.rcMonitor;
            if r.right - r.left >= s.right - s.left && r.bottom - r.top >= s.bottom - s.top {
                return;
            }
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == GetCurrentProcessId() || crate::desktop::is_marked(h) {
            return;
        }
        let c = COLORREF(color);
        let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, (&raw const c).cast(), 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_window_moved_for_the_dock() {
        let r = |l, t, rr, b| RECT {
            left: l,
            top: t,
            right: rr,
            bottom: b,
        };
        let was = r(100, 500, 900, 1040);
        // moved up by 40 so that its bottom is at the work area (1000), its invisible border 7 below
        let now = r(100, 453, 900, 993);
        assert!(pushed_up(was, now, 1000, 1000, 1080));
        // moved aside: not for the dock
        assert!(!pushed_up(was, r(300, 453, 1100, 993), 1000, 1000, 1080));
        // another size
        assert!(!pushed_up(was, r(100, 453, 800, 993), 1000, 1000, 1080));
        // not at the edge of the work area
        assert!(!pushed_up(was, r(100, 300, 900, 840), 847, 1000, 1080));
    }
}
