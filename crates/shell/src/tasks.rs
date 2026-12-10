//! The windows the taskbar shows, and what their apps tell about them (progress, a small picture, a call for attention).

use crate::programs;
use crate::taskbar::process_of;
use crate::tray::IconHandle;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, Result, w};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskWindow {
    pub handle: isize,
    pub title: String,
    /// The program, or `shell:AppsFolder\…` of a packaged app.
    pub app: String,
    /// The program file, also of a packaged app.
    pub program: String,
    /// The program in the same folder that started this one (Steam shows its window from a helper).
    pub main: Option<String>,
    pub app_id: Option<String>,
    /// From 0 to 1.
    pub progress: Option<f32>,
    pub overlay: Option<Arc<IconHandle>>,
    pub flashing: bool,
    pub active: bool,
}

impl TaskWindow {
    pub fn hwnd(&self) -> HWND {
        HWND(self.handle as *mut _)
    }

    /// The window in front is minimized, any other one comes forward.
    pub fn activate(&self) {
        let h = self.hwnd();
        // SAFETY: plain calls, they fail for a window that is gone.
        unsafe {
            if GetForegroundWindow() == h && !IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_MINIMIZE);
            } else {
                programs::bring_forward(h);
            }
        }
    }

    pub fn minimized(&self) -> bool {
        // SAFETY: a plain call.
        unsafe { IsIconic(self.hwnd()) }.as_bool()
    }

    /// Ends the program at once, without saving anything. Not those that belong to Windows: more than this window would go.
    pub fn kill(&self) {
        if self.can_be_killed() {
            programs::kill(process_of(self.hwnd()));
        }
    }

    pub fn can_be_killed(&self) -> bool {
        let file = self.program.rsplit('\\').next().unwrap_or_default();
        let shared = ["explorer.exe", "ApplicationFrameHost.exe"];
        !shared.iter().any(|s| file.eq_ignore_ascii_case(s))
    }

    pub fn close(&self) {
        // SAFETY: a message without pointers.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// What does not change while a window lives.
#[derive(Clone)]
struct Origin {
    process: u32,
    program: String,
    main: Option<String>,
    package: Option<String>,
}

impl Origin {
    fn new(process: u32) -> Option<Origin> {
        let program = programs::program(process)?;
        let packaged = program.contains(r"\WindowsApps\") || !programs::has_icon(&program);
        let package = packaged.then(|| programs::package_app(process)).flatten();
        let main = programs::parent(process)
            .and_then(programs::program)
            .filter(|main| helps(&program, main));
        Some(Origin {
            process,
            program,
            main,
            package,
        })
    }
}

impl Origin {
    /// The window of the question for administrator rights: its process (consent.exe) cannot be opened any more
    /// (Windows 11 2026), so it is known by its class (the user, 2026-12-09: it was in Alt+Tab, not in the dock).
    fn uac(h: HWND, process: u32) -> Option<Origin> {
        if !class(h).starts_with("$$$Secure UAP") {
            return None;
        }
        let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        Some(Origin {
            process,
            program: format!(r"{windows}\System32\consent.exe"),
            main: None,
            package: None,
        })
    }
}

/// Is `helper` in the folder of `main`? Explorer starts most programs, so nothing from Windows counts.
fn helps(helper: &str, main: &str) -> bool {
    let (helper, main) = (helper.to_lowercase(), main.to_lowercase());
    let windows = std::env::var("SystemRoot").unwrap_or_default();
    let folder = main.rfind('\\').map_or("", |i| &main[..=i]);
    let in_windows = main.starts_with(&windows.to_lowercase());
    !folder.is_empty() && !in_windows && helper != main && helper.starts_with(folder)
}

#[derive(Default)]
struct Notes {
    flashing: bool,
    progress: Option<f32>,
    /// When the app took the progress away: some do it between two values.
    ended: Option<(f32, Instant)>,
    overlay: Option<Arc<IconHandle>>,
}

impl Notes {
    fn progress(&self) -> Option<f32> {
        const KEPT: Duration = Duration::from_secs(2);
        let kept = self.ended.filter(|(_, at)| at.elapsed() < KEPT);
        self.progress.or(kept.map(|(value, _)| value))
    }
}

struct State {
    window: HWND,
    changed: Box<dyn Fn()>,
    message: u32,
    hooks: Cell<[HWINEVENTHOOK; 2]>,
    /// In the order they came.
    known: RefCell<Vec<isize>>,
    origins: RefCell<HashMap<isize, Origin>>,
    notes: RefCell<HashMap<isize, Notes>>,
    active: Cell<isize>,
}

thread_local! {
    static STATE: RefCell<Option<Rc<State>>> = const { RefCell::new(None) };
}

/// One in a program.
pub struct Tasks(Rc<State>);

impl Tasks {
    /// `changed` is called when the windows may be different.
    pub fn new(changed: impl Fn() + 'static) -> Result<Tasks> {
        const CLASS: PCWSTR = w!("HeMiDock.Tasks");
        // SAFETY: plain calls; the window procedure lives as long as the program.
        let (window, message) = unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: CLASS,
                ..Default::default()
            });
            let (ex, style) = (WS_EX_TOOLWINDOW, WS_POPUP);
            let window = CreateWindowExW(
                ex,
                CLASS,
                None,
                style,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            (window, RegisterWindowMessageW(w!("SHELLHOOK")))
        };
        // SAFETY: the function lives as long as the program.
        let hook = |first, last| unsafe {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            SetWinEventHook(first, last, None, Some(on_event), 0, 0, flags)
        };
        let state = Rc::new(State {
            window,
            changed: Box::new(changed),
            message,
            // Windows says nothing to the taskbar about windows their app only hides
            hooks: Cell::new([
                hook(EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
                hook(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            ]),
            known: RefCell::default(),
            origins: RefCell::default(),
            notes: RefCell::default(),
            // SAFETY: a plain call.
            active: Cell::new(unsafe { GetForegroundWindow() }.0 as isize),
        });
        STATE.set(Some(state.clone()));
        // SAFETY: the own window.
        let _ = unsafe { RegisterShellHookWindow(window) };
        Ok(Tasks(state))
    }

    /// The window that takes what apps show on their taskbar icon, for `Tray::new`.
    pub fn window(&self) -> HWND {
        self.0.window
    }

    pub fn list(&self) -> Vec<TaskWindow> {
        let s = &self.0;
        let open = on_taskbar();
        // nothing stays borrowed: calls to the shell can let other messages in
        let mut known = s.known.borrow().clone();
        known.retain(|h| open.contains(h));
        let new: Vec<isize> = open.into_iter().filter(|h| !known.contains(h)).collect();
        known.extend(new);
        *s.known.borrow_mut() = known.clone();
        s.origins.borrow_mut().retain(|h, _| known.contains(h));
        s.notes.borrow_mut().retain(|h, _| known.contains(h));
        let each = known.iter().filter_map(|&handle| {
            let h = HWND(handle as *mut _);
            let process = process_of(h);
            let origin = s.origins.borrow().get(&handle).cloned();
            let origin = match origin {
                Some(o) if o.process == process => o,
                _ => {
                    let o = Origin::new(process).or_else(|| Origin::uac(h, process))?;
                    s.origins.borrow_mut().insert(handle, o.clone());
                    o
                }
            };
            let frame = origin.program.ends_with(r"\ApplicationFrameHost.exe");
            let app_id = programs::window_app(h).or_else(|| origin.package.clone());
            // the app itself, not the program that only shows its window
            let app = match &app_id {
                Some(id) if frame || origin.package.is_some() => {
                    format!(r"shell:AppsFolder\{id}")
                }
                _ => origin.program.clone(),
            };
            let notes = s.notes.borrow();
            let note = notes.get(&handle);
            Some(TaskWindow {
                handle,
                title: title(h),
                app,
                program: origin.program,
                main: origin.main,
                app_id,
                progress: note.and_then(Notes::progress),
                overlay: note.and_then(|n| n.overlay.clone()),
                flashing: note.is_some_and(|n| n.flashing),
                active: s.active.get() == handle,
            })
        });
        each.collect()
    }
}

impl Drop for Tasks {
    fn drop(&mut self) {
        STATE.take();
        for h in self.0.hooks.take() {
            // SAFETY: the hooks were made on this thread.
            let _ = unsafe { UnhookWinEvent(h) };
        }
        // SAFETY: the own window, on its thread.
        unsafe {
            let _ = DeregisterShellHookWindow(self.0.window);
            let _ = DestroyWindow(self.0.window);
        }
    }
}

fn title(h: HWND) -> String {
    let mut text = [0u16; 512];
    // SAFETY: the buffer passes its length.
    let n = unsafe { GetWindowTextW(h, &mut text) };
    String::from_utf16_lossy(&text[..n as usize])
}

fn class(h: HWND) -> String {
    let mut text = [0u16; 128];
    // SAFETY: the buffer passes its length.
    let n = unsafe { GetClassNameW(h, &mut text) };
    String::from_utf16_lossy(&text[..n as usize])
}

/// All windows of the taskbar.
fn on_taskbar() -> Vec<isize> {
    extern "system" fn each(h: HWND, list: LPARAM) -> BOOL {
        if belongs(h) {
            // SAFETY: the list lives through EnumWindows below.
            unsafe { (*(list.0 as *mut Vec<isize>)).push(h.0 as isize) };
        }
        true.into()
    }
    let mut all: Vec<isize> = vec![];
    // SAFETY: the function gets the pointer to the list only during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    all
}

fn belongs(h: HWND) -> bool {
    left_out_why(h).is_none()
}

/// Why a window is not on the taskbar (`getShowInTaskbar` and `CanAddToTaskbar` of the original), none when it is.
fn left_out_why(h: HWND) -> Option<&'static str> {
    // SAFETY: plain calls, they fail for a window that is gone.
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return Some("hidden");
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        let wants = ex.contains(WS_EX_APPWINDOW);
        let owned = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        let quiet = ex.contains(WS_EX_NOACTIVATE);
        if ex.contains(WS_EX_TOOLWINDOW) {
            return Some("tool window");
        }
        if !wants && owned {
            return Some("owned");
        }
        if !wants && quiet {
            return Some("no activate");
        }
        let mut cloaked = 0u32;
        let size = size_of::<u32>() as u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size);
        if cloaked != 0 {
            return Some(match cloaked {
                1 => "cloaked by its app",
                2 => "cloaked by the shell (another desktop)",
                _ => "cloaked",
            });
        }
        if !GetPropW(h, w!("ITaskList_Deleted")).is_invalid() {
            return Some("deleted from the taskbar");
        }
        // windows of Windows itself, like the search
        let of_shell = [
            "ApplicationFrameWindow",
            "Windows.UI.Core.CoreWindow",
            "StartMenuSizingFrame",
            "Shell_LightDismissOverlay",
        ];
        (!ex.contains(WS_EX_WINDOWEDGE) && of_shell.contains(&class(h).as_str()))
            .then_some("shell window")
    }
}

