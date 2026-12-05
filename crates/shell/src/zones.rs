//! Window zones: a window dragged with the chosen key held falls into a part of the work area of its monitor. While it is
//! dragged the zones show over everything (the one under the mouse stronger), in a layered window that is click-through
//! and never active, its picture drawn pixel by pixel as in the original.

use logic::zones::{Zone, zone_at};
use std::cell::RefCell;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

#[derive(Default)]
struct State {
    zones: Vec<Zone>,
    key: i32,
    /// 0xRRGGBB.
    accent: u32,
    hooks: Vec<HWINEVENTHOOK>,
    moving: isize,
    track: usize,
    preview: usize,
    overlay: isize,
    /// What is drawn now, to draw only a change.
    shown: Option<(RECT, Option<usize>, usize, u32)>,
    /// The monitor and zone under the mouse while dragging.
    hot: Option<(RECT, usize)>,
    dragging: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

const EVENT_MOVESIZESTART: u32 = 0x000A;
const EVENT_MOVESIZEEND: u32 = 0x000B;

/// On or off (`ZonesOn`), with the zones, the key (`ZoneKey`: 0 Shift, 1 Ctrl, 2 Alt) and the accent colour 0xRRGGBB.
/// Called on the thread of the windows.
pub fn set(on: bool, zones: Vec<Zone>, key: i32, accent: u32) {
    STATE.with_borrow_mut(|s| {
        s.zones = zones;
        s.key = match key {
            1 => VK_CONTROL.0.into(),
            2 => VK_MENU.0.into(),
            _ => VK_SHIFT.0.into(),
        };
        s.accent = accent;
        if on && s.hooks.is_empty() {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            // SAFETY: the function lives as long as the program.
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_MOVESIZESTART,
                    EVENT_MOVESIZEEND,
                    None,
                    Some(on_event),
                    0,
                    0,
                    flags,
                )
            };
            if !hook.is_invalid() {
                s.hooks.push(hook);
            }
        } else if !on {
            for hook in s.hooks.drain(..) {
                // SAFETY: an own hook.
                let _ = unsafe { UnhookWinEvent(hook) };
            }
        }
    });
    if !on {
        hide();
    }
}

/// The zones over the monitor of the mouse for a moment (after the layout changed by its shortcut).
pub fn preview() {
    let mut at = POINT::default();
    // SAFETY: a local struct.
    if STATE.with_borrow(|s| s.dragging) || unsafe { GetCursorPos(&mut at) }.is_err() {
        return;
    }
    let (work, scale) = monitor_at(at);
    show(work, None, scale);
    // SAFETY: a timer of the thread with a function that lives as long as the program.
    let id = unsafe { SetTimer(None, 0, 1300, Some(preview_over)) };
    STATE.with_borrow_mut(|s| {
        if s.preview != 0 {
            // SAFETY: an own timer.
            let _ = unsafe { KillTimer(None, s.preview) };
        }
        s.preview = id;
    });
}

