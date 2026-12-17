//! Windows of the dock: no frame, on top, transparent, drawn by the compositor.

use crate::{Gfx, Palette, Rect, acrylic, theme};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::{Condvar, Mutex, Once, OnceLock, PoisonError};
use windows::System::DispatcherQueueController;
use windows::UI::Color as UiColor;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionClip, CompositionGraphicsDevice, CompositionRoundedRectangleGeometry,
    CompositionShape, Compositor, ContainerVisual, ShapeVisual, SpriteVisual, Visual,
};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::System::WinRT::Composition::{
    ICompositionGraphicsDeviceInterop, ICompositorDesktopInterop, ICompositorInterop,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, Result, h, w};
use windows_numerics::Vector2;

/// What all windows of the thread share.
pub struct Ui {
    gfx: Gfx,
    compositor: Compositor,
    graphics: CompositionGraphicsDevice,
    palette: Cell<Palette>,
    speed: Cell<f32>,
    /// Frosted glass: 0 = as Windows has its transparency, 1 = always, 2 = never.
    glass: Cell<i32>,
    /// Lighter drawing: solid panels and no animations.
    lighter: Cell<bool>,
    /// How solid the frosted glass is (`BackgroundOpacity`, 10 – 100; 30 is the acrylic of Windows).
    opacity: Cell<f64>,
    /// `ThemeMode` and the own accent colour of the settings.
    theme: Cell<(i32, Option<u32>)>,
    /// All windows, to tell them of another look.
    windows: RefCell<Vec<isize>>,
    /// The windows without a frame cast the small soft shadow of Windows ("Shadow"); else none.
    shadow: Cell<bool>,
    _queue: DispatcherQueueController,
}

impl Ui {
    /// Once, on the thread of the interface.
    pub fn new() -> Result<Rc<Ui>> {
        // SAFETY: plain calls of Windows; the queue lives as long as the compositor.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            // OLE (single-threaded COM and more): things dropped from other programs
            windows::Win32::System::Ole::OleInitialize(None)?;
            let queue = CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            })?;
            let compositor = Compositor::new()?;
            let gfx = Gfx::new()?;
            let interop: ICompositorInterop = compositor.cast()?;
            let graphics = interop.CreateGraphicsDevice(&gfx.device())?;
            Ok(Rc::new(Ui {
                gfx,
                compositor,
                graphics,
                palette: Cell::new(Palette::of_windows()),
                speed: Cell::new(1.0),
                glass: Cell::new(0),
                lighter: Cell::new(false),
                opacity: Cell::new(30.0),
                theme: Cell::new((0, None)),
                windows: RefCell::default(),
                shadow: Cell::new(true),
                _queue: queue,
            }))
        }
    }

    pub fn gfx(&self) -> &Gfx {
        &self.gfx
    }
    pub fn compositor(&self) -> &Compositor {
        &self.compositor
    }
    pub(crate) fn graphics(&self) -> &CompositionGraphicsDevice {
        &self.graphics
    }
    /// How many times longer the animations take; 0 = no animations (also with the lighter drawing).
    pub fn speed(&self) -> f32 {
        if self.lighter.get() {
            0.0
        } else {
            self.speed.get()
        }
    }

    /// Frosted glass behind the windows now.
    pub fn glass(&self) -> bool {
        !self.lighter.get()
            && match self.glass.get() {
                1 => true,
                2 => false,
                _ => theme::windows_transparency(),
            }
    }

    pub fn lighter(&self) -> bool {
        self.lighter.get()
    }

    /// The frosted glass (`GlassMode`) and the lighter drawing; every window takes them as another theme.
    pub fn set_look(&self, glass: i32, lighter: bool, opacity: f64) {
        let opacity = opacity.clamp(10.0, 100.0);
        let old = (
            self.glass.replace(glass),
            self.lighter.replace(lighter),
            self.opacity.replace(opacity),
        );
        crate::fade::set_speed(self.speed());
        if old == (glass, lighter, opacity) {
            return;
        }
        let all = self.windows.borrow().clone();
        for h in all {
            // SAFETY: a message without pointers; it fails for a window that is gone.
            unsafe { SendMessageW(HWND(h as *mut _), WM_SETTINGCHANGE, None, None) };
        }
    }
    /// Light or dark as the settings say and their own accent colour (0xRRGGBB); every window takes them as another
    /// theme.
    pub fn set_theme(&self, mode: i32, accent: Option<u32>) {
        if self.theme.replace((mode, accent)) == (mode, accent) {
            return;
        }
        self.palette.set(Palette::of(mode, accent));
        let all = self.windows.borrow().clone();
        for h in all {
            // SAFETY: a message without pointers; it fails for a window that is gone.
            unsafe { SendMessageW(HWND(h as *mut _), WM_SETTINGCHANGE, None, None) };
        }
    }

    /// The shadow around the dock, Start, the pop-ups and the menus, on or off; every window takes it at once.
    pub fn set_shadow(&self, on: bool) {
        if self.shadow.replace(on) == on {
            return;
        }
        let all = self.windows.borrow().clone();
        for h in all {
            // SAFETY: a message without pointers; it fails for a window that is gone.
            unsafe { SendMessageW(HWND(h as *mut _), WM_SETTINGCHANGE, None, None) };
        }
    }

    /// The GPU was reset (a new driver, a crash of the driver): new devices for the compositor and every window
    /// drawn again; without this the windows stayed empty (the user, 2026-12-14). Looked at every second by the dock
    /// (a cheap call) and when a drawing fails. True when it was renewed.
    pub fn recover_if_lost(&self) -> bool {
        if !self.gfx.lost() {
            return false;
        }
        self.renew();
        true
    }

    /// New devices now, and every window drawn again: by a posted message, never inside the drawing that failed.
    pub(crate) fn renew(&self) {
        let renewed = self.gfx.renew().and_then(|()| {
            let interop: ICompositionGraphicsDeviceInterop = self.graphics.cast()?;
            // SAFETY: a COM call on live objects.
            unsafe { interop.SetRenderingDevice(&self.gfx.device()) }
        });
        if renewed.is_err() {
            return;
        }
        let all = self.windows.borrow().clone();
        for h in all {
            // SAFETY: a message without pointers; it fails for a window that is gone.
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(h as *mut _)),
                    WM_SETTINGCHANGE,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
    }

    pub fn set_speed(&self, speed: f32) {
        self.speed.set(speed);
        crate::fade::set_speed(self.speed());
    }
    pub fn palette(&self) -> Palette {
        self.palette.get()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
}

/// Places are in points from the top left corner of the window.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    Move(f32, f32),
    Leave,
    Down(Button, f32, f32),
    Up(Button, f32, f32),
    /// Up is more than 0.
    Wheel(f32),
    Key(VIRTUAL_KEY, Mods),
    Char(char),
    /// The window became active (or not).
    Active(bool),
    Timer(usize),
    /// Another scale of the monitor.
    Scale,
    /// Light / dark or another accent colour.
    Theme,
    /// Windows or `close_window` asks to close it.
    Close,
    /// The user signs out or the PC goes down: the program may end right after this.
    EndSession,
    /// Other monitors.
    Screens,
    /// Explorer started (again).
    Explorer,
    /// From another thread, see `Waker`.
    Wake,
    /// A second start of the program asks for something, see `ask_window`.
    Request(usize),
    /// An ordinary window got another size.
    Size,
}

