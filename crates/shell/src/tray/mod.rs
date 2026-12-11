//! The notification area: an invisible window that takes the messages of apps before the taskbar of Explorer gets them.
//!
//! It has its own thread: apps wait for the answer, and a busy dock must not hold them.

mod bars;
mod follow;
mod icon;

pub use follow::follow;
pub use icon::{IconHandle, MouseButton, MouseEvent, TrayIcon};

use crate::taskbar::explorer_taskbar;
use crate::tasks::{self, Tasks};
use icon::{Icons, Message};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

const TRAY: PCWSTR = w!("Shell_TrayWnd");
const NOTIFY: PCWSTR = w!("TrayNotifyWnd");
/// The window `ITaskbarList` of apps writes to.
const LIST: PCWSTR = w!("TaskbandHWND");

struct Shared {
    icons: Mutex<Icons>,
    /// The dock hides by itself, for apps that ask.
    auto_hide: AtomicBool,
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn icons(&self) -> MutexGuard<'_, Icons> {
        self.icons.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Tray {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    id: u32,
}

impl Tray {
    /// `changed` is called on another thread when an icon comes, changes or goes. What apps show on their taskbar icon goes to
    /// `tasks` from now on.
    pub fn new(tasks: &Tasks, changed: impl Fn() + Send + Sync + 'static) -> Result<Tray> {
        let list = tasks.window().0 as usize;
        let shared = Arc::new(Shared {
            icons: Mutex::default(),
            auto_hide: AtomicBool::default(),
            changed: Box::new(changed),
        });
        let (ready, started) = mpsc::channel();
        let for_thread = shared.clone();
        let thread = std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || {
                let server = Server::start(for_thread, list);
                // SAFETY: a plain call.
                let id = unsafe { GetCurrentThreadId() };
                let _ = ready.send(server.as_ref().map(|_| id).map_err(Clone::clone));
                if server.is_ok() {
                    run();
                }
                SERVER.take();
            })
            .map_err(|_| Error::from_thread())?;
        let id = started.recv().map_err(|_| Error::from_thread())??;
        tasks::announce();
        Ok(Tray {
            shared,
            thread: Some(thread),
            id,
        })
    }

    pub fn icons(&self) -> Vec<TrayIcon> {
        self.shared.icons().all.clone()
    }

    /// Drops the icons whose app ended without taking them away. True when there were some.
    pub fn forget_dead(&self) -> bool {
        self.shared.icons().forget_dead()
    }

    /// Where an icon is drawn (some apps open their window there).
    pub fn set_place(&self, icon: &TrayIcon, place: RECT) {
        let id = icon.identifier();
        let mut icons = self.shared.icons();
        if let Some(i) = icons.all.iter_mut().find(|i| i.identifier() == id) {
            i.place = Some(place);
        }
    }

    pub fn set_auto_hide(&self, on: bool) {
        self.shared.auto_hide.store(on, Ordering::Relaxed);
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: the thread has its queue, it made windows.
        let asked = unsafe { PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(thread)) = (asked, self.thread.take()) {
            let _ = thread.join();
            tasks::announce();
        }
    }
}

type Error = windows::core::Error;

/// Apps add their icons again, to whoever is the first taskbar now.
pub(crate) fn announce() {
    // SAFETY: numbers only; it waits for nobody.
    unsafe {
        let message = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SendNotifyMessageW(HWND_BROADCAST, message, WPARAM(0), LPARAM(0));
    }
}

/// The part on the thread of the tray.
struct Server {
    shared: Arc<Shared>,
    tray: HWND,
    /// The last taskbar that came over the window here.
    over: Cell<HWND>,
}

thread_local! {
    static SERVER: RefCell<Option<Rc<Server>>> = const { RefCell::new(None) };
}

