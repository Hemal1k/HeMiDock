//! Notifications of Windows at the clock or in another corner of the screen (`ToastMover` of the original). Windows
//! shows them in its own window ("New notification" of ShellExperienceHost) and puts it back into the corner for every
//! notification: it is watched with window events on a thread of its own and moved at once, to where the calendar
//! opens. The notifications Steam and Teams draw themselves are moved too.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicIsize, AtomicU32, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The clock the notifications go to: its place on the screen (across the dock: the dock itself), the gap in points,
/// and whether they go below it (the top bar) or above it (a bottom dock).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub rect: RECT,
    pub gap: f64,
    pub below: bool,
}

/// 1 = at the clock, 2 = top right, 3 = top left, 4 = bottom right (where Windows has them), 5 = bottom left.
static PLACE: AtomicI32 = AtomicI32::new(4);
static ANCHOR: Mutex<Option<Anchor>> = Mutex::new(None);
/// The thread of the hooks, 0 = none.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// The thread is being started.
const STARTING: u32 = u32::MAX;
/// The notification window moved last.
static TOAST: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    /// Window → it is the window of the notifications (it lives long); the hook thread only.
    static KNOWN: RefCell<HashMap<isize, bool>> = RefCell::default();
    /// Window → it belongs to Teams (its process, read once); the hook thread only.
    static TEAMS: RefCell<HashMap<isize, bool>> = RefCell::default();
    /// The notification windows of apps that move them themselves (Steam, Teams); the hook thread only.
    static APPS: RefCell<HashMap<isize, Watch>> = RefCell::default();
    /// App notification windows made transparent while the app slides them, and whether they were layered before.
    static HIDDEN: RefCell<HashMap<isize, bool>> = RefCell::default();
}

/// Steam slides its notification window in and out in its own corner, moving it every frame (about 0.3 s, measured
/// 2026-12-08), also back there after it was moved: moved at once, the window jumped between the clock and the corner.
/// So the window of an app is left alone while the app moves it, and moved once when it has been still for `STILL`; it
/// is transparent meanwhile (`hide`), so it shows only at its place, and goes at once when the app slides it out.
struct Watch {
    /// The last move of the app.
    last: std::time::Instant,
}

/// Steam moves its window every 16 ms while it slides it: this much stillness ends the slide.
const STILL: std::time::Duration = std::time::Duration::from_millis(70);
/// How often the waiting windows are looked at (the hook thread).
const TICK_MS: u32 = 15;

/// The place used now (`ToastPlace` of the original): automatic = at the clock of a bottom dock, top right with the top
/// bar, otherwise where Windows has them; at the clock only where a pop-up fits above or below it.
pub fn place_of(position: i32, top_bar: bool, dock_position: i32) -> i32 {
    let clock_fits = top_bar || dock_position == 0;
    match position {
        0 if top_bar => 2,
        0 if clock_fits => 1,
        0 => 4,
        1 if !clock_fits => 4,
        p => p,
    }
}

/// Every second and when the settings change (the thread of the windows): the place and the clock now. The clock is
/// kept while the dock is hidden for a moment (pass the last one then).
pub fn apply(place: i32, anchor: Option<Anchor>) {
    PLACE.store(place, Ordering::Relaxed);
    *ANCHOR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = anchor;
    let running = THREAD.load(Ordering::Relaxed) != 0;
    if place != 4 && !running {
        // taken before the thread starts, so the next second does not start another one
        THREAD.store(STARTING, Ordering::Relaxed);
        std::thread::Builder::new()
            .name("Notifications".into())
            .spawn(run)
            .ok();
    } else if place == 4 && running {
        stop();
    }
}

/// Off: the hooks go, and the notification goes back into the corner right away.
pub fn stop() {
    let thread = THREAD.swap(0, Ordering::Relaxed);
    if thread != 0 && thread != STARTING {
        // SAFETY: a message to the own thread.
        let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
    let h = HWND(TOAST.swap(0, Ordering::Relaxed) as _);
    if h.is_invalid() {
        return;
    }
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        let mut r = RECT::default();
        if IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() {
            let work = work_of(h);
            let _ = SetWindowPos(
                h,
                None,
                work.right - (r.right - r.left),
                work.bottom - (r.bottom - r.top),
                0,
                0,
                MOVE_ONLY,
            );
        }
    }
}