pub trait Handler {
    fn event(&self, event: Event);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WindowKind {
    /// Never takes the keyboard.
    Bar,
    /// Takes the keyboard when shown.
    Popup,
    /// A popup for a menu.
    Menu,
    /// Text next to the mouse.
    Tip,
    /// An ordinary window with a frame and a title, in the taskbar: the settings.
    Normal,
    /// A small window with a title, on top, of a size of its own: a question.
    Dialog,
}

impl WindowKind {
    /// With the frame and the title of Windows.
    fn framed(self) -> bool {
        matches!(self, WindowKind::Normal | WindowKind::Dialog)
    }
}

pub struct Window {
    hwnd: HWND,
    ui: Rc<Ui>,
    kind: WindowKind,
    scale: Cell<f32>,
    /// The root of the window: its panel (`root`) and the shadow of the panel.
    stage: ContainerVisual,
    root: ContainerVisual,
    content: ContainerVisual,
    back: SpriteVisual,
    /// A window bigger than what it shows (`use_panel`).
    panel: RefCell<Option<Panel>>,
    /// The own rounded corners and outline (`set_shape`), sized with the window.
    shape: RefCell<Option<Shape>>,
    _target: DesktopWindowTarget,
    handler: RefCell<Option<Weak<dyn Handler>>>,
    tracking: Cell<bool>,
    /// Leaves taken back since the last move (the mouse was still over the window).
    false_leaves: Cell<u8>,
    /// The shape of the mouse pointer over the window.
    cursor: Cell<Cursor>,
    /// The first half of a character outside the basic plane (an emoji).
    half: Cell<Option<u16>>,
    /// The Mica of Windows is behind the content.
    mica: Cell<bool>,
    /// Where the window belongs (`place`), while it comes in it is moved from there.
    home: Cell<RECT>,
    /// The window comes in (`show_coming`): moved by (x, y) pixels at first and transparent, since, for milliseconds.
    coming: Cell<Option<Coming>>,
    /// When the pop-up opened, and whether it already took the focus back once (`focus_lost_early`).
    opened: Cell<Option<std::time::Instant>>,
    bounced: Cell<bool>,
}

/// The corners the window rounds itself (points) and its outline, which follow the size of the window.
struct Shape {
    radius: f32,
    light: bool,
    clip: CompositionRoundedRectangleGeometry,
    outline: Option<(ShapeVisual, CompositionRoundedRectangleGeometry)>,
}

/// What a window bigger than it shows (`use_panel`) shows: its panel, which the compositor moves and sizes.
struct Panel {
    /// Where the panel goes (pixels of the window).
    to: RECT,
    /// Where the window takes the mouse (its region): the panel with its shadow; while it changes, also where it was.
    region: RECT,
    /// The shadow around the panel: Windows casts none for a window with a region.
    shadow: Option<SpriteVisual>,
    /// The room of the shadow around the panel (pixels).
    margin: i32,
}

/// The panel changed (`set_panel`): the region of the window goes back to the panel when the change is over.
const PANEL_TIMER: usize = 0x4850_414E;

#[derive(Clone, Copy)]
struct Coming {
    from: (f32, f32),
    since: std::time::Instant,
    length: f32,
}

/// The timer of the coming in (`show_coming`), handled by the window itself.
const COMING_TIMER: usize = 0x4843_4F4D;

/// How often a window draws again while something moves: a timer this short (or up to twice) comes with each frame of
/// the screen instead (`Frames`).
pub const FRAME_MS: u32 = 10;

/// The frames of the screen for the animations: a thread waits for each frame Windows shows (`DwmFlush`) and tells the
/// windows whose animation runs, so each step comes with a frame. The timers of Windows came unevenly (every 2 to 27 ms
/// measured), the steps of an animation jumped. A window told once handles the message before it is told again: a
/// busy window does not get a queue of them.
struct Frames {
    /// (window, timer) running; and those told and not handled yet.
    all: Mutex<(Vec<TimerOf>, Vec<TimerOf>)>,
    wake: Condvar,
}

/// A timer of a window: (the window, the timer).
type TimerOf = (isize, usize);

/// The message of a frame: the timer in `wParam`.
const FRAME: u32 = WM_APP + 2;
/// The pop-up takes the focus back (`focus_lost_early`).
const TAKE_FOCUS: u32 = WM_APP + 3;

fn frames() -> &'static Frames {
    static FRAMES: OnceLock<Frames> = OnceLock::new();
    FRAMES.get_or_init(|| {
        std::thread::spawn(frame_loop);
        Frames {
            all: Mutex::new((Vec::new(), Vec::new())),
            wake: Condvar::new(),
        }
    })
}

fn frame_loop() {
    let f = frames();
    loop {
        {
            let mut all = f.all.lock().unwrap_or_else(PoisonError::into_inner);
            while all.0.is_empty() {
                all = f.wake.wait(all).unwrap_or_else(PoisonError::into_inner);
            }
        }
        let at = std::time::Instant::now();
        // SAFETY: a plain call; it waits for the next frame of the screen.
        let flushed = unsafe { DwmFlush() }.is_ok();
        // nothing to show (or no composition): it came back at once, so the frame is waited for here
        if !flushed || at.elapsed() < std::time::Duration::from_millis(3) {
            std::thread::sleep(std::time::Duration::from_millis(FRAME_MS as u64 / 2 + 3));
        }
        let mut all = f.all.lock().unwrap_or_else(PoisonError::into_inner);
        let (running, told) = &mut *all;
        running.retain(|&(window, id)| {
            if told.contains(&(window, id)) {
                return true;
            }
            // SAFETY: a message to a window of this program; it fails for one that is gone.
            let sent =
                unsafe { PostMessageW(Some(HWND(window as *mut _)), FRAME, WPARAM(id), LPARAM(0)) };
            if sent.is_ok() {
                told.push((window, id));
            }
            sent.is_ok()
        });
    }
}

/// An animation timer of a window on or off.
fn frame_timer(window: HWND, id: usize, on: bool) {
    let f = frames();
    let key = (window.0 as isize, id);
    let mut all = f.all.lock().unwrap_or_else(PoisonError::into_inner);
    if on {
        if !all.0.contains(&key) {
            all.0.push(key);
        }
        f.wake.notify_one();
    } else {
        all.0.retain(|k| *k != key);
    }
}

/// The window handled the frame of the timer: true when the timer still runs.
fn frame_came(window: HWND, id: usize) -> bool {
    let key = (window.0 as isize, id);
    let mut all = frames().all.lock().unwrap_or_else(PoisonError::into_inner);
    all.1.retain(|k| *k != key);
    all.0.contains(&key)
}

/// The room the shadow of a panel takes around it at `scale` (pixels): the window is that much bigger than its panel.
pub fn panel_room(scale: f32) -> i32 {
    (18.0 * scale).round() as i32
}

/// `r` bigger by `by` on each side.
fn grown(r: RECT, by: i32) -> RECT {
    RECT {
        left: r.left - by,
        top: r.top - by,
        right: r.right + by,
        bottom: r.bottom + by,
    }
}