impl Server {
    fn start(shared: Arc<Shared>, list: usize) -> Result<()> {
        // SAFETY: plain calls; the window procedure lives as long as the program.
        let tray = unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            for class in [TRAY, NOTIFY] {
                RegisterClassW(&WNDCLASSW {
                    style: CS_DBLCLKS,
                    lpfnWndProc: Some(procedure),
                    hInstance: instance,
                    lpszClassName: class,
                    ..Default::default()
                });
            }
            let width = GetSystemMetrics(SM_CXSCREEN);
            let clip = WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
            let tray = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                TRAY,
                w!(""),
                WS_POPUP | clip,
                0,
                0,
                width,
                23,
                None,
                None,
                Some(instance),
                None,
            )?;
            let style = WS_CHILD | clip;
            let (ex, parent) = (WINDOW_EX_STYLE(0), Some(tray));
            let instance = Some(instance);
            if let Err(e) = CreateWindowExW(
                ex, NOTIFY, None, style, 0, 0, width, 23, parent, None, instance, None,
            ) {
                let _ = DestroyWindow(tray);
                return Err(e);
            }
            SetPropW(tray, LIST, Some(HANDLE(list as *mut _)))?;
            tray
        };
        let server = Rc::new(Server {
            shared,
            tray,
            over: Cell::default(),
        });
        SERVER.set(Some(server.clone()));
        if let Some(explorer) = explorer_taskbar() {
            order(explorer, HWND_BOTTOM);
        }
        order(tray, HWND_TOPMOST);
        // SAFETY: a call on the own window; the timer ends with it.
        unsafe { SetTimer(Some(tray), 1, 100, None) };
        announce();
        Ok(())
    }

    /// Windows gives messages to the first window of the class: it has to be the one here.
    fn stay_first(&self) {
        // SAFETY: text constants.
        let first = unsafe { FindWindowW(TRAY, w!("")) }.unwrap_or_default();
        if first == self.tray || first.is_invalid() {
            return;
        }
        order(self.tray, HWND_TOPMOST);
        // Only a new taskbar is an Explorer started later: apps gave it their icons meanwhile. The same one only came forward
        // (after every full screen); to announce the taskbar then slowed the whole PC down.
        if self.over.replace(first) != first {
            announce();
        }
    }

    /// The answer, or None when the message is for Explorer.
    fn copy_data(&self, kind: usize, data: &[u8]) -> Option<LRESULT> {
        match kind {
            0 => bars::answer(
                data,
                self.tray,
                self.shared.auto_hide.load(Ordering::Relaxed),
            ),
            1 => {
                let message = Message::read(data)?;
                let taken = self.shared.icons().apply(&message);
                // a balloon: a notification of Windows, so the message is not lost
                if let Some((title, text)) = message.balloon() {
                    let app = self.shared.icons().name_of(&message);
                    let title = if title.is_empty() {
                        app.clone()
                    } else {
                        title.to_string()
                    };
                    let text = text.to_string();
                    // its icon in the list of the notifications: of the program, not of the dock
                    let program = self.shared.icons().path_of(&message);
                    crate::notify::remember(&title, &program);
                    std::thread::spawn(move || crate::notify::toast(&title, &text, &app, &program));
                }
                (self.shared.changed)();
                taken.then_some(LRESULT(1))
            }
            3 => {
                let place = self.shared.icons().place(data)?;
                Some(LRESULT(place as i32 as isize))
            }
            _ => None,
        }
    }

    fn message(&self, hwnd: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_COPYDATA if lp.0 != 0 => {
                // SAFETY: Windows copied the data into this process for the time of the message.
                let (kind, data) = unsafe {
                    let c = &*(lp.0 as *const COPYDATASTRUCT);
                    let data = if c.lpData.is_null() {
                        &[]
                    } else {
                        std::slice::from_raw_parts(c.lpData.cast::<u8>(), c.cbData as usize)
                    };
                    (c.dwData, data)
                };
                if let Some(r) = self.copy_data(kind, data) {
                    return r;
                }
            }
            WM_TIMER => {
                self.stay_first();
                return LRESULT(0);
            }
            // an app showed the hidden taskbar: this window stays invisible
            WM_WINDOWPOSCHANGED => {
                // SAFETY: Windows passes the struct with this message.
                let shown = unsafe { (*(lp.0 as *const WINDOWPOS)).flags }.contains(SWP_SHOWWINDOW);
                if shown && hwnd == self.tray {
                    // SAFETY: calls on the own window.
                    unsafe {
                        let style = GetWindowLongW(hwnd, GWL_STYLE) & !(WS_VISIBLE.0 as i32);
                        SetWindowLongW(hwnd, GWL_STYLE, style);
                    }
                }
            }
            _ => {}
        }
        if matches!(m, WM_COPYDATA | WM_ACTIVATEAPP | WM_COMMAND) || m >= WM_USER {
            return forward(m, wp, lp);
        }
        // SAFETY: the parameters Windows gave.
        unsafe { DefWindowProcW(hwnd, m, wp, lp) }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // SAFETY: the own window, on its thread; the inner one goes with it.
        unsafe {
            let _ = RemovePropW(self.tray, LIST);
            let _ = DestroyWindow(self.tray);
        }
        // apps give their icons back to Explorer
        announce();
    }
}

/// To the taskbar of Explorer.
pub(crate) fn forward(m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(explorer) = explorer_taskbar() else {
        return LRESULT(0);
    };
    let mut answer = 0;
    // SAFETY: the parameters live through the call. An Explorer that does not answer holds the apps for 2 seconds at most.
    unsafe {
        if m == WM_USER + 372 {
            let _ = PostMessageW(Some(explorer), m, wp, lp);
        } else {
            SendMessageTimeoutW(
                explorer,
                m,
                wp,
                lp,
                SMTO_ABORTIFHUNG,
                2000,
                Some(&mut answer),
            );
        }
    }
    LRESULT(answer as isize)
}

fn order(window: HWND, after: HWND) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: a plain call, it fails for a window that is gone.
    let _ = unsafe { SetWindowPos(window, Some(after), 0, 0, 0, 0, flags) };
}

fn run() {
    let mut m = MSG::default();
    // SAFETY: the usual loop with a local struct.
    unsafe {
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
    }
}

extern "system" fn procedure(hwnd: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let server = SERVER.with_borrow(Clone::clone);
    match server {
        Some(s) => s.message(hwnd, m, wp, lp),
        // SAFETY: the parameters Windows gave.
        None => unsafe { DefWindowProcW(hwnd, m, wp, lp) },
    }
}