const MOVE_ONLY: SET_WINDOW_POS_FLAGS =
    SET_WINDOW_POS_FLAGS(SWP_NOSIZE.0 | SWP_NOZORDER.0 | SWP_NOACTIVATE.0);

/// The thread of the hooks: its own message loop, the events come to it at once.
fn run() {
    // SAFETY: hooks of this thread, removed when its loop ends.
    unsafe {
        // switched off again before the thread came: nothing to do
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
        // shown, moved, and uncloaked: the window is shown while still cloaked and uncloaked only later
        let hooks: Vec<HWINEVENTHOOK> = [
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_UNCLOAKED,
        ]
        .into_iter()
        .map(|e| SetWinEventHook(e, e, None, Some(on_event), 0, 0, flags))
        .filter(|h| !h.is_invalid())
        .collect();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_TIMER {
                settle();
                // nothing waits any more: the thread sleeps until the next event
                if APPS.with_borrow(HashMap::is_empty) {
                    let _ = KillTimer(None, TICK.replace(0));
                }
            }
        }
        let _ = KillTimer(None, TICK.replace(0));
        APPS.with_borrow_mut(HashMap::clear);
        // switched off: the windows made transparent are seen again
        let hidden: Vec<isize> = HIDDEN.with_borrow(|h| h.keys().copied().collect());
        for h in hidden {
            show(HWND(h as _));
        }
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
    // only whole windows (not the cursor, carets …)
    if PLACE.load(Ordering::Relaxed) == 4 || object != 0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    let moved = event == EVENT_OBJECT_LOCATIONCHANGE;
    if is_toast_window(hwnd, moved) {
        place(hwnd, 14.0);
    } else if is_steam_toast(hwnd) || is_teams_toast(hwnd) {
        app_moved(hwnd);
    }
}

/// The notification window of Steam or Teams was shown or moved by the app: it goes to its place once the app leaves it
/// alone (`settle`). The own move comes back as an event: nothing to do then.
fn app_moved(h: HWND) {
    let Some((x, y)) = target(h, 0.0) else { return };
    let mut r = RECT::default();
    // SAFETY: a local out value; the window may be gone, the call fails then.
    if unsafe { GetWindowRect(h, &mut r) }.is_err() || (r.left == x && r.top == y) {
        return;
    }
    hide(h);
    let last = std::time::Instant::now();
    APPS.with_borrow_mut(|apps| {
        if apps.len() > 50 {
            // SAFETY: a plain call; windows that are gone go
            apps.retain(|&w, _| unsafe { IsWindow(Some(HWND(w as _))) }.as_bool());
        }
        apps.insert(h.0 as isize, Watch { last });
    });
    if TICK.get() == 0 {
        // SAFETY: a timer of this thread, killed when nothing waits.
        TICK.set(unsafe { SetTimer(None, 0, TICK_MS, None) });
    }
}