fn union(a: RECT, b: RECT) -> RECT {
    if a == RECT::default() {
        return b;
    }
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// The picture of a soft shadow around a rounded rectangle: `margin` pixels of it on each side, the corners rounded by
/// `radius`, nothing under the rectangle itself; black of `strength` at its edge, fading out.
fn shadow_pixels(margin: f32, radius: f32, strength: f32) -> crate::Pixels {
    let n = (2.0 * (margin + radius.ceil()) + 2.0) as u32;
    let half = n as f32 / 2.0;
    let inner = half - margin;
    let mut data = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            // the distance from the rounded rectangle, outside of it
            let (px, py) = ((x as f32 + 0.5 - half).abs(), (y as f32 + 0.5 - half).abs());
            let (qx, qy) = (px - (inner - radius), py - (inner - radius));
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let d = outside + qx.max(qy).min(0.0) - radius;
            if d <= 0.0 {
                continue;
            }
            let t = (d / margin).min(1.0);
            let alpha = strength * (1.0 - t).powf(2.2);
            let i = ((y * n + x) * 4) as usize;
            // premultiplied black: only the alpha
            data[i + 3] = (alpha * 255.0).round() as u8;
        }
    }
    crate::Pixels::new(n, n, data)
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// Shapes of the mouse pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Cross,
    SizeWestEast,
    SizeNorthSouth,
    /// Slanted: the corner at the top left or bottom right, and the other two.
    SizeNwse,
    SizeNesw,
}

/// Sends `Event::Wake` to a window, from any thread.
#[derive(Clone, Copy, Debug)]
pub struct Waker(isize);