unsafe extern "system" fn preview_over(_: HWND, _: u32, id: usize, _: u32) {
    // SAFETY: an own timer.
    let _ = unsafe { KillTimer(None, id) };
    let dragging = STATE.with_borrow_mut(|s| {
        s.preview = 0;
        s.dragging
    });
    if !dragging {
        hide();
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
    if object != 0 || child != 0 {
        return;
    }
    if event == EVENT_MOVESIZESTART {
        // SAFETY: a timer of the thread with a function that lives as long as the program.
        let id = unsafe { SetTimer(None, 0, 30, Some(track)) };
        STATE.with_borrow_mut(|s| {
            s.moving = hwnd.0 as isize;
            s.track = id;
        });
        return;
    }
    // the zone lit while the window was let go: Windows tells the end a moment later, when the key may already be up
    let (place, zones) = STATE.with_borrow_mut(|s| {
        if s.track != 0 {
            // SAFETY: an own timer.
            let _ = unsafe { KillTimer(None, s.track) };
            s.track = 0;
        }
        let place = s.hot.filter(|_| s.dragging && s.moving == hwnd.0 as isize);
        s.moving = 0;
        (place, s.zones.clone())
    });
    hide();
    if let Some((work, i)) = place
        && let Some(z) = zones.get(i)
    {
        place_in_zone(hwnd, work, *z);
    }
}

unsafe extern "system" fn track(_: HWND, _: u32, _: usize, _: u32) {
    let key = STATE.with_borrow(|s| s.key);
    let mut at = POINT::default();
    // SAFETY: plain calls and a local struct.
    let held = unsafe { GetAsyncKeyState(key) } as u16 & 0x8000 != 0;
    if !held || unsafe { GetCursorPos(&mut at) }.is_err() {
        hide();
        return;
    }
    let (work, scale) = monitor_at(at);
    let (w, h) = (
        (work.right - work.left) as f64,
        (work.bottom - work.top) as f64,
    );
    let (x, y) = (
        f64::from(at.x - work.left) / w,
        f64::from(at.y - work.top) / h,
    );
    let hot = STATE.with_borrow_mut(|s| {
        let hot = zone_at(&s.zones, x, y);
        s.dragging = true;
        s.hot = hot.map(|i| (work, i));
        hot
    });
    show(work, hot, scale);
}

/// The work area of the monitor at a point, in pixels, and its scale.
fn monitor_at(at: POINT) -> (RECT, f64) {
    // SAFETY: a local struct with its size.
    unsafe {
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (info.rcWork, f64::from(dx) / 96.0)
    }
}

/// The window lies in the zone: what is seen of it, without its invisible resize border.
pub(crate) fn place_in_zone(hwnd: HWND, work: RECT, z: Zone) {
    let (w, h) = (
        f64::from(work.right - work.left),
        f64::from(work.bottom - work.top),
    );
    let (mut whole, mut seen) = (RECT::default(), RECT::default());
    // SAFETY: plain calls on a window of another program, which may be gone: they fail then.
    unsafe {
        let mut border = RECT::default();
        if GetWindowRect(hwnd, &mut whole).is_ok()
            && DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut seen).cast(),
                size_of::<RECT>() as u32,
            )
            .is_ok()
        {
            border = RECT {
                left: seen.left - whole.left,
                top: seen.top - whole.top,
                right: whole.right - seen.right,
                bottom: whole.bottom - seen.bottom,
            };
        }
        let _ = SetWindowPos(
            hwnd,
            None,
            work.left + (z.x * w) as i32 - border.left,
            work.top + (z.y * h) as i32 - border.top,
            (z.w * w) as i32 + border.left + border.right,
            (z.h * h) as i32 + border.top + border.bottom,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn hide() {
    let overlay = STATE.with_borrow_mut(|s| {
        s.dragging = false;
        s.hot = None;
        s.shown.take().map(|_| s.overlay)
    });
    if let Some(overlay) = overlay {
        // SAFETY: the own window.
        let _ = unsafe { ShowWindow(HWND(overlay as *mut _), SW_HIDE) };
    }
}

unsafe extern "system" fn procedure(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the arguments Windows gave.
    unsafe { DefWindowProcW(h, message, w, l) }
}

fn overlay() -> Option<HWND> {
    let known = STATE.with_borrow(|s| s.overlay);
    if known != 0 {
        return Some(HWND(known as *mut _));
    }
    // SAFETY: plain calls; the window procedure of Windows.
    let window = unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: w!("HeMiDockRs.Zones"),
            ..Default::default()
        });
        let ex =
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        CreateWindowExW(
            ex,
            w!("HeMiDockRs.Zones"),
            w!("HeMiDockRs zones"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )
        .ok()?
    };
    STATE.with_borrow_mut(|s| s.overlay = window.0 as isize);
    Some(window)
}