thread_local! {
    /// The timer of `settle` on the hook thread, only while an app window waits (0: none). It ran all the time and
    /// woke the dock 200 times a second (2026-12-09).
    static TICK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Every `TICK_MS` on the hook thread: the app windows left alone for `STILL` go to their place now, once.
fn settle() {
    let now = std::time::Instant::now();
    let ready: Vec<isize> = APPS.with_borrow_mut(|apps| {
        let ready: Vec<isize> = apps
            .iter()
            .filter(|(_, w)| now.duration_since(w.last) >= STILL)
            .map(|(&h, _)| h)
            .collect();
        for h in &ready {
            apps.remove(h);
        }
        ready
    });
    for h in ready {
        let h = HWND(h as _);
        // SAFETY: a plain call on a window that may be gone.
        if unsafe { IsWindowVisible(h) }.as_bool() {
            place(h, 0.0);
        }
        show(h);
    }
}

/// The window of an app made transparent while the app slides it (`WS_EX_LAYERED` with no opacity; the style is
/// remembered, the window is not drawn again).
fn hide(h: HWND) {
    if HIDDEN.with_borrow(|hidden| hidden.contains_key(&(h.0 as isize))) {
        return;
    }
    // SAFETY: plain calls on a window of another app that may be gone: they fail then.
    unsafe {
        let ex = GetWindowLongW(h, GWL_EXSTYLE);
        let layered = ex as u32 & WS_EX_LAYERED.0 != 0;
        if !layered {
            SetWindowLongW(h, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as i32);
        }
        if SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).is_ok() {
            HIDDEN.with_borrow_mut(|hidden| {
                if hidden.len() > 50 {
                    hidden.clear();
                }
                hidden.insert(h.0 as isize, layered);
            });
        } else if !layered {
            SetWindowLongW(h, GWL_EXSTYLE, ex);
        }
    }
}

/// Seen again at its place: fully opaque, and without the layered style when it had none.
fn show(h: HWND) {
    let Some(layered) = HIDDEN.with_borrow_mut(|hidden| hidden.remove(&(h.0 as isize))) else {
        return;
    };
    // SAFETY: plain calls on a window of another app that may be gone: they fail then.
    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        if !layered {
            let ex = GetWindowLongW(h, GWL_EXSTYLE);
            SetWindowLongW(h, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as i32));
        }
    }
}

fn class_of(h: HWND) -> String {
    let mut name = [0u16; 64];
    // SAFETY: the buffer passes its length.
    let n = unsafe { GetClassNameW(h, &mut name) };
    String::from_utf16_lossy(&name[..n.max(0) as usize])
}

fn work_of(h: HWND) -> RECT {
    // SAFETY: a local structure with its size.
    unsafe {
        let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    }
}

/// The window of the notification banners: a CoreWindow of ShellExperienceHost, always on top, not the full-height
/// notification center. The window moved before is taken also while cloaked, so it is at the clock before it can be
/// seen.
fn is_toast_window(h: HWND, moved: bool) -> bool {
    let toast = KNOWN.with_borrow_mut(|known| {
        if let Some(&t) = known.get(&(h.0 as isize)) {
            return t;
        }
        let mut toast = false;
        if class_of(h) == "Windows.UI.Core.CoreWindow" {
            let mut pid = 0;
            // SAFETY: a local out value.
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            let exe = crate::programs::program(pid)
                .unwrap_or_default()
                .to_lowercase();
            toast = exe.ends_with(r"\shellexperiencehost.exe") || exe.ends_with(r"\shellhost.exe");
        }
        if known.len() > 500 {
            known.clear();
        }
        known.insert(h.0 as isize, toast);
        toast
    });
    if !toast {
        return false;
    }
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        // always on top is checked every time: Windows creates the window without it
        let topmost = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let mut r = RECT::default();
        if !topmost || !IsWindowVisible(h).as_bool() || GetWindowRect(h, &mut r).is_err() {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        if cloaked != 0 && !(moved && h.0 as isize == TOAST.load(Ordering::Relaxed)) {
            return false;
        }
        let work = work_of(h);
        // the notification center (Win+N) is as high as the screen
        f64::from(r.bottom - r.top) < f64::from(work.bottom - work.top) * 0.9
    }
}

/// Steam draws its notifications itself, in a window named "notificationtoasts_…" (set after the window is created).
fn is_steam_toast(h: HWND) -> bool {
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        if class_of(h) != "SDL_app" || !IsWindowVisible(h).as_bool() {
            return false;
        }
        let mut text = [0u16; 64];
        let n = GetWindowTextW(h, &mut text);
        String::from_utf16_lossy(&text[..n.max(0) as usize])
            .to_lowercase()
            .starts_with("notificationtoasts")
    }
}