impl Waker {
    pub fn wake(&self) {
        // SAFETY: a message without pointers; it fails for a window that is gone.
        let _ = unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

const CLASS: PCWSTR = w!("HeMiDock");
/// The class of the menus: the same with the small shadow of Windows.
const MENU_CLASS: PCWSTR = w!("HeMiDock.Menu");

impl Window {
    pub fn new(ui: &Rc<Ui>, title: &str, kind: WindowKind) -> Result<Rc<Window>> {
        static REGISTER: Once = Once::new();
        // SAFETY: plain calls of Windows. The window procedure finds the Window only while the pointer is stored, which Drop
        // takes away before the memory goes.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            REGISTER.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(procedure),
                    hInstance: instance,
                    lpszClassName: CLASS,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    // the icon of the exe (resource 1): the title bar, Alt + Tab and the taskbar
                    hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
                    ..Default::default()
                });
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(procedure),
                    hInstance: instance,
                    lpszClassName: MENU_CLASS,
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    ..Default::default()
                });
            });
            let normal = kind.framed();
            let (ex, style) = match kind {
                WindowKind::Normal => (
                    WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                    WS_OVERLAPPEDWINDOW,
                ),
                WindowKind::Dialog => (
                    WS_EX_TOPMOST | WS_EX_DLGMODALFRAME | WS_EX_NOREDIRECTIONBITMAP,
                    WS_CAPTION | WS_SYSMENU,
                ),
                // layered: the whole window with its frame and shadow fades in (`show_coming`)
                WindowKind::Popup | WindowKind::Menu => (
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED,
                    WS_POPUP,
                ),
                _ => (
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE,
                    WS_POPUP,
                ),
            };
            let class = if kind == WindowKind::Menu {
                MENU_CLASS
            } else {
                CLASS
            };
            let hwnd = CreateWindowExW(
                ex,
                class,
                &HSTRING::from(title),
                style,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?;
            if matches!(kind, WindowKind::Popup | WindowKind::Menu) {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
            let on = BOOL(1);
            // the corners, the line and the shadow: `set_shape` below
            let attributes: &[(DWMWINDOWATTRIBUTE, *const core::ffi::c_void)] = if normal {
                &[]
            } else {
                &[
                    (DWMWA_USE_HOSTBACKDROPBRUSH, (&raw const on).cast()),
                    (DWMWA_EXCLUDED_FROM_PEEK, (&raw const on).cast()),
                ]
            };
            for &(attribute, value) in attributes {
                // not on every Windows: the window works without them
                let _ = DwmSetWindowAttribute(hwnd, attribute, value, 4);
            }

            let c = ui.compositor();
            let interop: ICompositorDesktopInterop = c.cast()?;
            let target = interop.CreateDesktopWindowTarget(hwnd, false)?;
            let full = Vector2 { X: 1.0, Y: 1.0 };
            let root = c.CreateContainerVisual()?;
            root.SetRelativeSizeAdjustment(full)?;
            let back = c.CreateSpriteVisual()?;
            back.SetRelativeSizeAdjustment(full)?;
            let content = c.CreateContainerVisual()?;
            content.SetRelativeSizeAdjustment(full)?;
            root.Children()?.InsertAtTop(&back)?;
            root.Children()?.InsertAtTop(&content)?;
            let stage = c.CreateContainerVisual()?;
            stage.SetRelativeSizeAdjustment(full)?;
            stage.Children()?.InsertAtTop(&root)?;
            target.SetRoot(&stage)?;
            let window = Rc::new(Window {
                hwnd,
                ui: ui.clone(),
                kind,
                mica: Cell::new(false),
                home: Cell::default(),
                coming: Cell::new(None),
                opened: Cell::new(None),
                bounced: Cell::new(false),
                scale: Cell::new(GetDpiForWindow(hwnd) as f32 / 96.0),
                stage,
                root,
                content,
                back,
                panel: RefCell::default(),
                shape: RefCell::default(),
                _target: target,
                handler: RefCell::default(),
                tracking: Cell::default(),
                false_leaves: Cell::default(),
                cursor: Cell::default(),
                half: Cell::default(),
            });
            window.apply_theme()?;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&window) as isize);
            // rounded as the flyouts of Windows 11, with a thin line (not the dock), and the shadow as set
            if !normal {
                window.set_shape(crate::ITEM_RADIUS, kind != WindowKind::Bar)?;
            }
            ui.windows.borrow_mut().push(hwnd.0 as isize);
            Ok(window)
        }
    }

    /// The handler is not kept alive by the window.
    pub fn set_handler(&self, handler: Weak<dyn Handler>) {
        *self.handler.borrow_mut() = Some(handler);
    }

    fn apply_theme(&self) -> Result<()> {
        let p = self.ui.palette();
        let dark = BOOL((!p.light) as i32);
        let value = (&raw const dark).cast();
        // SAFETY: a local value with its size. It sets the colour of the thin frame Windows draws.
        let _ =
            unsafe { DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, value, 4) };
        let c = self.ui.compositor();
        // the Mica of Windows shows through
        if self.mica.get() {
            let clear = UiColor::default();
            return self.back.SetBrush(&c.CreateColorBrushWithColor(clear)?);
        }
        if !self.kind.framed()
            && self.ui.glass()
            && let Ok(glass) = acrylic::brush(c, p.light, self.ui.opacity.get())
        {
            return self.back.SetBrush(&glass);
        }
        let [a, r, g, b] = p.solid.argb();
        let solid = UiColor {
            A: a,
            R: r,
            G: g,
            B: b,
        };
        self.back.SetBrush(&c.CreateColorBrushWithColor(solid)?)
    }

    /// The Mica of Windows 11 behind the content of a window with a frame (`MicaBackdrop` of WinUI): the content
    /// leaves its background out then. False where Windows has none (before Windows 11 22H2).
    pub fn use_mica(&self) -> bool {
        if !self.kind.framed() {
            return false;
        }
        let kind = DWMSBT_MAINWINDOW;
        // SAFETY: a local value with its size.
        let set = unsafe {
            DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw const kind).cast(),
                size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
            )
        };
        if set.is_err() {
            return false;
        }
        let whole = windows::Win32::UI::Controls::MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // SAFETY: the own window.
        if unsafe { DwmExtendFrameIntoClientArea(self.hwnd, &whole) }.is_err() {
            return false;
        }
        self.mica.set(true);
        self.apply_theme().is_ok()
    }

    /// No background at all: only what is drawn on it shows (a picture going with the mouse).
    pub fn set_clear(&self) -> Result<()> {
        self.mica.set(true);
        self.apply_theme()
    }

    /// The Mica of Windows is behind the content: it draws no background of its own.
    pub fn mica(&self) -> bool {
        self.mica.get()
    }

    pub fn ui(&self) -> &Rc<Ui> {
        &self.ui
    }
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
    /// The corners (`round`: none 0, small 1, normal 2) and the thin line around the window (`set_shape`).
    pub fn set_frame(&self, round: u8, line: bool) {
        let radius = match round {
            0 => 0.0,
            1 => crate::CONTROL_RADIUS / 2.0,
            _ => crate::ITEM_RADIUS,
        };
        let _ = self.set_shape(radius, line);
    }

    /// The title in the frame and the taskbar.
    pub fn set_title(&self, title: &str) {
        // SAFETY: a plain call with a text that lives during it.
        let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(title)) };
    }
    /// Pixels in a point.
    pub fn scale(&self) -> f32 {
        self.scale.get()
    }
    /// Where the parts of the window belong.
    pub fn content(&self) -> &ContainerVisual {
        &self.content
    }

    pub fn add(&self, v: &Visual) -> Result<()> {
        self.content.Children()?.InsertAtTop(v)
    }

    /// Over all the others (a dragged icon).
    pub fn to_top(&self, v: &Visual) -> Result<()> {
        let all = self.content.Children()?;
        all.Remove(v)?;
        all.InsertAtTop(v)
    }

    pub fn clear(&self) -> Result<()> {
        self.content.Children()?.RemoveAll()
    }

    /// Moves the window (pixels of the screen). While it comes in (`show_coming`) it stays moved by the rest of the way.
    pub fn place(&self, r: RECT) {
        self.home.set(r);
        let r = self.coming_rect(r);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let top = Some(if self.kind == WindowKind::Normal {
            HWND_TOP
        } else {
            HWND_TOPMOST
        });
        // SAFETY: a call on the own window.
        let _ = unsafe { SetWindowPos(self.hwnd, top, r.left, r.top, w, h, SWP_NOACTIVATE) };
        self.read_scale();
        self.size_shape();
    }

    /// The corners and the outline drawn by the window itself, so the shadow can be switched off: Windows 11 puts its
    /// big window shadow around every window it rounds, also one without a frame. `radius` in points (0: square). With
    /// the shadow on (`Ui::set_shadow`) Windows rounds the window a little, which gives its small, soft shadow (as its
    /// menus); with it off Windows does not round it and casts no shadow. The outline is drawn here, along the corners.
    pub fn set_shape(&self, radius: f32, line: bool) -> Result<()> {
        if self.kind.framed() {
            return Ok(());
        }
        // a panel rounds itself and casts its own shadow
        let round = if self.ui.shadow.get() && self.panel.borrow().is_none() {
            DWMWCP_ROUNDSMALL
        } else {
            DWMWCP_DONOTROUND
        };
        let none = DWMWA_COLOR_NONE;
        // SAFETY: plain values that live during the calls; not on every Windows, the window works without them.
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const round).cast(),
                4,
            );
            let _ =
                DwmSetWindowAttribute(self.hwnd, DWMWA_BORDER_COLOR, (&raw const none).cast(), 4);
        }
        let same = self.shape.borrow().as_ref().is_some_and(|s| {
            s.radius == radius && s.outline.is_some() == line && s.light == self.ui.palette().light
        });
        if same {
            self.size_shape();
            return Ok(());
        }
        if let Some(old) = self.shape.take()
            && let Some((visual, _)) = old.outline
        {
            self.root.Children()?.Remove(&visual)?;
        }
        let c = self.ui.compositor();
        let clip = c.CreateRoundedRectangleGeometry()?;
        self.root.SetClip(
            &c.CreateGeometricClipWithGeometry(&clip)?
                .cast::<CompositionClip>()?,
        )?;
        let light = self.ui.palette().light;
        let outline = if line {
            let geometry = c.CreateRoundedRectangleGeometry()?;
            let stroke = c.CreateSpriteShapeWithGeometry(&geometry)?;
            let [a, r, g, b] = if light { 0x2600_0000u32 } else { 0x26FF_FFFF }.to_be_bytes();
            let color = UiColor {
                A: a,
                R: r,
                G: g,
                B: b,
            };
            stroke.SetStrokeBrush(&c.CreateColorBrushWithColor(color)?)?;
            stroke.SetStrokeThickness(1.0)?;
            let visual = c.CreateShapeVisual()?;
            visual.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
            visual
                .Shapes()?
                .Append(&stroke.cast::<CompositionShape>()?)?;
            self.root.Children()?.InsertAtTop(&visual)?;
            Some((visual, geometry))
        } else {
            None
        };
        *self.shape.borrow_mut() = Some(Shape {
            radius,
            light,
            clip,
            outline,
        });
        self.size_shape();
        Ok(())
    }

    /// The own corners and outline take the size of the window (pixels, as the visuals).
    fn size_shape(&self) {
        let shape = self.shape.borrow();
        let Some(s) = shape.as_ref() else { return };
        if self.panel.borrow().is_some() {
            let _ = self.follow_panel(s);
            return;
        }
        let mut r = RECT::default();
        // SAFETY: a local struct.
        let _ = unsafe { GetClientRect(self.hwnd, &mut r) };
        let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let radius = (s.radius * self.scale.get())
            .min(w / 2.0)
            .min(h / 2.0)
            .max(0.0);
        let _ = s.clip.SetSize(Vector2 { X: w, Y: h });
        let _ = s.clip.SetCornerRadius(Vector2 {
            X: radius,
            Y: radius,
        });
        if let Some((_, g)) = &s.outline {
            // the line of 1 pixel inside the edge
            let _ = g.SetOffset(Vector2 { X: 0.5, Y: 0.5 });
            let _ = g.SetSize(Vector2 {
                X: (w - 1.0).max(0.0),
                Y: (h - 1.0).max(0.0),
            });
            let inner = (radius - 0.5).max(0.0);
            let _ = g.SetCornerRadius(Vector2 { X: inner, Y: inner });
        }
    }

    fn read_scale(&self) {
        // SAFETY: a call on the own window.
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let old = self.scale.replace(dpi as f32 / 96.0);
        // the shadow of a panel has its size in pixels
        if old != self.scale.get() {
            let _ = self.make_shadow();
        }
    }

    /// The window becomes bigger than what it shows: its glass, corners, outline and content are a panel in it, which
    /// `set_panel` places; the compositor moves and sizes it smoothly on its own, while the window itself stays where it
    /// is. Moving and sizing the window for each frame came unevenly (the window and its content were not drawn in the
    /// same frame). The rest of the window is transparent and lets the mouse through (its region); the panel casts its
    /// own shadow, as Windows casts none for it.
    pub fn use_panel(&self) -> Result<()> {
        if self.panel.borrow().is_some() || self.kind.framed() {
            return Ok(());
        }
        self.root.SetRelativeSizeAdjustment(Vector2::default())?;
        self.root.SetSize(Vector2::default())?;
        *self.panel.borrow_mut() = Some(Panel {
            to: RECT::default(),
            region: RECT::default(),
            shadow: None,
            margin: 0,
        });
        let shape = self
            .shape
            .borrow()
            .as_ref()
            .map(|s| (s.radius, s.outline.is_some()));
        let (radius, line) = shape.unwrap_or((crate::ITEM_RADIUS, true));
        // a new shape: its clip and outline follow the panel
        *self.shape.borrow_mut() = None;
        self.set_shape(radius, line)?;
        self.make_shadow()
    }

    /// The room the shadow of a panel takes around it (pixels): the window is that much bigger than the panel.
    pub fn panel_margin(&self) -> i32 {
        self.panel.borrow().as_ref().map_or(0, |p| p.margin)
    }

    /// Where the panel goes (pixels of the window): from where it is now, for `length` ms (0: at once). Only while the
    /// window is shown it changes gradually.
    pub fn set_panel(&self, to: RECT, length: f32) -> Result<()> {
        let shown = self.visible();
        let (region, animate) = {
            let mut panel = self.panel.borrow_mut();
            let Some(p) = panel.as_mut() else {
                return Ok(());
            };
            if p.to == to && p.region != RECT::default() {
                return Ok(());
            }
            let wide = grown(to, p.margin);
            let animate = length > 0.0 && shown && p.to != RECT::default();
            let region = if animate { union(p.region, wide) } else { wide };
            p.to = to;
            let changed = region != p.region;
            p.region = region;
            (changed.then_some(region), animate)
        };
        if let Some(r) = region {
            self.set_region(r);
        }
        let length = if animate { length } else { 0.0 };
        let root: Visual = self.root.cast()?;
        crate::motion::move_to(&root, to.left as f32, to.top as f32, length)?;
        crate::motion::size_to(
            &root,
            (to.right - to.left) as f32,
            (to.bottom - to.top) as f32,
            length,
        )?;
        if animate {
            self.timer(PANEL_TIMER, length as u32 + 40);
        }
        Ok(())
    }

    /// The change of the panel is over: the window takes the mouse only on the panel and its shadow again.
    fn panel_settled(&self) {
        self.stop_timer(PANEL_TIMER);
        let region = {
            let mut panel = self.panel.borrow_mut();
            let Some(p) = panel.as_mut() else { return };
            let wide = grown(p.to, p.margin);
            (p.region != wide).then(|| {
                p.region = wide;
                wide
            })
        };
        if let Some(r) = region {
            self.set_region(r);
        }
    }

    fn set_region(&self, r: RECT) {
        // SAFETY: the region belongs to the window after the call.
        unsafe {
            let region = CreateRectRgn(r.left, r.top, r.right, r.bottom);
            SetWindowRgn(self.hwnd, Some(region), true);
        }
    }

    /// The clip and the outline of a panel take its size in each frame, on the compositor.
    fn follow_panel(&self, s: &Shape) -> Result<()> {
        let radius = s.radius * self.scale.get();
        s.clip.SetCornerRadius(Vector2 {
            X: radius,
            Y: radius,
        })?;
        let c = self.ui.compositor();
        let size = c.CreateExpressionAnimationWithExpression(h!("host.Size"))?;
        size.SetReferenceParameter(h!("host"), &self.root)?;
        s.clip.StartAnimation(h!("Size"), &size)?;
        if let Some((_, g)) = &s.outline {
            g.SetOffset(Vector2 { X: 0.5, Y: 0.5 })?;
            let inner = (radius - 0.5).max(0.0);
            g.SetCornerRadius(Vector2 { X: inner, Y: inner })?;
            let size =
                c.CreateExpressionAnimationWithExpression(h!("host.Size - Vector2(1, 1)"))?;
            size.SetReferenceParameter(h!("host"), &self.root)?;
            g.StartAnimation(h!("Size"), &size)?;
        }
        Ok(())
    }

    /// The shadow of a panel: a soft dark edge drawn once and stretched around the panel (a nine-grid without its
    /// middle, so glass that lets light through stays clear), following the panel on the compositor.
    fn make_shadow(&self) -> Result<()> {
        let mut panel = self.panel.borrow_mut();
        let Some(p) = panel.as_mut() else {
            return Ok(());
        };
        if let Some(old) = p.shadow.take() {
            self.stage.Children()?.Remove(&old)?;
        }
        let s = self.scale.get();
        p.margin = panel_room(s);
        if !self.ui.shadow.get() {
            return Ok(());
        }
        let radius = self
            .shape
            .borrow()
            .as_ref()
            .map_or(crate::ITEM_RADIUS, |sh| sh.radius)
            * s;
        let m = p.margin as f32;
        let strength = if self.ui.palette().light { 0.13 } else { 0.38 };
        let pixels = shadow_pixels(m, radius, strength);
        let n = pixels.w as f32;
        let layer = crate::Layer::new(&self.ui, n, n, 1.0)?;
        layer.draw(&self.ui, |painter| {
            painter.picture(&pixels, Rect::new(0.0, 0.0, n, n));
        })?;
        let c = self.ui.compositor();
        let grid = c.CreateNineGridBrush()?;
        grid.SetSource(&c.CreateSurfaceBrushWithSurface(layer.surface())?)?;
        grid.SetInsets(m + radius.ceil())?;
        grid.SetIsCenterHollow(true)?;
        let sprite = c.CreateSpriteVisual()?;
        sprite.SetBrush(&grid)?;
        let offset = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!(
            "host.Offset - Vector3({m}, {m}, 0)"
        )))?;
        offset.SetReferenceParameter(h!("host"), &self.root)?;
        sprite.StartAnimation(h!("Offset"), &offset)?;
        let size = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!(
            "host.Size + Vector2({}, {})",
            2.0 * m,
            2.0 * m
        )))?;
        size.SetReferenceParameter(h!("host"), &self.root)?;
        sprite.StartAnimation(h!("Size"), &size)?;
        self.stage.Children()?.InsertAtBottom(&sprite)?;
        p.shadow = Some(sprite);
        Ok(())
    }

    /// The inside of the window in points (of its panel, `use_panel`).
    pub fn client_size(&self) -> (f32, f32) {
        let mut r = RECT::default();
        // SAFETY: a local struct.
        let _ = unsafe { GetClientRect(self.hwnd, &mut r) };
        if let Some(p) = self.panel.borrow().as_ref() {
            r = p.to;
        }
        let s = self.scale();
        ((r.right - r.left) as f32 / s, (r.bottom - r.top) as f32 / s)
    }

    /// Where the window is on the screen (pixels); of a panel (`use_panel`), where the panel goes.
    pub fn bounds(&self) -> RECT {
        let mut r = RECT::default();
        // SAFETY: a local struct.
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        match self.panel.borrow().as_ref() {
            Some(p) => RECT {
                left: r.left + p.to.left,
                top: r.top + p.to.top,
                right: r.left + p.to.right,
                bottom: r.top + p.to.bottom,
            },
            None => r,
        }
    }

    pub fn show(&self) {
        // SAFETY: calls on the own window.
        unsafe {
            if self.kind.framed() {
                let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(self.hwnd);
                return;
            }
            // the glass made again when it shows: one made before Windows could draw it (the dock started at
            // sign-in) stays solid
            if !self.visible() {
                let _ = self.apply_theme();
            }
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            if matches!(self.kind, WindowKind::Popup | WindowKind::Menu) {
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(Some(self.hwnd));
            }
        }
    }

    /// Shown without taking the keyboard from the window in front (suggestions under a field).
    pub fn show_quiet(&self) {
        // SAFETY: a call on the own window.
        let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
    }

    pub fn hide(&self) {
        self.end_coming();
        // SAFETY: a call on the own window.
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    /// Shown as the flyouts of Windows 11 come: the whole window (with its frame and shadow) slides in by `from`
    /// (pixels) and fades in, for `length` ms; without animations (0) at once. The pop-ups and menus only; `quiet`:
    /// without taking the keyboard. Placed by `place` before.
    pub fn show_coming(&self, from: (f32, f32), length: f32, quiet: bool) {
        let layered = matches!(self.kind, WindowKind::Popup | WindowKind::Menu);
        self.opened.set(Some(std::time::Instant::now()));
        self.bounced.set(false);
        if layered && length > 0.0 {
            self.coming.set(Some(Coming {
                from,
                since: std::time::Instant::now(),
                length,
            }));
            self.coming_step();
            self.timer(COMING_TIMER, FRAME_MS);
        }
        if quiet {
            self.show_quiet();
        } else {
            self.show();
        }
        if self.coming.get().is_some() {
            self.come_from_behind(from);
        }
    }

    /// While it comes in, the window is behind the window of this program it comes from (the dock): it slides out
    /// from behind it, as Start of Windows 11 from behind the taskbar.
    fn come_from_behind(&self, from: (f32, f32)) {
        use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
        let r = self.home.get();
        let (mid_x, mid_y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let reach = |d: f32| (d.abs() * 0.6).max(4.0) as i32;
        let at = match from {
            (_, y) if y > 0.0 => POINT {
                x: mid_x,
                y: r.bottom + reach(y),
            },
            (_, y) if y < 0.0 => POINT {
                x: mid_x,
                y: r.top - reach(y),
            },
            (x, _) if x > 0.0 => POINT {
                x: r.right + reach(x),
                y: mid_y,
            },
            (x, _) => POINT {
                x: r.left - reach(x),
                y: mid_y,
            },
        };
        // SAFETY: plain calls; the window found is checked to be of this program.
        unsafe {
            let under = GetAncestor(WindowFromPoint(at), GA_ROOT);
            let mut process = 0;
            GetWindowThreadProcessId(under, Some(&mut process));
            if under.is_invalid() || under == self.hwnd || process != std::process::id() {
                return;
            }
            let _ = SetWindowPos(
                self.hwnd,
                Some(under),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// Where the window is now while it comes in.
    fn coming_rect(&self, r: RECT) -> RECT {
        let Some(c) = self.coming.get() else {
            return r;
        };
        let k = 1.0 - ease_out(Self::coming_t(&c));
        let (dx, dy) = ((c.from.0 * k).round() as i32, (c.from.1 * k).round() as i32);
        RECT {
            left: r.left + dx,
            top: r.top + dy,
            right: r.right + dx,
            bottom: r.bottom + dy,
        }
    }

    fn coming_t(c: &Coming) -> f32 {
        (c.since.elapsed().as_secs_f32() * 1000.0 / c.length).clamp(0.0, 1.0)
    }

    /// One step of the coming in: the place and the opacity.
    fn coming_step(&self) {
        let Some(c) = self.coming.get() else {
            self.stop_timer(COMING_TIMER);
            return;
        };
        let t = Self::coming_t(&c);
        let r = self.coming_rect(self.home.get());
        // the fade ends a little before the slide, as in `motion::come_in`
        let alpha = (ease_out((t / 0.75).min(1.0)) * 255.0).round() as u8;
        // SAFETY: calls on the own window.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                r.left,
                r.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha, LWA_ALPHA);
        }
        if t >= 1.0 {
            self.end_coming();
        }
    }

    /// The coming in ends at once: at its place, opaque, in front again.
    fn end_coming(&self) {
        if self.coming.take().is_none() {
            return;
        }
        self.stop_timer(COMING_TIMER);
        let r = self.home.get();
        // SAFETY: calls on the own window.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                r.left,
                r.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), 255, LWA_ALPHA);
        }
    }

    pub fn visible(&self) -> bool {
        // SAFETY: a call on the own window.
        unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    /// A part of the window (points) on the screen.
    pub fn to_screen(&self, r: Rect) -> RECT {
        let (b, s) = (self.bounds(), self.scale());
        let px = |v: f32| (v * s).round() as i32;
        RECT {
            left: b.left + px(r.x),
            top: b.top + px(r.y),
            right: b.left + px(r.x + r.w),
            bottom: b.top + px(r.y + r.h),
        }
    }

    pub fn active(&self) -> bool {
        // SAFETY: a plain call.
        unsafe { GetForegroundWindow() == self.hwnd }
    }

    /// In front, also when it does not take the keyboard by itself.
    /// To the front with the keyboard, also when the dock did not get the last input (Start by the Win key over a
    /// game): joined to the input of the window in front, else a short Alt.
    pub fn activate(&self) {
        // SAFETY: plain calls; the threads are always separated again.
        unsafe {
            let (me, front) = (
                GetCurrentThreadId(),
                GetWindowThreadProcessId(GetForegroundWindow(), None),
            );
            let attached =
                front != 0 && front != me && AttachThreadInput(me, front, true).as_bool();
            let _ = BringWindowToTop(self.hwnd);
            let _ = SetForegroundWindow(self.hwnd);
            if attached {
                let _ = AttachThreadInput(me, front, false);
            }
            if GetForegroundWindow() != self.hwnd {
                // with a key that means nothing between: Alt alone would open the menu bar of the window in front
                let key = |k: u8, flags: KEYBD_EVENT_FLAGS| keybd_event(k, 0, flags, 0);
                key(VK_MENU.0 as u8, KEYBD_EVENT_FLAGS(0));
                key(0xE8, KEYBD_EVENT_FLAGS(0));
                key(0xE8, KEYEVENTF_KEYUP);
                let _ = SetForegroundWindow(self.hwnd);
                key(VK_MENU.0 as u8, KEYEVENTF_KEYUP);
            }
        }
    }

    /// The pop-up lost the focus: true when the window in front took it back right after the opening (a full-screen
    /// game, or another app a moment after the dock let go of its input): then it is taken back once, the pop-up stays
    /// open (else Start by the Win key could close at once, unseen). A click elsewhere is no such case.
    pub fn focus_lost_early(&self) -> bool {
        // SAFETY: plain calls.
        let clicked = unsafe {
            (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0
        };
        let early = self
            .opened
            .get()
            .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(400));
        if self.bounced.get() || clicked || !early || !self.visible() {
            return false;
        }
        self.bounced.set(true);
        // after the message of the change: taken back from the queue
        // SAFETY: a message to the own window.
        let _ = unsafe { PostMessageW(Some(self.hwnd), TAKE_FOCUS, WPARAM(0), LPARAM(0)) };
        true
    }

    /// The shape of the mouse pointer over the window from now on (at once when it is over it).
    pub fn set_cursor(&self, cursor: Cursor) {
        if self.cursor.replace(cursor) != cursor {
            // SAFETY: a system cursor, shared and never freed.
            unsafe {
                if let Ok(c) = LoadCursorW(None, cursor_id(cursor)) {
                    SetCursor(Some(c));
                }
            }
        }
    }

    /// The mouse goes on coming here when it leaves the window.
    pub fn capture(&self) {
        // SAFETY: a plain call.
        unsafe { SetCapture(self.hwnd) };
    }

    pub fn release_capture(&self) {
        // SAFETY: a plain call.
        let _ = unsafe { ReleaseCapture() };
    }

    pub fn waker(&self) -> Waker {
        Waker(self.hwnd.0 as isize)
    }

    pub fn stop_timer(&self, id: usize) {
        frame_timer(self.hwnd, id, false);
        // SAFETY: a call on the own window.
        let _ = unsafe { KillTimer(Some(self.hwnd), id) };
    }

    /// A timer of the window; one of an animation (at most `FRAME_MS` * 2) comes with each frame of the screen.
    pub fn timer(&self, id: usize, ms: u32) {
        if ms <= FRAME_MS * 2 {
            // SAFETY: a call on the own window.
            let _ = unsafe { KillTimer(Some(self.hwnd), id) };
            frame_timer(self.hwnd, id, true);
            return;
        }
        // SAFETY: a call on the own window; the timer ends with it.
        unsafe { SetTimer(Some(self.hwnd), id, ms, None) };
    }

    /// The window of an input method (Chinese, Japanese …) opens at the caret (points).
    pub fn caret(&self, x: f32, y: f32) {
        let s = self.scale();
        let form = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT {
                x: (x * s) as i32,
                y: (y * s) as i32,
            },
            ..Default::default()
        };
        // SAFETY: the context is released after its use.
        unsafe {
            let ime = ImmGetContext(self.hwnd);
            if !ime.is_invalid() {
                let _ = ImmSetCompositionWindow(ime, &form);
                let _ = ImmReleaseContext(self.hwnd, ime);
            }
        }
    }

    fn send(&self, e: Event) {
        // the borrow ends before the handler runs: it may set another handler
        let handler = self.handler.borrow().as_ref().and_then(Weak::upgrade);
        if let Some(h) = handler {
            h.event(e);
        }
    }

    /// A message of the window; None = Windows handles it.
    fn message(&self, m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let s = self.scale();
        // the mouse over a panel: in its points
        let (ox, oy) = self
            .panel
            .borrow()
            .as_ref()
            .map_or((0, 0), |p| (p.to.left, p.to.top));
        let (x, y) = (
            (lp.0 as i16 as i32 - ox) as f32 / s,
            ((lp.0 >> 16) as i16 as i32 - oy) as f32 / s,
        );
        let button = match m {
            WM_LBUTTONDOWN | WM_LBUTTONUP => Button::Left,
            WM_RBUTTONDOWN | WM_RBUTTONUP => Button::Right,
            _ => Button::Middle,
        };
        match m {
            // HTCLIENT: over the content, with the own shape
            WM_SETCURSOR if lp.0 & 0xFFFF == 1 && self.cursor.get() != Cursor::Arrow => {
                // SAFETY: a system cursor, shared and never freed.
                unsafe {
                    if let Ok(c) = LoadCursorW(None, cursor_id(self.cursor.get())) {
                        SetCursor(Some(c));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_MOUSEMOVE => {
                self.false_leaves.set(0);
                if !self.tracking.replace(true) {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        ..Default::default()
                    };
                    // SAFETY: a local struct with its size.
                    let _ = unsafe { TrackMouseEvent(&mut t) };
                }
                self.send(Event::Move(x, y));
            }
            WM_MOUSELEAVE => {
                self.tracking.set(false);
                // Windows also says so when another window of the app hides (a preview): the mouse is still here
                let mut at = POINT::default();
                // SAFETY: plain calls.
                let here =
                    unsafe { GetCursorPos(&mut at).is_ok() && WindowFromPoint(at) == self.hwnd };
                if here && self.false_leaves.get() < 3 {
                    self.false_leaves.set(self.false_leaves.get() + 1);
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        ..Default::default()
                    };
                    // SAFETY: a local struct with its size.
                    if unsafe { TrackMouseEvent(&mut t) }.is_ok() {
                        self.tracking.set(true);
                        return Some(LRESULT(0));
                    }
                }
                self.send(Event::Leave);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                self.send(Event::Down(button, x, y));
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => self.send(Event::Up(button, x, y)),
            WM_MOUSEACTIVATE
                if !matches!(
                    self.kind,
                    WindowKind::Popup | WindowKind::Menu | WindowKind::Normal | WindowKind::Dialog
                ) =>
            {
                return Some(LRESULT(MA_NOACTIVATE as isize));
            }
            WM_KEYDOWN => {
                // SAFETY: plain calls.
                let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
                let mods = Mods {
                    shift: down(VK_SHIFT),
                    ctrl: down(VK_CONTROL),
                };
                self.send(Event::Key(VIRTUAL_KEY(wp.0 as u16), mods));
            }
            WM_CHAR => {
                let unit = wp.0 as u16;
                if (0xD800..0xDC00).contains(&unit) {
                    self.half.set(Some(unit));
                } else {
                    let units = self.half.take().into_iter().chain([unit]);
                    let typed = char::decode_utf16(units).flatten();
                    for c in typed.filter(|c| !c.is_control()) {
                        self.send(Event::Char(c));
                    }
                }
            }
            WM_ACTIVATE => self.send(Event::Active(wp.0 & 0xFFFF != 0)),
            WM_CLOSE => self.send(Event::Close),
            WM_SIZE if self.kind.framed() => self.send(Event::Size),
            // the own corners and outline take the new size
            WM_SIZE => self.size_shape(),
            WM_GETMINMAXINFO if self.kind == WindowKind::Normal => {
                let s = self.scale();
                // SAFETY: Windows gives the struct with the message.
                let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize = POINT {
                    x: (520.0 * s) as i32,
                    y: (400.0 * s) as i32,
                };
            }
            WM_ENDSESSION if wp.0 != 0 => self.send(Event::EndSession),
            WM_APP => self.send(Event::Wake),
            REQUEST => self.send(Event::Request(wp.0)),
            WM_MOUSEWHEEL => self.send(Event::Wheel((wp.0 >> 16) as i16 as f32 / 120.0)),
            WM_DISPLAYCHANGE => {
                let _ = self.apply_theme();
                self.send(Event::Screens);
            }
            _ if m == explorer_started() => self.send(Event::Explorer),
            WM_TIMER if wp.0 == COMING_TIMER => self.coming_step(),
            WM_TIMER if wp.0 == PANEL_TIMER => self.panel_settled(),
            TAKE_FOCUS if self.visible() => self.activate(),
            FRAME if !frame_came(self.hwnd, wp.0) => {}
            FRAME if wp.0 == COMING_TIMER => self.coming_step(),
            FRAME => self.send(Event::Timer(wp.0)),
            WM_TIMER => self.send(Event::Timer(wp.0)),
            WM_DPICHANGED => {
                if self.kind.framed() {
                    // SAFETY: Windows gives the new place with the message.
                    let r = unsafe { *(lp.0 as *const RECT) };
                    let (w, h) = (r.right - r.left, r.bottom - r.top);
                    // SAFETY: a call on the own window.
                    let _ = unsafe {
                        SetWindowPos(
                            self.hwnd,
                            None,
                            r.left,
                            r.top,
                            w,
                            h,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        )
                    };
                }
                self.read_scale();
                self.send(Event::Scale);
            }
            // the glass made again too: made while Windows was still starting (sign-in), it stayed solid
            WM_SETTINGCHANGE
            | WM_DWMCOLORIZATIONCOLORCHANGED
            | WM_DWMCOMPOSITIONCHANGED
            | WM_THEMECHANGED => {
                let (mode, accent) = self.ui.theme.get();
                self.ui.palette.set(Palette::of(mode, accent));
                let _ = self.apply_theme();
                // the shadow switched on or off, the colour of the outline
                let shape = self
                    .shape
                    .borrow()
                    .as_ref()
                    .map(|s| (s.radius, s.outline.is_some()));
                if let Some((radius, line)) = shape {
                    let _ = self.set_shape(radius, line);
                }
                let _ = self.make_shadow();
                self.send(Event::Theme);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

/// The message Explorer sends to all windows when its taskbar is ready.
fn explorer_started() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: a text constant.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the window procedure no longer finds this Window, then the window goes.
        self.ui
            .windows
            .borrow_mut()
            .retain(|&h| h != self.hwnd.0 as isize);
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn cursor_id(cursor: Cursor) -> PCWSTR {
    match cursor {
        Cursor::Arrow => IDC_ARROW,
        Cursor::Cross => IDC_CROSS,
        Cursor::SizeWestEast => IDC_SIZEWE,
        Cursor::SizeNorthSouth => IDC_SIZENS,
        Cursor::SizeNwse => IDC_SIZENWSE,
        Cursor::SizeNesw => IDC_SIZENESW,
    }
}

/// Told about a message that held the thread of the interface too long: the title of the window, the message, its
/// `wParam` (the number of a timer) and how many ms it took.
pub type SlowHook = fn(&str, u32, usize, u128);

static SLOW: OnceLock<SlowHook> = OnceLock::new();

/// A message handled in more than this many ms counts as slow (the user would feel it: more than six frames).
pub const SLOW_MS: u128 = 100;

/// Where slow messages are told (the debug log of the program); set once.
pub fn on_slow_message(hook: SlowHook) {
    let _ = SLOW.set(hook);
}

/// Messages that wait for the user on purpose (moving or sizing a window, its system menu): never slow.
fn waits_for_user(m: u32) -> bool {
    matches!(
        m,
        WM_SYSCOMMAND | WM_NCLBUTTONDOWN | WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE | WM_ENTERMENULOOP
    )
}

extern "system" fn procedure(hwnd: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the stored pointer comes from an Rc that is alive (Drop clears it). Its count is raised, so the Window stays
    // while its message is handled even when the handler lets it go.
    unsafe {
        let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Window;
        if !p.is_null() {
            Rc::increment_strong_count(p);
            let window = Rc::from_raw(p);
            let started = SLOW.get().map(|_| std::time::Instant::now());
            let r = window.message(m, wp, lp);
            if let (Some(hook), Some(at)) = (SLOW.get(), started) {
                let ms = at.elapsed().as_millis();
                if ms >= SLOW_MS && !waits_for_user(m) {
                    let mut text = [0u16; 64];
                    let n = GetWindowTextW(hwnd, &mut text);
                    hook(
                        &String::from_utf16_lossy(&text[..n.max(0) as usize]),
                        m,
                        wp.0,
                        ms,
                    );
                }
            }
            if let Some(r) = r {
                return r;
            }
        }
        DefWindowProcW(hwnd, m, wp, lp)
    }
}

/// The part of a monitor (the one with the point, or the main one) not taken by the taskbar, in pixels, and its scale.
pub fn monitor_work_area(at: Option<POINT>) -> (RECT, f32) {
    let (info, scale) = monitor(at);
    (info.rcWork, scale)
}

/// The sizes of the monitors in pixels, the main one first.
pub fn monitor_sizes() -> Vec<(i32, i32)> {
    monitors()
        .into_iter()
        .map(|r| (r.right - r.left, r.bottom - r.top))
        .collect()
}

/// The middle of each monitor, in the order of the settings.
pub fn monitor_points() -> Vec<POINT> {
    monitors()
        .into_iter()
        .map(|r| POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        })
        .collect()
}

/// The monitors: the main one first, the others from the left.
fn monitors() -> Vec<RECT> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the list is the Vec given below, alive during the call; a local struct with its size.
        unsafe {
            if GetMonitorInfoW(m, &mut info).as_bool() {
                let list = &mut *(list.0 as *mut Vec<(bool, RECT)>);
                list.push((info.dwFlags & MONITORINFOF_PRIMARY != 0, info.rcMonitor));
            }
        }
        BOOL(1)
    }
    let mut list: Vec<(bool, RECT)> = vec![];
    // SAFETY: the callback gets the pointer to the local list only while this runs.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut list as isize));
    }
    list.sort_by_key(|m| (!m.0, m.1.left));
    list.into_iter().map(|(_, r)| r).collect()
}

/// The name of a key on the keyboard of the user ("Page Down", "Ů").
pub fn key_name(vk: u32) -> String {
    // SAFETY: plain calls with a local buffer.
    unsafe {
        let scan = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
        // arrows, Insert / Delete, Home / End, Page Up / Down are "extended": without it they get the numpad names
        let extended = if (0x21..=0x2E).contains(&vk) {
            1 << 24
        } else {
            0
        };
        let mut buffer = [0u16; 64];
        let n = GetKeyNameTextW(((scan << 16) | extended) as i32, &mut buffer);
        if scan != 0 && n > 0 {
            return String::from_utf16_lossy(&buffer[..n as usize]);
        }
    }
    format!("0x{vk:02X}")
}

/// The whole monitor.
pub fn monitor_bounds(at: Option<POINT>) -> (RECT, f32) {
    let (info, scale) = monitor(at);
    (info.rcMonitor, scale)
}

fn monitor(at: Option<POINT>) -> (MONITORINFO, f32) {
    // SAFETY: local structs with their sizes.
    unsafe {
        let m = MonitorFromPoint(at.unwrap_or_default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(m, &mut info);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (info, dx as f32 / 96.0)
    }
}

/// The loop of messages, until `quit`.
pub fn run() {
    let mut m = MSG::default();
    // SAFETY: the usual loop with a local struct.
    unsafe {
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

pub fn quit() {
    // SAFETY: a plain call.
    unsafe { PostQuitMessage(0) };
}

/// Ends `run` after some time.
pub fn quit_after(ms: u32) {
    extern "system" fn end(_: HWND, _: u32, _: usize, _: u32) {
        quit();
    }
    // SAFETY: the function lives as long as the program.
    unsafe { SetTimer(None, 0, ms, Some(end)) };
}

/// Asks the window of a running copy to close.
const REQUEST: u32 = WM_APP + 1;

/// Asks the window of this title (another process) for something; false when there is none.
pub fn ask_window(title: &str, what: usize) -> bool {
    // SAFETY: a message without any pointer.
    unsafe {
        match FindWindowW(CLASS, &HSTRING::from(title)) {
            Ok(w) => PostMessageW(Some(w), REQUEST, WPARAM(what), LPARAM(0)).is_ok(),
            Err(_) => false,
        }
    }
}

pub fn close_window(title: &str) {
    // SAFETY: a message without any pointer.
    unsafe {
        if let Ok(w) = FindWindowW(CLASS, &HSTRING::from(title)) {
            let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}