/// For the debug log: the shown windows with a caption that are not on the taskbar, with their class, the file name of
/// their program and why (titles are left out: they can be private).
pub fn left_out() -> Vec<String> {
    extern "system" fn each(h: HWND, list: LPARAM) -> BOOL {
        // SAFETY: the list lives through EnumWindows below.
        let list = unsafe { &mut *(list.0 as *mut Vec<String>) };
        // SAFETY: plain calls, they fail for a window that is gone.
        let caption = unsafe {
            IsWindowVisible(h).as_bool()
                && WINDOW_STYLE(GetWindowLongW(h, GWL_STYLE) as u32).contains(WS_CAPTION)
        };
        if caption && let Some(why) = left_out_why(h) {
            let program = programs::program(process_of(h)).unwrap_or_default();
            let file = program.rsplit('\\').next().unwrap_or_default();
            list.push(format!("{:X} {} {file}: {why}", h.0 as usize, class(h)));
        }
        true.into()
    }
    let mut all: Vec<String> = vec![];
    // SAFETY: the function gets the pointer to the list only during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    all
}

/// Apps set their progress and pictures again, for the taskbar that is first now.
pub(crate) fn announce() {
    // SAFETY: numbers only; it waits for nobody.
    unsafe {
        let message = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
        for h in on_taskbar() {
            let _ = SendNotifyMessageW(HWND(h as *mut _), message, WPARAM(0), LPARAM(0));
        }
    }
}