/// Teams (with its own notifications, not those of Windows) shows them in a small window of its own, always on top,
/// in a corner of the screen.
fn is_teams_toast(h: HWND) -> bool {
    let teams = TEAMS.with_borrow_mut(|known| {
        if let Some(&t) = known.get(&(h.0 as isize)) {
            return t;
        }
        let mut pid = 0;
        // SAFETY: a local out value.
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        let exe = crate::programs::program(pid)
            .unwrap_or_default()
            .to_lowercase();
        let t = exe.ends_with(r"\ms-teams.exe") || exe.ends_with(r"\teams.exe");
        if known.len() > 500 {
            known.clear();
        }
        known.insert(h.0 as isize, t);
        t
    });
    if !teams {
        return false;
    }
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        let topmost = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let mut r = RECT::default();
        if !topmost || !IsWindowVisible(h).as_bool() || GetWindowRect(h, &mut r).is_err() {
            return false;
        }
        let (w, ht) = (r.right - r.left, r.bottom - r.top);
        let scale = f64::from(GetDpiForWindow(h).max(96)) / 96.0;
        let small = f64::from(w) < 600.0 * scale && f64::from(ht) < 700.0 * scale && ht > 20;
        // near a corner (the place of its notifications), not a window of the app the user placed
        let work = work_of(h);
        let near = (120.0 * scale) as i32;
        let side = r.left - work.left < near || work.right - r.right < near;
        let edge = r.top - work.top < near || work.bottom - r.bottom < near;
        small && side && edge
    }
}

/// In the chosen corner, or at the clock of the bottom dock / the top bar, like the calendar (its shadow room overlaps).
fn place(h: HWND, shadow_dip: f64) {
    let Some((x, y)) = target(h, shadow_dip) else {
        return;
    };
    TOAST.store(h.0 as isize, Ordering::Relaxed);
    let mut r = RECT::default();
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        // already there (the own move comes back as an event)
        if GetWindowRect(h, &mut r).is_ok() && (r.left != x || r.top != y) {
            let _ = SetWindowPos(h, None, x, y, 0, 0, MOVE_ONLY);
        }
    }
}

/// Where the window belongs now (pixels of the screen).
fn target(h: HWND, shadow_dip: f64) -> Option<(i32, i32)> {
    let mut place = PLACE.load(Ordering::Relaxed);
    let clock = *ANCHOR
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // at the clock, but no clock to keep to: the corner at the bottom right
    if place == 1 && clock.is_none() {
        place = 4;
    }
    // SAFETY: plain calls on a window that may be gone: they fail then.
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_err() {
            return None;
        }
        let scale = f64::from(GetDpiForWindow(h).max(96)) / 96.0;
        let work = work_of(h);
        let (w, ht) = (r.right - r.left, r.bottom - r.top);
        let shadow = (shadow_dip * scale).round() as i32;
        let (x, y) = match clock.filter(|_| place == 1) {
            None => {
                // 8 points from the edge, without the shadow room of the window
                let inset = (8.0 * scale).round() as i32 - shadow;
                let x = if matches!(place, 3 | 5) {
                    work.left + inset
                } else {
                    work.right - w - inset
                };
                let y = if matches!(place, 2 | 3) {
                    work.top + inset
                } else {
                    work.bottom - ht - inset
                };
                (x, y)
            }
            Some(at) => {
                let gap = (at.gap * scale).round() as i32;
                let a = at.rect;
                let x = (a.left + a.right) / 2 - w / 2;
                let y = if at.below {
                    a.bottom + gap - shadow
                } else {
                    a.top - gap - ht + shadow
                };
                let x = x.clamp(
                    work.left - shadow,
                    (work.left - shadow).max(work.right - w + shadow),
                );
                let y = y.clamp(
                    work.top - shadow,
                    (work.top - shadow).max(work.bottom - ht + shadow),
                );
                (x, y)
            }
        };
        Some((x, y))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_place_used() {
        use super::place_of;
        assert_eq!(place_of(0, false, 0), 1);
        assert_eq!(place_of(0, true, 0), 2);
        assert_eq!(place_of(0, false, 1), 4);
        assert_eq!(place_of(1, false, 2), 4);
        assert_eq!(place_of(5, false, 2), 5);
    }
}