fn show(work: RECT, hot: Option<usize>, scale: f64) {
    let (zones, accent, same) = STATE.with_borrow(|s| {
        let key = (work, hot, s.zones.len(), s.accent);
        (s.zones.clone(), s.accent, s.shown == Some(key))
    });
    if same {
        return;
    }
    let Some(window) = overlay() else { return };
    let (w, h) = (work.right - work.left, work.bottom - work.top);
    let pixels = picture(w as usize, h as usize, &zones, hot, accent, scale);
    draw(window, work, &pixels);
    STATE.with_borrow_mut(|s| s.shown = Some((work, hot, zones.len(), accent)));
    // SAFETY: the own window.
    let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
}

/// Each zone a rounded field in the accent (stronger under the mouse) with a line around it; premultiplied BGRA.
fn picture(
    w: usize,
    h: usize,
    zones: &[Zone],
    hot: Option<usize>,
    accent: u32,
    scale: f64,
) -> Vec<u32> {
    let (r, g, b) = (accent >> 16 & 0xFF, accent >> 8 & 0xFF, accent & 0xFF);
    let premul = |a: u32| (a << 24) | ((r * a / 255) << 16) | ((g * a / 255) << 8) | (b * a / 255);
    let mut pixels = vec![0u32; w * h];
    let line = premul(0x90);
    let radius = (8.0 * scale).round() as i64;
    let margin = (6.0 * scale).round() as i64;
    let thick = ((1.5 * scale).round() as i64).max(1);
    let (wf, hf) = (w as f64, h as f64);
    for (i, z) in zones.iter().enumerate() {
        let fill = premul(if hot == Some(i) { 0x48 } else { 0x12 });
        let (x0, y0) = ((z.x * wf) as i64 + margin, (z.y * hf) as i64 + margin);
        let (x1, y1) = (
            ((z.x + z.w) * wf) as i64 - margin,
            ((z.y + z.h) * hf) as i64 - margin,
        );
        for y in y0.max(0)..y1.min(h as i64) {
            for x in x0.max(0)..x1.min(w as i64) {
                // the distance into the rounded corner (0 outside the corners)
                let cx = if x < x0 + radius {
                    x0 + radius - x
                } else if x >= x1 - radius {
                    x - (x1 - radius - 1)
                } else {
                    0
                };
                let cy = if y < y0 + radius {
                    y0 + radius - y
                } else if y >= y1 - radius {
                    y - (y1 - radius - 1)
                } else {
                    0
                };
                let d = if cx > 0 && cy > 0 {
                    ((cx * cx + cy * cy) as f64).sqrt()
                } else {
                    cx.max(cy) as f64
                };
                if d > radius as f64 {
                    continue;
                }
                let edge = d > (radius - thick) as f64
                    || x < x0 + thick
                    || x >= x1 - thick
                    || y < y0 + thick
                    || y >= y1 - thick;
                pixels[y as usize * w + x as usize] = if edge { line } else { fill };
            }
        }
    }
    pixels
}

fn draw(window: HWND, work: RECT, pixels: &[u32]) {
    let (w, h) = (work.right - work.left, work.bottom - work.top);
    // SAFETY: the bitmap has w × h × 4 bytes; every object made here is deleted.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        if let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
            let old = SelectObject(dc, bitmap.into());
            let at = POINT {
                x: work.left,
                y: work.top,
            };
            let size = SIZE { cx: w, cy: h };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            let _ = UpdateLayeredWindow(
                window,
                Some(screen),
                Some(&at),
                Some(&size),
                Some(dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
        }
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_of_two_columns() {
        let zones = logic::zones::layout(0, "");
        let p = picture(200, 100, &zones, Some(1), 0x0078D4, 1.0);
        // around the zones: nothing; inside: a soft or a stronger tint; at the edge: the line
        assert_eq!(p[0], 0);
        assert_eq!(p[50 * 200 + 50] >> 24, 0x12);
        assert_eq!(p[50 * 200 + 150] >> 24, 0x48);
        assert_eq!(p[50 * 200 + 6] >> 24, 0x90);
    }
}