impl State {
    fn note(&self, window: isize, change: impl FnOnce(&mut Notes)) {
        change(self.notes.borrow_mut().entry(window).or_default());
    }

    /// What the taskbar of Windows gets.
    fn shell_hook(&self, what: usize, window: isize) {
        const HIGH: u32 = 0x8000;
        const FLASH: u32 = HSHELL_REDRAW | HIGH;
        const RUDE: u32 = HSHELL_WINDOWACTIVATED | HIGH;
        match what as u32 {
            HSHELL_WINDOWACTIVATED | RUDE => {
                self.active.set(window);
                self.note(window, |n| n.flashing = false);
            }
            FLASH => {
                let active = self.active.get() == window;
                self.note(window, |n| n.flashing = !active);
            }
            HSHELL_REDRAW => self.note(window, |n| n.flashing = false),
            HSHELL_GETMINRECT => return,
            _ => {}
        }
        (self.changed)();
    }

    /// What apps tell through `ITaskbarList`.
    fn taskbar_list(&self, message: u32, wp: WPARAM, lp: LPARAM) {
        let window = wp.0 as isize;
        match message {
            64 => {
                // ITaskbarList scales completed / total to 0 – 0xFFFF, not to percent
                let value = (lp.0 as f32 / 65535.0).clamp(0.0, 1.0);
                self.note(window, |n| n.progress = Some(value));
            }
            65 if lp.0 == 0 => self.note(window, |n| {
                if let Some(value) = n.progress.take() {
                    n.ended = Some((value, Instant::now()));
                }
            }),
            65 => self.note(window, |n| n.progress = n.progress.or(Some(0.0))),
            79 => {
                let icon = IconHandle::copy(lp.0 as usize);
                self.note(window, |n| n.overlay = icon);
            }
            _ => return,
        }
        (self.changed)();
    }
}

