//! Where the windows of chosen apps open (`AppRules`): in a zone of the current layout or maximized. A window is put
//! into its zone already when it is created (not shown yet), again when it is shown, and checked twice more in case
//! the app moves it itself a moment later (at 120 and 360 ms), as AppRules of the original.

use crate::zones::place_in_zone;
use logic::zones::{MAXIMIZED, Zone};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Default)]
struct State {
    rules: Vec<(String, String)>,
    zones: Vec<Zone>,
    hook: Option<HWINEVENTHOOK>,
    /// Windows shown already: a rule only for the first time.
    seen: HashSet<isize>,
    /// The program of a process (windows are created often, the process is asked once).
    exe: HashMap<u32, Option<String>>,
    /// The later checks of a shown window, by their timer: the window, its place and how many ticks.
    later: HashMap<usize, (isize, String, u8)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// The rules (program and place: a zone number or "max") with the zones of the current layout. Called on the thread
/// of the windows; without rules nothing is watched.
pub fn set(rules: Vec<(String, String)>, zones: Vec<Zone>) {
    STATE.with_borrow_mut(|s| {
        let on = !rules.is_empty();
        s.rules = rules;
        s.zones = zones;
        if on && s.hook.is_none() {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            // SAFETY: the function lives as long as the program.
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_OBJECT_CREATE,
                    EVENT_OBJECT_SHOW,
                    None,
                    Some(on_event),
                    0,
                    0,
                    flags,
                )
            };
            s.hook = (!hook.is_invalid()).then_some(hook);
        } else if !on && let Some(hook) = s.hook.take() {
            // SAFETY: an own hook.
            let _ = unsafe { UnhookWinEvent(hook) };
            s.seen.clear();
        }
    });
}

/// A main window: with a title bar, not owned by another window.
fn is_main(hwnd: HWND) -> bool {
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        style & WS_CAPTION.0 == WS_CAPTION.0 && GetWindow(hwnd, GW_OWNER).is_err()
    }
}

/// The place of the rule for the program of the window.
fn place_of(hwnd: HWND) -> Option<String> {
    let mut pid = 0;
    // SAFETY: a local out value.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    STATE.with_borrow_mut(|s| {
        if s.exe.len() > 500 {
            s.exe.clear();
        }
        let exe = s
            .exe
            .entry(pid)
            .or_insert_with(|| {
                let path = crate::programs::program(pid)?;
                Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .clone()?;
        let rule = s.rules.iter().find(|r| r.0.eq_ignore_ascii_case(&exe));
        rule.map(|r| r.1.clone())
    })
}

fn zone(place: &str) -> Option<Zone> {
    let n: usize = place.parse().ok()?;
    STATE.with_borrow(|s| s.zones.get(n).copied())
}

/// The work area of the monitor of the window.
fn work_of(hwnd: HWND) -> RECT {
    // SAFETY: a local struct with its size.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    }
}

fn place(hwnd: HWND, place: &str) {
    // SAFETY: plain calls on a window of another program, which may be gone: they fail then.
    unsafe {
        if place == MAXIMIZED {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            return;
        }
        let Some(z) = zone(place) else {
            return;
        };
        // a maximized (or minimized) window would not move: restored first, only then
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        place_in_zone(hwnd, work_of(hwnd), z);
    }
}

/// The window is where its rule puts it already (what is seen of it, within a few pixels).
fn at_place(hwnd: HWND, place: &str) -> bool {
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        if place == MAXIMIZED {
            return IsZoomed(hwnd).as_bool();
        }
        let Some(z) = zone(place) else {
            return true;
        };
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return false;
        }
        let mut seen = RECT::default();
        let size = size_of::<RECT>() as u32;
        let attribute = DWMWA_EXTENDED_FRAME_BOUNDS;
        if DwmGetWindowAttribute(hwnd, attribute, (&raw mut seen).cast(), size).is_err() {
            return false;
        }
        let work = work_of(hwnd);
        let (w, h) = (
            f64::from(work.right - work.left),
            f64::from(work.bottom - work.top),
        );
        let (l, t) = (work.left + (z.x * w) as i32, work.top + (z.y * h) as i32);
        let near = |a: i32, b: i32| (a - b).abs() <= 4;
        near(seen.left, l)
            && near(seen.top, t)
            && near(seen.right, l + (z.w * w) as i32)
            && near(seen.bottom, t + (z.h * h) as i32)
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
    if object != 0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    if STATE.with_borrow(|s| s.seen.contains(&(hwnd.0 as isize))) {
        return;
    }
    // SAFETY: a plain call on a window that may be gone.
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    if event == EVENT_OBJECT_CREATE {
        // into its zone at once; a maximized one only when shown (that shows it)
        if !visible
            && is_main(hwnd)
            && let Some(p) = place_of(hwnd).filter(|p| p != MAXIMIZED)
        {
            place(hwnd, &p);
        }
        return;
    }
    if event != EVENT_OBJECT_SHOW || !is_main(hwnd) {
        return;
    }
    STATE.with_borrow_mut(|s| {
        if s.seen.len() > 2000 {
            s.seen.clear();
        }
        s.seen.insert(hwnd.0 as isize);
    });
    let Some(p) = place_of(hwnd) else {
        return;
    };
    if !at_place(hwnd, &p) {
        place(hwnd, &p);
    }
    // SAFETY: a timer of the thread with a function that lives as long as the program.
    let id = unsafe { SetTimer(None, 0, 120, Some(later)) };
    if id != 0 {
        STATE.with_borrow_mut(|s| s.later.insert(id, (hwnd.0 as isize, p, 0)));
    }
}

unsafe extern "system" fn later(_: HWND, _: u32, id: usize, _: u32) {
    let Some((handle, p, ticks)) = STATE.with_borrow_mut(|s| {
        let entry = s.later.get_mut(&id)?;
        entry.2 += 1;
        Some(entry.clone())
    }) else {
        // SAFETY: an own timer.
        let _ = unsafe { KillTimer(None, id) };
        return;
    };
    let hwnd = HWND(handle as *mut _);
    // at 120 ms and at 360 ms
    // SAFETY: a plain call on a window that may be gone.
    if matches!(ticks, 1 | 3) && unsafe { IsWindow(Some(hwnd)) }.as_bool() && !at_place(hwnd, &p) {
        place(hwnd, &p);
    }
    if ticks >= 3 {
        STATE.with_borrow_mut(|s| s.later.remove(&id));
        // SAFETY: an own timer.
        let _ = unsafe { KillTimer(None, id) };
    }
}