fn state() -> Option<Rc<State>> {
    STATE.with_borrow(Clone::clone)
}

extern "system" fn on_event(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    // only whole windows that are on the taskbar, or could come there
    if object != 0 || child != 0 {
        return;
    }
    if let Some(s) = state()
        && (s.known.borrow().contains(&(window.0 as isize)) || belongs(window))
    {
        (s.changed)();
    }
}

extern "system" fn procedure(hwnd: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(s) = state() {
        if m == s.message {
            s.shell_hook(wp.0, lp.0);
            return LRESULT(0);
        }
        if (WM_USER + 50..WM_USER + 100).contains(&m) {
            s.taskbar_list(m - WM_USER, wp, lp);
            return LRESULT(0);
        }
    }
    // SAFETY: the parameters Windows gave.
    unsafe { DefWindowProcW(hwnd, m, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_are_in_the_folder_of_their_app() {
        let steam = r"C:\Steam\steam.exe";
        assert!(helps(r"C:\steam\bin\steamwebhelper.exe", steam));
        assert!(!helps(steam, steam));
        assert!(!helps(r"C:\Other\a.exe", steam));
        let explorer = std::env::var("SystemRoot").unwrap() + r"\explorer.exe";
        let notepad = std::env::var("SystemRoot").unwrap() + r"\notepad.exe";
        assert!(!helps(&notepad, &explorer));
    }

    #[test]
    fn apps_tell_about_their_windows() {
        let tasks = Tasks::new(|| {}).unwrap();
        let s = &tasks.0;
        let send = |m, w: usize, l| procedure(s.window, m, WPARAM(w), LPARAM(l));
        let progress = || s.notes.borrow()[&7].progress();
        send(WM_USER + 64, 7, 0x8000);
        let half = progress().unwrap();
        assert!((half - 0.5).abs() < 0.001);
        // kept for a moment
        send(WM_USER + 65, 7, 0);
        assert_eq!(progress(), Some(half));
        s.active.set(0);
        send(s.message, (HSHELL_REDRAW | 0x8000) as usize, 7);
        assert!(s.notes.borrow()[&7].flashing);
        send(s.message, HSHELL_WINDOWACTIVATED as usize, 7);
        assert!(!s.notes.borrow()[&7].flashing);
        assert_eq!(s.active.get(), 7);
        // the real windows; notes of windows that are gone go too
        for w in tasks.list() {
            assert!(!w.app.is_empty() && w.program.contains('\\'), "{w:?}");
        }
        assert!(s.notes.borrow().is_empty());
    }
}
