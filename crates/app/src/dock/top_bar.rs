//! The top bar (Settings → Top bar, off by default): a bar along the top edge of the monitor of the dock, like on macOS or
//! GNOME. The system menu and the name of the active app on the left; the notification area, the keyboard, the status
//! icons and the clock on the right (the clock may be in the middle). The same parts are then away from the dock, which
//! keeps Start and the apps. In edit mode the parts are dragged to any of the three places of the bar and the lower edge
//! sets its height. It belongs to the dock: it shows what the dock knows and opens the popups of the dock below itself.

use super::*;
use std::sync::{Arc, Mutex, PoisonError};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetKeyState, VK_CAPITAL, VK_NUMLOCK,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, IsZoomed, SW_MAXIMIZE, SW_RESTORE,
    ShowWindow,
};

/// Every part in its default order; what is not stored goes to the left (the first three) or the right. "desks",
/// "monitor" and "media" are kept in their places but not shown yet.
pub const IDS: [&str; 22] = [
    "system",
    "app",
    "desks",
    "monitor",
    "media",
    "tray",
    "keys",
    "lang",
    "search",
    "taskview",
    "sysbin",
    "downloads",
    "status",
    "clock",
    "desktop",
    "w:night",
    "w:cast",
    "w:access",
    "w:display",
    "w:awake",
    "w:brightness",
    "w:power",
];

/// The widgets of the control center that can be on the bar, with their symbols and names.
const WIDGETS: [(&str, char, &str); 7] = [
    ("night", '\u{E706}', "Night light"),
    ("cast", '\u{EC15}', "Cast"),
    ("access", '\u{E776}', "Accessibility"),
    ("display", '\u{E7F4}', "Monitors"),
    ("awake", '\u{E7E8}', "Sleep and shutdown"),
    ("brightness", '\u{E706}', "Display"),
    ("power", '\u{EC4A}', "Power mode"),
];

/// The parts in the three places of the bar (left, middle, right), from `TopBarOrder` ("a|b;c;d|e") and the place of
/// the clock (`TopBarClockPos`).
pub fn arrange(order: &str, clock_pos: i32) -> [Vec<&'static str>; 3] {
    let stored: Vec<&str> = order.split(';').collect();
    let mut zones: [Vec<&'static str>; 3] = Default::default();
    let mut seen = vec![];
    for (z, zone) in zones.iter_mut().enumerate() {
        for id in stored.get(z).copied().unwrap_or("").split('|') {
            if let Some(&known) = IDS.iter().find(|&&k| k == id)
                && !seen.contains(&known)
            {
                seen.push(known);
                zone.push(known);
            }
        }
    }
    for id in IDS {
        if !seen.contains(&id) {
            let z = if matches!(id, "system" | "app" | "desks") {
                0
            } else {
                2
            };
            zones[z].push(id);
        }
    }
    let clock = clock_pos.clamp(0, 2) as usize;
    if !zones[clock].contains(&"clock") {
        for z in &mut zones {
            z.retain(|&id| id != "clock");
        }
        zones[clock].push("clock");
    }
    zones
}

/// The order as stored.
pub fn store(zones: &[Vec<&'static str>; 3]) -> String {
    zones
        .iter()
        .map(|z| z.join("|"))
        .collect::<Vec<_>>()
        .join(";")
}

/// `part` moved into place `zone`, before `before` (None: at its end).
pub fn moved(
    mut zones: [Vec<&'static str>; 3],
    part: &'static str,
    zone: usize,
    before: Option<&str>,
) -> [Vec<&'static str>; 3] {
    for z in &mut zones {
        z.retain(|&id| id != part);
    }
    let list = &mut zones[zone.min(2)];
    let at = before
        .and_then(|b| list.iter().position(|&id| id == b))
        .unwrap_or(list.len());
    list.insert(at, part);
    zones
}

/// What is under the mouse on the bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    System,
    App,
    Tray(usize),
    Overflow,
    Keys,
    /// The system monitor: Task Manager.
    Monitor,
    /// The button of a virtual desktop (after the last one: a new desktop).
    Desk(usize),
    /// What plays: play / pause, the right button previous / next.
    Media,
    Lang,
    Extra(Extra),
    Status,
    Clock,
    Desktop,
    Widget(usize),
}

const APP: Style = Style::new(Font::Semibold, 13.0, Align::Start);
const KEYS: Style = Style::new(Font::Text, 11.0, Align::Middle);
const MONITOR: Style = Style::new(Font::Text, 12.0, Align::Middle);
const MEDIA: Style = Style::new(Font::Text, 12.5, Align::Start);
const SPACING: f32 = 2.0;
/// What plays ("Artist – title") and whether it plays, None when nothing.
type Playing = Option<(String, bool)>;
/// The timers of the bar.
const SECOND: usize = 1;
const QUICK: usize = 2;
/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 3;

pub struct TopBar {
    me: RefCell<Weak<TopBar>>,
    window: Rc<Window>,
    layer: RefCell<Option<Layer>>,
    bar: AppBar,
    dock: Weak<Dock>,
    /// The parts where they were drawn last: their ids and places, and what can be clicked in them.
    parts: RefCell<Vec<(&'static str, Rect)>>,
    hits: RefCell<Vec<(Hit, Rect)>>,
    hot: Cell<Option<Hit>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<Hit>,
    pressed: Cell<Option<Hit>>,
    /// Edit mode: the part being dragged and where the mouse is.
    dragged: Cell<Option<(&'static str, f32)>>,
    /// A left press on an icon of the notification area: which, where, and whether it is dragged already.
    tray_press: Cell<Option<(usize, f32, bool)>>,
    /// Where the mouse is along the bar while an icon is dragged.
    mouse: Cell<f32>,
    /// Edit mode: the lower edge dragged, from this place of the mouse (pixels) and this height.
    resize: Cell<Option<(i32, f64)>>,
    /// The active window and the name of its app.
    app: RefCell<(isize, String)>,
    /// The program description of a process (asked once).
    names: RefCell<HashMap<u32, String>>,
    keys: RefCell<String>,
    /// Auto-hide: away, and how long the mouse has been away from the bar.
    hidden: Cell<bool>,
    idle: Cell<u32>,
    full: Cell<bool>,
    full_screen: RefCell<FullScreen>,
    /// What plays: as read last, and what a reading brings (from its thread).
    media: RefCell<Option<(String, bool)>>,
    media_came: Arc<Mutex<Option<Playing>>>,
    ticks: Cell<u32>,
    /// The last click on an empty place, for a double click.
    last_click: Cell<Option<(Instant, f32)>>,
    shown: Cell<bool>,
}

impl TopBar {
    pub fn new(ui: &Rc<Ui>, dock: Weak<Dock>) -> Result<Rc<TopBar>> {
        let window = Window::new(ui, &logic::brand::named("top bar"), WindowKind::Bar)?;
        let bar = Rc::new(TopBar {
            me: RefCell::default(),
            bar: AppBar::new(window.hwnd()),
            window,
            layer: RefCell::default(),
            dock,
            parts: RefCell::default(),
            hits: RefCell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            pressed: Cell::default(),
            dragged: Cell::default(),
            tray_press: Cell::default(),
            mouse: Cell::default(),
            resize: Cell::default(),
            app: RefCell::default(),
            names: RefCell::default(),
            keys: RefCell::default(),
            hidden: Cell::default(),
            idle: Cell::default(),
            full: Cell::default(),
            full_screen: RefCell::default(),
            last_click: Cell::default(),
            media: RefCell::default(),
            media_came: Arc::default(),
            ticks: Cell::default(),
            shown: Cell::new(true),
        });
        *bar.me.borrow_mut() = Rc::downgrade(&bar);
        let weak: Weak<dyn Handler> = Rc::downgrade(&bar) as Weak<TopBar>;
        bar.window.set_handler(weak);
        bar.window.set_frame(0, false);
        bar.window.timer(SECOND, 1000);
        bar.window.timer(QUICK, 150);
        bar.read_app();
        bar.read_keys();
        bar.place()?;
        bar.window.show();
        Ok(bar)
    }

    fn dock(&self) -> Option<Rc<Dock>> {
        self.dock.upgrade()
    }

    /// Along the whole top edge of the monitor of the dock, as high as the bar; the strip is reserved like for the dock.
    pub fn place(&self) -> Result<()> {
        let Some(d) = self.dock() else {
            return Ok(());
        };
        let s = d.look().settings.clone();
        let at = d.monitor();
        let (bounds, scale) = monitor_bounds(at);
        let h = (s.top_bar_height as f32 * scale).ceil() as i32;
        let top = if s.top_bar_auto_hide {
            self.bar.release();
            // floating: below what reserves the top
            monitor_work_area(at).0.top
        } else {
            self.bar.reserve(h, Edge::Top, bounds);
            bounds.top
        };
        self.window.place(RECT {
            left: bounds.left,
            top,
            right: bounds.right,
            bottom: top + h,
        });
        self.resize()
    }

    fn resize(&self) -> Result<()> {
        let (w, h) = self.window.client_size();
        let ui = self.window.ui();
        self.window.clear()?;
        let layer = Layer::new(ui, w.max(1.0), h.max(1.0), self.window.scale())?;
        self.window.add(&layer.visual()?)?;
        *self.layer.borrow_mut() = Some(layer);
        self.redraw()
    }

    /// Draws the whole bar again (it is small: one layer).
    pub fn redraw(&self) -> Result<()> {
        let Some(d) = self.dock() else {
            return Ok(());
        };
        let layer = self.layer.borrow();
        let Some(layer) = layer.as_ref() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let c = ui.palette();
        let (w, h) = self.window.client_size();
        let view = self.view(&d);
        let (parts, hits) = lay_out(&view, ui.gfx(), w, h);
        *self.parts.borrow_mut() = parts;
        *self.hits.borrow_mut() = hits;
        let marker = self
            .dragged
            .get()
            .map(|(part, x)| {
                let (zone, before) = self.drop_place(part, x, w);
                self.marker(zone, before, w)
            })
            .or_else(|| self.tray_marker(&d));
        let (parts, hits) = (self.parts.borrow(), self.hits.borrow());
        self.fade.set_speed(ui.speed());
        self.fade.follow(self.hot.get());
        let hot = self.fade.hover();
        // a dragged icon of the notification area goes with the mouse
        let ghost = self
            .tray_press
            .get()
            .filter(|t| t.2)
            .and_then(|(i, ..)| view.items.pinned.get(i).cloned());
        layer.draw(ui, |p| {
            paint(&view, &parts, &hits, hot, p, w, h, &c);
            // edit mode: where a dragged part falls
            if let Some(line) = marker {
                p.fill(Rect::new(line - 1.0, 4.0, 2.0, h - 8.0), 1.0, c.accent);
            }
            if let Some(item) = &ghost {
                let side = view.tray_icon + 8.0;
                let r = Rect::new(self.mouse.get() - side / 2.0, (h - side) / 2.0, side, side);
                item.paint(p, r, view.tray_icon, 1.0, &c);
            }
        })?;
        // the highlight still changing: drawn again in a moment
        if self.fade.running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        Ok(())
    }

    /// What the bar shows now.
    fn view(&self, d: &Dock) -> View {
        let look = d.look();
        View {
            settings: look.settings.clone(),
            tray_icon: look.sizes.tray_icon,
            items: d.items(),
            arrow: !d.items().hidden.is_empty() || self.tray_press.get().is_some_and(|t| t.2),
            signs: d.signs.borrow().clone(),
            language: d.language.borrow().clone(),
            badge: look.badge.get(),
            badge_width: look.badge_width(self.window.ui().gfx()),
            quiet: d.watch.last().quiet,
            app: self.app.borrow().1.clone(),
            keys: self.keys.borrow().clone(),
            monitor: self.monitor_text(d),
            desks: d.desks.borrow().clone(),
            media: self
                .media
                .borrow()
                .clone()
                .filter(|_| d.look().settings.top_bar_media),
            lighter: self.window.ui().lighter(),
        }
    }

    /// The system monitor, only when it is switched on and something of it is chosen.
    fn monitor_text(&self, d: &Dock) -> String {
        let s = &d.look().settings;
        let any =
            s.monitor_cpu || s.monitor_ram || s.monitor_gpu || s.monitor_vram || s.monitor_net;
        if !(any && s.show_system_monitor) {
            return String::new();
        }
        status::monitor_text(s, &d.sample.get(), true)
    }

    /// The third of the bar under the mouse and the part the dragged one goes before.
    fn drop_place(&self, part: &str, x: f32, w: f32) -> (usize, Option<&'static str>) {
        let zone = if x < w / 3.0 {
            0
        } else if x < w * 2.0 / 3.0 {
            1
        } else {
            2
        };
        let Some(d) = self.dock() else {
            return (zone, None);
        };
        let s = d.look().settings.clone();
        let zones = arrange(&s.top_bar_order, s.top_bar_clock_pos);
        let parts = self.parts.borrow();
        let before = zones[zone]
            .iter()
            .filter(|&&id| id != part)
            .find(|&&id| {
                parts
                    .iter()
                    .find(|p| p.0 == id)
                    .is_some_and(|(_, r)| x < r.x + r.w / 2.0)
            })
            .copied();
        (zone, before)
    }

    /// Where the line of a drop is drawn.
    fn marker(&self, zone: usize, before: Option<&str>, w: f32) -> f32 {
        let parts = self.parts.borrow();
        if let Some(r) = before.and_then(|b| parts.iter().find(|p| p.0 == b)) {
            return r.1.x - 1.0;
        }
        let Some(d) = self.dock() else {
            return 0.0;
        };
        let s = d.look().settings.clone();
        let zones = arrange(&s.top_bar_order, s.top_bar_clock_pos);
        let last = zones[zone]
            .iter()
            .rev()
            .find_map(|id| parts.iter().find(|p| p.0 == *id));
        match (last, zone) {
            (Some((_, r)), _) => r.x + r.w + 1.0,
            (None, 0) => 6.0,
            (None, 1) => w / 2.0,
            (None, _) => w - 6.0,
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let hits = self.hits.borrow();
        hits.iter().find(|(_, r)| r.contains(x, y)).map(|h| h.0)
    }

    fn part_at(&self, x: f32, y: f32) -> Option<&'static str> {
        let parts = self.parts.borrow();
        parts.iter().find(|(_, r)| r.contains(x, y)).map(|p| p.0)
    }

    fn rect_of(&self, hit: Hit) -> Option<Rect> {
        let hits = self.hits.borrow();
        hits.iter().find(|h| h.0 == hit).map(|h| h.1)
    }

    /// The point a popup opens from, below the part at `r`; the popups of the dock learn that they are below the bar.
    /// The clock on the screen for the notifications (down to the lower edge of the bar), None without a clock.
    pub fn clock_anchor(&self) -> Option<shell::toasts::Anchor> {
        let r = self.hits.borrow().iter().find(|h| h.0 == Hit::Clock)?.1;
        let (b, scale) = (self.window.bounds(), self.window.scale());
        let rect = windows::Win32::Foundation::RECT {
            left: b.left + (r.x * scale) as i32,
            top: b.top + (r.y * scale) as i32,
            right: b.left + ((r.x + r.w) * scale) as i32,
            bottom: b.bottom,
        };
        Some(shell::toasts::Anchor {
            rect,
            gap: 6.0,
            below: true,
        })
    }

    fn below(&self, d: &Dock, r: Rect) -> POINT {
        let side = Side::Below;
        d.menu.set_side(side);
        d.tip.set_side(side);
        d.preview.set_side(side);
        d.start.set_side(side);
        d.calendar.set_side(side);
        d.control.set_side(side);
        if let Some(t) = d.tray() {
            t.overflow.set_side(side);
        }
        let (b, scale) = (self.window.bounds(), self.window.scale());
        POINT {
            x: b.left + ((r.x + r.w / 2.0) * scale) as i32,
            y: b.bottom + (8.0 * scale) as i32,
        }
    }

    fn click(&self, hit: Hit) -> Result<()> {
        let (Some(d), Some(r)) = (self.dock(), self.rect_of(hit)) else {
            return Ok(());
        };
        let s = d.look().settings.clone();
        let at = self.below(&d, r);
        match hit {
            Hit::System if s.top_bar_system_start => d.start.toggle(at, &s),
            Hit::System | Hit::Lang if d.menu_was_closed() => Ok(()),
            Hit::System => d.menu.open(d.power_menu(), at),
            Hit::App => {
                let handle = self.app.borrow().0;
                let look = d.look();
                let i = look
                    .entries
                    .iter()
                    .position(|e| e.windows.iter().any(|w| w.handle == handle));
                match i {
                    Some(i) => d.menu.open(d.app_menu(i), at),
                    None => Ok(()),
                }
            }
            Hit::Overflow => d.tray().map_or(Ok(()), |t| {
                let size = d.look().sizes.tray_icon;
                t.overflow.toggle(d.items().hidden.clone(), size, at)
            }),
            Hit::Lang => d.menu.open(d.language_menu(), at),
            Hit::Extra(Extra::Search) => d.spotlight.toggle(),
            Hit::Extra(Extra::TaskView) => {
                keys::tap(&[VK_LWIN, VK_TAB]);
                Ok(())
            }
            Hit::Extra(Extra::Bin) => {
                shell::recycle_bin::open();
                Ok(())
            }
            Hit::Extra(Extra::Downloads) => {
                let profile = std::env::var("USERPROFILE").unwrap_or_default();
                programs::open(&format!(r"{profile}\Downloads"), "", false);
                Ok(())
            }
            Hit::Status => d.control.toggle(at, &s),
            Hit::Clock => {
                d.calendar.toggle(at, &s)?;
                if d.calendar.shown() {
                    d.mark_seen()?;
                }
                Ok(())
            }
            Hit::Desktop => {
                keys::tap(&[VK_LWIN, VK_D]);
                Ok(())
            }
            Hit::Widget(n) => d.control.toggle_with(at, &s, WIDGETS[n].0),
            Hit::Monitor => {
                programs::open("taskmgr.exe", "", false);
                Ok(())
            }
            Hit::Desk(i) => {
                status::desk_click(&d.desks.borrow(), i, false);
                Ok(())
            }
            Hit::Media => {
                self.media_command(system::media::Command::PlayPause);
                Ok(())
            }
            Hit::Tray(_) | Hit::Keys => Ok(()),
        }
    }

    /// The right button: the menu of a widget, the power menu over the system menu, else the menu of the bar.
    fn menu(&self, hit: Option<Hit>, x: f32) -> Result<()> {
        let Some(d) = self.dock() else {
            return Ok(());
        };
        let s = d.look().settings.clone();
        let (_, h) = self.window.client_size();
        let r = hit
            .and_then(|h| self.rect_of(h))
            .unwrap_or(Rect::new(x, 0.0, 0.0, h));
        let at = self.below(&d, r);
        let me = d.me.get().cloned().unwrap_or_default();
        let change = move |f: fn(&mut Settings)| {
            let me = me.clone();
            move || {
                if let Some(d) = me.upgrade()
                    && let Err(e) = d.change_settings(f)
                {
                    crate::diag::error("top bar", &e.to_string());
                }
            }
        };
        let items = match hit {
            Some(Hit::System) => d.power_menu(),
            Some(Hit::Status) => return d.control.toggle(at, &s),
            // the language: the same menu as the left button; the clock: the menu of the clock of Windows
            Some(Hit::Lang) => d.language_menu(),
            Some(Hit::Clock) => crate::dock::clock_menu(),
            Some(Hit::Media) => {
                use system::media::Command;
                let me = self.me.borrow().clone();
                let item = |glyph: char, text: &'static str, c: Command| {
                    let me = me.clone();
                    MenuItem::new(glyph, t(text), move || {
                        if let Some(bar) = me.upgrade() {
                            bar.media_command(c);
                        }
                    })
                };
                vec![
                    item('\u{E892}', "Previous", Command::Previous),
                    item('\u{E768}', "Play / pause", Command::PlayPause),
                    item('\u{E893}', "Next", Command::Next),
                ]
            }
            Some(Hit::Widget(n)) => {
                let id = WIDGETS[n].0;
                let me = d.me.get().cloned().unwrap_or_default();
                vec![MenuItem::new(
                    '\u{E8AB}',
                    t("Back to the control center"),
                    move || {
                        if let Some(d) = me.upgrade() {
                            let off = |s: &mut Settings| {
                                let mut on = crate::items::split(&s.top_bar_widgets);
                                on.retain(|&w| w != id);
                                s.top_bar_widgets = on.join("|");
                            };
                            if let Err(e) = d.change_settings(off) {
                                crate::diag::error("top bar", &e.to_string());
                            }
                        }
                    },
                )]
            }
            _ => {
                let mut items = vec![];
                if s.dock_edit_mode {
                    if !s.top_bar_order.is_empty() {
                        items.push(MenuItem::new(
                            '\u{E777}',
                            t("Original order of the parts"),
                            change(|s| s.top_bar_order.clear()),
                        ));
                    }
                    items.push(MenuItem::new(
                        '\u{E73E}',
                        t("Finish editing"),
                        change(|s| s.dock_edit_mode = false),
                    ));
                    items.push(MenuItem::line());
                }
                items.push(MenuItem::new('\u{E9D9}', t("Task Manager"), || {
                    programs::open("taskmgr.exe", "", false);
                }));
                items.push(MenuItem::new(
                    '\u{E713}',
                    t("Settings"),
                    d.later(|d| d.open_settings(Some("topbar"))),
                ));
                items.push(MenuItem::line());
                items.push(MenuItem::new('\u{E7E8}', t("Quit"), quit));
                items
            }
        };
        d.menu.open(items, at)
    }

    /// Asks what plays, on its own thread (Windows may take a while); the bar hears when it comes.
    fn read_media(&self) {
        let (into, waker) = (self.media_came.clone(), self.window.waker());
        std::thread::spawn(move || {
            let now = system::media::playing();
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
            waker.wake();
        });
    }

    /// A command to the player, then what plays is read again.
    fn media_command(&self, c: system::media::Command) {
        let (into, waker) = (self.media_came.clone(), self.window.waker());
        std::thread::spawn(move || {
            system::media::command(c, None);
            std::thread::sleep(Duration::from_millis(300));
            let now = system::media::playing();
            *into.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
            waker.wake();
        });
    }

    /// What plays came: drawn when it changed.
    fn take_media(&self) -> Result<()> {
        let came = self
            .media_came
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(now) = came
            && self.media.replace(now.clone()) != now
        {
            self.redraw()?;
        }
        Ok(())
    }

    /// The app of the active window; Start, the popups and the settings keep the name of the app.
    fn read_app(&self) -> bool {
        // SAFETY: plain calls on a window that may be gone.
        let fg = unsafe { GetForegroundWindow() };
        let handle = fg.0 as isize;
        if handle == 0 || handle == self.app.borrow().0 {
            return false;
        }
        let mut pid = 0;
        // SAFETY: a local out value.
        unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
        if pid == std::process::id() {
            return false;
        }
        let mut class = [0u16; 32];
        // SAFETY: the buffer passes its length.
        let len = unsafe { GetClassNameW(fg, &mut class) };
        let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
        let name = if class == "Progman" || class == "WorkerW" {
            t("Desktop").to_string()
        } else {
            self.dock()
                .and_then(|d| {
                    let look = d.look();
                    let e = look
                        .entries
                        .iter()
                        .find(|e| e.windows.iter().any(|w| w.handle == handle))?;
                    Some(e.name.clone())
                })
                .unwrap_or_else(|| self.process_name(pid))
        };
        *self.app.borrow_mut() = (handle, name);
        true
    }

    /// The description of a program ("Visual Studio Code"), else the name of its file.
    fn process_name(&self, pid: u32) -> String {
        if let Some(name) = self.names.borrow().get(&pid) {
            return name.clone();
        }
        let name = programs::program(pid).map_or(String::new(), |path| {
            programs::name(&path)
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| {
                    Path::new(&path)
                        .file_stem()
                        .map_or(String::new(), |n| n.to_string_lossy().into_owned())
                })
        });
        let mut names = self.names.borrow_mut();
        if names.len() > 200 {
            names.clear();
        }
        names.insert(pid, name.clone());
        name
    }

    fn read_keys(&self) -> bool {
        let Some(d) = self.dock() else {
            return false;
        };
        let s = d.look().settings.clone();
        // SAFETY: plain calls.
        let on = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0.into()) } & 1 != 0;
        let mut keys = vec![];
        if s.show_caps_lock && on(VK_CAPITAL) {
            keys.push("CAPS");
        }
        if s.show_num_lock && on(VK_NUMLOCK) {
            keys.push("NUM");
        }
        let text = keys.join(" ");
        self.keys.replace(text.clone()) != text
    }

    /// A double click on an empty place maximizes the active window or restores it (like its title bar).
    fn double_click(&self) {
        let handle = self.app.borrow().0;
        let hwnd = HWND(handle as *mut _);
        if handle == 0 || self.app.borrow().1 == t("Desktop") {
            return;
        }
        // SAFETY: plain calls on a window of another program, which may be gone: they fail then.
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return;
            }
            let show = if IsZoomed(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_MAXIMIZE
            };
            let _ = ShowWindow(hwnd, show);
        }
    }

    /// Where a dragged icon of the area goes when let go at `x`: under the arrow (none), or before an icon (or at the
    /// end) among the others; nothing when it is far from the area.
    fn tray_target(
        &self,
        d: &Dock,
        i: usize,
        x: f32,
    ) -> Option<Option<Option<shell::tray::TrayIcon>>> {
        let hits = self.hits.borrow();
        if hits
            .iter()
            .any(|(h, r)| *h == Hit::Overflow && x >= r.x && x < r.x + r.w)
        {
            return Some(None);
        }
        let items = d.items();
        let cells: Vec<(usize, Rect)> = hits
            .iter()
            .filter_map(|(h, r)| match h {
                Hit::Tray(j) => Some((*j, *r)),
                _ => None,
            })
            .collect();
        let first = cells.first()?.1;
        let last = cells.last()?.1;
        if x < first.x - 30.0 || x > last.x + last.w + 30.0 {
            return None;
        }
        let before = cells
            .iter()
            .filter(|(j, _)| *j != i)
            .find(|(_, r)| r.x + r.w / 2.0 > x)
            .and_then(|(j, _)| items.pinned.get(*j))
            .map(|item| item.icon.clone());
        Some(Some(before))
    }

    /// The line where a dragged icon of the area would go.
    fn tray_marker(&self, d: &Dock) -> Option<f32> {
        let (i, _, moving) = self.tray_press.get()?;
        if !moving {
            return None;
        }
        let x = self.mouse.get();
        let before = self.tray_target(d, i, x)??;
        let hits = self.hits.borrow();
        let cell = |want: &dyn Fn(usize) -> bool| {
            hits.iter().find_map(|(h, r)| match h {
                Hit::Tray(j) if want(*j) => Some(*r),
                _ => None,
            })
        };
        let items = d.items();
        match before {
            Some(b) => {
                let at = items
                    .pinned
                    .iter()
                    .position(|item| item.icon.identifier() == b.identifier())?;
                cell(&|j| j == at).map(|r| r.x)
            }
            None => cell(&|j| j + 1 == items.pinned.len()).map(|r| r.x + r.w),
        }
    }

    /// An icon dragged out of the window of the hidden icons and let go at `at` (pixels of the screen): kept among the
    /// icons of the bar when it is over the bar. True when it was.
    pub(super) fn take_hidden_icon(
        &self,
        d: &Dock,
        icon: &shell::tray::TrayIcon,
        at: windows::Win32::Foundation::POINT,
    ) -> Result<bool> {
        if !self.window.visible() {
            return Ok(false);
        }
        let r = self.window.bounds();
        let room = (30.0 * self.window.scale()) as i32;
        if at.x < r.left || at.x >= r.right || at.y < r.top || at.y >= r.bottom + room {
            return Ok(false);
        }
        let x = (at.x - r.left) as f32 / self.window.scale();
        let before = match self.tray_target(d, usize::MAX, x) {
            // over the arrow it goes before the first icon (it is hidden already)
            Some(None) => d.items().pinned.first().map(|i| i.icon.clone()),
            Some(Some(before)) => before,
            None => return Ok(false),
        };
        d.keep_tray_icon(icon, before.as_ref(), true)?;
        Ok(true)
    }

    fn drop_tray_icon(&self, d: &Dock, i: usize, x: f32) -> Result<()> {
        let Some(item) = d.items().pinned.get(i).cloned() else {
            return Ok(());
        };
        match self.tray_target(d, i, x) {
            Some(None) => d.keep_tray_icon(&item.icon, None, false),
            Some(Some(before)) => d.keep_tray_icon(&item.icon, before.as_ref(), true),
            None => Ok(()),
        }
    }

    /// The mouse over a tray icon: it learns it, and its name is shown.
    fn tell_tray(&self, d: &Dock, old: Option<Hit>, new: Option<Hit>) {
        d.tip.hide();
        let icon_of = |i: usize| {
            let icon = d.items().pinned.get(i)?.icon.clone();
            let r = self.rect_of(Hit::Tray(i))?;
            Some((icon, r))
        };
        if let Some(Hit::Tray(i)) = old
            && let Some((icon, _)) = icon_of(i)
        {
            icon.mouse(MouseEvent::Leave, cursor());
        }
        if let Some(Hit::Tray(i)) = new
            && let Some((icon, r)) = icon_of(i)
        {
            icon.mouse(MouseEvent::Enter, cursor());
            let at = self.below(d, r);
            d.tip.show(&icon.title, at);
            return;
        }
        let tip = |hit: Hit| -> Option<String> {
            Some(match hit {
                Hit::System => t("System").into(),
                Hit::Extra(Extra::Search) => t("Search").into(),
                Hit::Extra(Extra::TaskView) => t("Task view").into(),
                Hit::Extra(Extra::Bin) => t("Recycle Bin").into(),
                Hit::Extra(Extra::Downloads) => t("Downloads").into(),
                Hit::Lang => d.language.borrow().as_ref()?.name.clone(),
                Hit::Status => status::explain(&d.watch.last()),
                Hit::Desktop => t("Show desktop").into(),
                Hit::Monitor => t("Task Manager").into(),
                Hit::Desk(i) => status::desk_tip(&d.desks.borrow(), i),
                Hit::Media => t("Play / pause – right-click: previous / next").into(),
                Hit::Widget(n) => t(WIDGETS[n].2).into(),
                _ => return None,
            })
        };
        if let Some(hit) = new
            && let Some(text) = tip(hit)
            && let Some(r) = self.rect_of(hit)
        {
            let at = self.below(d, r);
            d.tip.show(&text, at);
        }
    }

    /// Auto-hide: away when the mouse has been elsewhere for a while, back when it touches the top edge.
    fn auto_hide(&self, d: &Dock) -> Result<()> {
        let s = d.look().settings.clone();
        if !s.top_bar_auto_hide {
            if self.hidden.replace(false) {
                self.apply_visible()?;
            }
            return Ok(());
        }
        let c = cursor();
        let (m, _) = monitor_bounds(d.monitor());
        let b = self.window.bounds();
        let busy = d.busy() || d.calendar.shown();
        let over_x = c.x >= m.left && c.x < m.right;
        if self.hidden.get() {
            if over_x && c.y <= m.top + 1 || busy {
                self.hidden.set(false);
                self.idle.set(0);
                self.apply_visible()?;
            }
            return Ok(());
        }
        let in_bar = over_x && c.y >= m.top && c.y < b.bottom + 4;
        if in_bar || busy || self.resize.get().is_some() {
            self.idle.set(0);
            return Ok(());
        }
        self.idle.set(self.idle.get() + 150);
        if self.idle.get() >= 600 {
            self.hidden.set(true);
            self.apply_visible()?;
        }
        Ok(())
    }

    /// A full-screen app on this monitor: the bar steps away.
    fn check_full_screen(&self, d: &Dock) -> Result<()> {
        let mut check = self.full_screen.borrow_mut();
        let popup = d.start.shown() || d.menu.shown() || d.calendar.shown();
        if popup {
            check.forget();
        }
        // SAFETY: a plain call.
        let monitor = unsafe { MonitorFromWindow(self.window.hwnd(), MONITOR_DEFAULTTONEAREST) };
        let (bounds, _) = monitor_bounds(d.monitor());
        let full = !popup && check.check(monitor, bounds);
        drop(check);
        if self.full.replace(full) != full {
            self.apply_visible()?;
        }
        Ok(())
    }

    fn apply_visible(&self) -> Result<()> {
        let show = !self.hidden.get() && !self.full.get();
        if self.shown.replace(show) == show {
            return Ok(());
        }
        if show {
            self.window.show();
            self.place()
        } else {
            self.window.hide();
            Ok(())
        }
    }

    /// A press closes the pop-ups, as on the dock; the one the pressed part toggles stays.
    fn dismiss(&self, button: Button, hit: Option<Hit>) {
        use crate::dock::Keep;
        let Some(d) = self.dock() else {
            return;
        };
        let start = d.look().settings.top_bar_system_start;
        let keep = match (button, hit) {
            (_, Some(Hit::Status)) => Keep::Control,
            (Button::Left, Some(Hit::Clock)) => Keep::Calendar,
            (Button::Left, Some(Hit::System)) if start => Keep::Start,
            (Button::Left, Some(Hit::System | Hit::Lang)) => Keep::Menu,
            (Button::Left, Some(Hit::Overflow)) => Keep::Overflow,
            _ => Keep::Nothing,
        };
        d.dismiss_except(keep);
    }

    fn press(&self, x: f32, y: f32) {
        self.pressed.set(self.hit(x, y));
        let Some(d) = self.dock() else {
            return;
        };
        if !d.look().settings.dock_edit_mode {
            // an icon of the notification area: dragged, or clicked when let go in place
            if let Some(Hit::Tray(i)) = self.hit(x, y)
                && !super::tray_drag::ctrl()
            {
                self.tray_press.set(Some((i, x, false)));
                self.window.capture();
            }
            return;
        }
        let (_, h) = self.window.client_size();
        if y >= h - 8.0 {
            self.resize
                .set(Some((cursor().y, d.look().settings.top_bar_height)));
            self.window.capture();
        } else if let Some(part) = self.part_at(x, y) {
            self.dragged.set(Some((part, x)));
            self.window.capture();
        }
    }

    fn mouse_move(&self, x: f32, y: f32) -> Result<()> {
        let Some(d) = self.dock() else {
            return Ok(());
        };
        if let Some((from, height)) = self.resize.get() {
            let by = (cursor().y - from) as f64 / f64::from(self.window.scale());
            let new = (height + by).clamp(24.0, 44.0).round();
            if new != d.look().settings.top_bar_height {
                d.change_settings(|s| s.top_bar_height = new)?;
            }
            return Ok(());
        }
        if let Some((part, _)) = self.dragged.get() {
            self.dragged.set(Some((part, x)));
            return self.redraw();
        }
        if let Some((i, from, moving)) = self.tray_press.get() {
            self.mouse.set(x);
            if !moving && (x - from).abs() >= super::DRAG_START {
                self.tray_press.set(Some((i, from, true)));
                d.tip.hide();
            }
            if self.tray_press.get().is_some_and(|t| t.2) {
                return self.redraw();
            }
            return Ok(());
        }
        let (_, h) = self.window.client_size();
        let edit = d.look().settings.dock_edit_mode;
        self.window.set_cursor(if edit && y >= h - 8.0 {
            Cursor::SizeNorthSouth
        } else {
            Cursor::Arrow
        });
        let hit = self.hit(x, y);
        let old = self.hot.replace(hit);
        if old != hit {
            self.tell_tray(&d, old, hit);
            self.redraw()?;
        }
        Ok(())
    }

    fn release(&self, button: Button, x: f32, y: f32) -> Result<()> {
        let Some(d) = self.dock() else {
            return Ok(());
        };
        if self.resize.take().is_some() {
            self.window.release_capture();
            return Ok(());
        }
        if let Some((i, _, moving)) = self.tray_press.take() {
            self.window.release_capture();
            if moving {
                self.pressed.set(None);
                self.drop_tray_icon(&d, i, x)?;
                return self.redraw();
            }
        }
        // Ctrl + click: the icon goes under the arrow
        if button == Button::Left
            && super::tray_drag::ctrl()
            && let Some(Hit::Tray(i)) = self.hit(x, y)
        {
            self.pressed.set(None);
            if let Some(item) = d.items().pinned.get(i) {
                d.keep_tray_icon(&item.icon, None, false)?;
            }
            return Ok(());
        }
        if let Some((part, start)) = self.dragged.take() {
            self.window.release_capture();
            // a click, not a drag
            if (x - start).abs() < 4.0 && self.part_at(x, y) == Some(part) {
                return self.redraw();
            }
            let (w, _) = self.window.client_size();
            let (zone, before) = self.drop_place(part, x, w);
            let s = d.look().settings.clone();
            let zones = arrange(&s.top_bar_order, s.top_bar_clock_pos);
            let order = store(&moved(zones, part, zone, before));
            return d.change_settings(|s| {
                s.top_bar_order = order;
                if part == "clock" {
                    s.top_bar_clock_pos = zone as i32;
                }
            });
        }
        let hit = self.hit(x, y);
        if self.pressed.take() != hit {
            return Ok(());
        }
        if let Some(Hit::Tray(i)) = hit {
            if let (Some(t), Some(item), Some(r)) = (
                d.tray(),
                d.items().pinned.get(i).cloned(),
                self.rect_of(Hit::Tray(i)),
            ) {
                d.tip.hide();
                // the app needs the foreground to show (and close) its menu
                self.window.activate();
                d.tray_clicked(button);
                t.clicks
                    .up(&t.tray, &item.icon, button, self.window.to_screen(r));
            }
            return Ok(());
        }
        d.tip.hide();
        match (button, hit) {
            (Button::Left, Some(h)) => self.click(h),
            (Button::Left, None) => {
                // SAFETY: a plain call.
                let limit = Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }));
                let now = Instant::now();
                match self.last_click.take() {
                    Some((at, from)) if now - at < limit && (x - from).abs() < 6.0 => {
                        self.double_click()
                    }
                    _ => self.last_click.set(Some((now, x))),
                }
                Ok(())
            }
            (Button::Right, hit) => self.menu(hit, x),
            (Button::Middle, Some(Hit::Desk(i))) => {
                status::desk_click(&d.desks.borrow(), i, true);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn handle(&self, e: Event) -> Result<()> {
        match e {
            Event::Size | Event::Scale | Event::Theme => self.resize()?,
            Event::Screens => self.place()?,
            Event::Move(x, y) => self.mouse_move(x, y)?,
            Event::Leave => {
                if let Some(d) = self.dock()
                    && let Some(old) = self.hot.take()
                {
                    self.tell_tray(&d, Some(old), None);
                    self.redraw()?;
                }
            }
            Event::Down(b, x, y) => {
                self.dismiss(b, self.hit(x, y));
                self.press(x, y);
            }
            Event::Up(button, x, y) => self.release(button, x, y)?,
            // the wheel sets the volume
            Event::Wheel(wheel) => {
                if let Some(d) = self.dock() {
                    d.watch.change_volume(wheel.signum() * 0.02);
                }
            }
            Event::Timer(SECOND) => {
                let tick = self.ticks.get().wrapping_add(1);
                self.ticks.set(tick);
                if let Some(d) = self.dock() {
                    self.check_full_screen(&d)?;
                    // what plays: every two seconds while shown
                    if d.look().settings.top_bar_media && tick.is_multiple_of(2) {
                        self.read_media();
                    }
                }
                self.redraw()?;
            }
            Event::Wake => self.take_media()?,
            Event::Timer(FADE_TIMER) => self.redraw()?,
            Event::Timer(QUICK) => {
                let changed = self.read_keys() | self.read_app();
                if let Some(d) = self.dock() {
                    self.auto_hide(&d)?;
                }
                if changed {
                    self.redraw()?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// What the bar shows, read from the dock.
pub struct View {
    pub settings: Settings,
    pub tray_icon: f32,
    pub items: Rc<Items>,
    /// The arrow of the hidden icons: there are some, or an icon is dragged (it can be dropped there).
    pub arrow: bool,
    pub signs: Signs,
    pub language: Option<Language>,
    pub badge: Option<usize>,
    pub badge_width: f32,
    /// Do not disturb is on.
    pub quiet: bool,
    /// The name of the app of the active window.
    pub app: String,
    /// "CAPS NUM", as they are on.
    pub keys: String,
    /// The system monitor in one line, empty when it is off.
    pub monitor: String,
    pub desks: shell::virtual_desktops::Desktops,
    /// What plays ("Artist – title") and whether it plays; None when nothing (or not shown).
    pub media: Option<(String, bool)>,
    /// The lighter drawing is on (by hand, on battery, or with an old graphics driver).
    pub lighter: bool,
}

/// The width of a part, 0 when it is not shown.
fn width(v: &View, gfx: &Gfx, id: &str) -> f32 {
    let s = &v.settings;
    let extra = |on: bool| if on && s.sys_icons_on_bar { 30.0 } else { 0.0 };
    match id {
        "system" if s.top_bar_system_menu => 41.0,
        "app" if s.top_bar_app_name && !v.app.is_empty() => {
            (gfx.measure(&v.app, APP).ceil() + 20.0).min(440.0)
        }
        "tray" => {
            let arrow = if v.arrow { 19.0 } else { 0.0 };
            v.items.pinned.len() as f32 * (v.tray_icon + 8.0) + arrow
        }
        "keys" if !v.keys.is_empty() => gfx.measure(&v.keys, KEYS).ceil() + 8.0,
        // on a capsule: the note, the text (at most 280), play or pause
        "media" if v.media.is_some() => {
            let text = v
                .media
                .as_ref()
                .map_or(0.0, |m| gfx.measure(&m.0, MEDIA).ceil());
            8.0 + 10.0 + 12.0 + 8.0 + text.min(280.0) + 8.0 + 12.0 + 10.0
        }
        "desks" if s.show_desktops => {
            let step = crate::layout::DESK + SPACING;
            (v.desks.names.len() + 1) as f32 * step - SPACING
        }
        // on a capsule, 4 from the parts beside it
        "monitor" if !v.monitor.is_empty() => gfx.measure(&v.monitor, MONITOR).ceil() + 28.0,
        "lang" => v.language.as_ref().map_or(0.0, |l| l.width(s, gfx)),
        "search" => extra(s.show_search_buttons),
        "taskview" => extra(s.show_task_view_button),
        "sysbin" => extra(s.show_recycle_bin),
        "downloads" => extra(s.show_downloads),
        "status" => {
            let w = v.signs.width(gfx);
            if w > 0.0 { w + 16.0 } else { 0.0 }
        }
        "clock" if s.show_clock => {
            let (time, date) = clock_texts(s);
            let [a, b] = clock_styles(s);
            let moon = if v.quiet { a.size + 5.0 } else { 0.0 };
            let mut w = 16.0 + moon + gfx.measure(&time, a).ceil();
            if s.show_date {
                w += 10.0 + gfx.measure(&date, b).ceil();
            }
            w + v.badge_width
        }
        "desktop" if s.show_desktop_button => 12.0,
        w if w.starts_with("w:") && crate::control::on_bar(s, &w[2..]) => 30.0,
        _ => 0.0,
    }
}

type Parts = Vec<(&'static str, Rect)>;
type Hits = Vec<(Hit, Rect)>;

/// The parts in their places: the left ones from the left, the right ones up to the right, the middle ones around the
/// middle; and what can be clicked in them.
fn lay_out(v: &View, gfx: &Gfx, w: f32, h: f32) -> (Parts, Hits) {
    let s = &v.settings;
    let zones = arrange(&s.top_bar_order, s.top_bar_clock_pos);
    let (y, ih) = (3.0, (h - 6.0).max(18.0));
    let mut parts = vec![];
    for (z, zone) in zones.iter().enumerate() {
        let widths: Vec<(&'static str, f32)> = zone
            .iter()
            .map(|&id| (id, width(v, gfx, id)))
            .filter(|(_, w)| *w > 0.0)
            .collect();
        let total: f32 = widths.iter().map(|(_, w)| w + SPACING).sum::<f32>() - SPACING;
        let mut x = match z {
            0 => 6.0,
            1 => ((w - total) / 2.0).round(),
            _ => w - 6.0 - total,
        };
        for (id, width) in widths {
            parts.push((id, Rect::new(x, y, width, ih)));
            x += width + SPACING;
        }
    }
    let mut hits = vec![];
    for &(id, r) in &parts {
        let hit = match id {
            "system" => Hit::System,
            "app" => Hit::App,
            "tray" => {
                let icon = v.tray_icon + 8.0;
                for i in 0..v.items.pinned.len() {
                    let x = r.x + i as f32 * icon;
                    hits.push((Hit::Tray(i), Rect::new(x, r.y, icon, r.h)));
                }
                if v.arrow {
                    let x = r.x + r.w - 19.0;
                    hits.push((Hit::Overflow, Rect::new(x, r.y, 19.0, r.h)));
                }
                continue;
            }
            "desks" => {
                let step = crate::layout::DESK + SPACING;
                for i in 0..=v.desks.names.len() {
                    let x = r.x + i as f32 * step;
                    hits.push((Hit::Desk(i), Rect::new(x, r.y, crate::layout::DESK, r.h)));
                }
                continue;
            }
            "keys" => Hit::Keys,
            "media" => Hit::Media,
            "monitor" => Hit::Monitor,
            "lang" => Hit::Lang,
            "search" => Hit::Extra(Extra::Search),
            "taskview" => Hit::Extra(Extra::TaskView),
            "sysbin" => Hit::Extra(Extra::Bin),
            "downloads" => Hit::Extra(Extra::Downloads),
            "status" => Hit::Status,
            "clock" => Hit::Clock,
            "desktop" => Hit::Desktop,
            w => match WIDGETS.iter().position(|x| x.0 == &w[2..]) {
                Some(n) => Hit::Widget(n),
                None => continue,
            },
        };
        hits.push((hit, r));
    }
    (parts, hits)
}

#[allow(clippy::too_many_arguments)]
fn paint(
    v: &View,
    parts: &Parts,
    hits: &Hits,
    hot: Hover<Hit>,
    p: &Painter,
    w: f32,
    h: f32,
    c: &Palette,
) {
    let s = &v.settings;
    // a line along the lower edge (with the outline)
    if s.dock_outline || v.lighter {
        p.fill(Rect::new(0.0, h - 1.0, w, 1.0), 0.0, c.divider);
    }
    for &(hit, r) in hits {
        let own = matches!(hit, Hit::Tray(_) | Hit::Monitor | Hit::Desk(_) | Hit::Media);
        if !own {
            hot.fill(p, hit, r, CONTROL_RADIUS, c.hover);
        }
    }
    let gfx = p.gfx;
    for &(id, r) in parts {
        match id {
            "system" => paint_system(p, r, c),
            "app" => {
                let text = Rect::new(r.x + 10.0, r.y, r.w - 20.0, r.h);
                p.text(&v.app, text, APP, c.text);
            }
            "tray" => {
                let icon = v.tray_icon + 8.0;
                for (i, item) in v.items.pinned.iter().enumerate() {
                    let cell = Rect::new(r.x + i as f32 * icon, r.y, icon, r.h);
                    let lit = hot.level(Hit::Tray(i));
                    item.paint(p, cell, v.tray_icon, lit, c);
                }
                if v.arrow {
                    let arrow = Rect::new(r.x + r.w - 19.0, r.y, 19.0, r.h);
                    p.glyph('\u{E70D}', arrow, 10.0, c.text);
                }
            }
            "keys" => p.text(&v.keys, r, KEYS, c.text),
            "media" => {
                let Some((text, playing)) = &v.media else {
                    continue;
                };
                let capsule = Rect::new(r.x + 4.0, r.y + 1.0, r.w - 8.0, r.h - 2.0);
                p.fill(capsule, CONTROL_RADIUS, c.control);
                hot.fill(p, Hit::Media, capsule, CONTROL_RADIUS, c.hover);
                let mut x = capsule.x + 10.0;
                p.glyph(
                    '\u{EC4F}',
                    Rect::new(x, capsule.y, 12.0, capsule.h),
                    12.0,
                    c.text,
                );
                x += 12.0 + 8.0;
                let w = capsule.x + capsule.w - 10.0 - 12.0 - 8.0 - x;
                let line = Rect::new(x, capsule.y, w, capsule.h);
                p.clip(line, |p| p.text(text, line, MEDIA, c.text));
                let state = if *playing { '\u{E769}' } else { '\u{E768}' };
                let at = Rect::new(
                    capsule.x + capsule.w - 10.0 - 12.0,
                    capsule.y,
                    12.0,
                    capsule.h,
                );
                p.glyph(state, at, 12.0, c.text);
            }
            "desks" => {
                let rects: Vec<Rect> = hits
                    .iter()
                    .filter(|h| matches!(h.0, Hit::Desk(_)))
                    .map(|h| h.1)
                    .collect();
                let hot = hot.map(|h| match h {
                    Hit::Desk(i) => Some(i),
                    _ => None,
                });
                status::paint_desks(p, &rects, &v.desks, hot, c);
            }
            "monitor" => {
                // on a slightly lighter surface, so its text does not run into the icons
                let capsule = Rect::new(r.x + 4.0, r.y + 1.0, r.w - 8.0, r.h - 2.0);
                p.fill(capsule, CONTROL_RADIUS, c.control);
                hot.fill(p, Hit::Monitor, capsule, CONTROL_RADIUS, c.hover);
                p.text(&v.monitor, capsule, MONITOR, c.text2);
            }
            "lang" => {
                if let Some(l) = &v.language {
                    l.paint(p, s, r, c);
                }
            }
            "search" => p.glyph('\u{E721}', r, 14.0, c.text),
            "taskview" => p.glyph('\u{E7C4}', r, 14.0, c.text),
            "sysbin" => p.glyph('\u{E74D}', r, 14.0, c.text),
            "downloads" => p.glyph('\u{E896}', r, 14.0, c.text),
            "status" => {
                let inner = Rect::new(r.x + 8.0, r.y, r.w - 16.0, r.h);
                v.signs.paint(p, gfx, inner, c);
            }
            "clock" => paint_clock(v, p, r, c),
            "desktop" => {
                let line = Rect::new(r.x + 5.0, r.y + (r.h - 14.0) / 2.0, 2.0, 14.0);
                p.fill(line, 0.0, c.divider);
            }
            w => {
                if let Some(&(_, glyph, _)) = WIDGETS.iter().find(|x| x.0 == &w[2..]) {
                    p.glyph(glyph, r, 14.0, c.text);
                }
            }
        }
    }
}

/// One line as on macOS: Do not disturb as a small moon, the time bold, the date lighter, the new notifications.
fn paint_clock(v: &View, p: &Painter, r: Rect, c: &Palette) {
    let s = &v.settings;
    let (time, date) = clock_texts(s);
    let [a, b] = clock_styles(s);
    let gfx = p.gfx;
    let mut x = r.x + 8.0;
    if v.quiet {
        let moon = Rect::new(x, r.y, a.size, r.h);
        p.glyph('\u{E708}', moon, a.size * 0.95, c.text);
        x += a.size + 5.0;
    }
    let tw = gfx.measure(&time, a).ceil();
    p.text(&time, Rect::new(x, r.y, tw, r.h), a, c.text);
    x += tw;
    if s.show_date {
        x += 10.0;
        let dw = gfx.measure(&date, b).ceil();
        p.text(&date, Rect::new(x, r.y, dw, r.h), b, c.text2);
        x += dw;
    }
    if let Some(n) = v.badge.filter(|&n| n > 0) {
        let badge = Rect::new(
            x + 8.0,
            r.y + (r.h - 16.0) / 2.0,
            v.badge_width - 16.0,
            16.0,
        );
        p.fill(badge, CONTROL_RADIUS, c.accent.with_alpha(61));
        p.text(&badge_text(n), badge, BADGE, c.accent);
    }
}

/// A picture of the bar, to look at without the window.
#[cfg(test)]
pub fn picture(
    v: &View,
    w: f32,
    hot: Option<Hit>,
    gfx: &Gfx,
    c: &Palette,
    back: Color,
) -> Result<Pixels> {
    let h = v.settings.top_bar_height as f32;
    let (parts, hits) = lay_out(v, gfx, w, h);
    gfx.off_screen(w, h, 1.0, back, |p| {
        paint(v, &parts, &hits, Hover::at(hot), p, w, h, c)
    })
}

/// The time and the date on one line; the short date as the short one of the dock, with the day.
fn clock_texts(s: &Settings) -> (String, String) {
    let now = clock::now();
    let date = if s.date_mode == 2 {
        let short = Settings {
            date_mode: 0,
            ..s.clone()
        };
        clock::date(&short, &now)
    } else {
        clock::date(s, &now)
    };
    (clock::time(s, &now), date)
}

/// The time bold and a little bigger than in the dock, the date lighter.
fn clock_styles(s: &Settings) -> [Style; 2] {
    let time = (s.clock_font_size as f32 + 1.5).max(12.0);
    let date = (s.date_font_size as f32 + 1.0).max(11.0);
    [
        Style::new(Font::Semibold, time, Align::Start),
        Style::new(Font::Text, date, Align::Start),
    ]
}

/// The system menu like the activities indicator of GNOME: a pill and two dots.
fn paint_system(p: &Painter, r: Rect, c: &Palette) {
    let k = 25.0 / 31.0;
    let (h, x) = (6.0 * k, r.x + 8.0);
    let y = r.y + (r.h - h) / 2.0;
    p.fill(Rect::new(x, y, 14.0 * k, h), h / 2.0, c.text);
    p.fill(Rect::new(x + 16.0 * k, y, h, h), h / 2.0, c.text);
    p.fill(Rect::new(x + 25.0 * k, y, h, h), h / 2.0, c.text);
}

impl Handler for TopBar {
    fn event(&self, e: Event) {
        if let Err(err) = self.handle(e) {
            crate::diag::error("top bar", &err.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_in_three_places() {
        let zones = arrange("", 2);
        assert_eq!(zones[0], ["system", "app", "desks"]);
        assert!(zones[1].is_empty());
        assert_eq!(zones[2].last(), Some(&"w:power"));
        assert!(zones[2].contains(&"clock"));
        // the clock in the middle, a part moved to the left
        let zones = arrange("", 1);
        assert_eq!(zones[1], ["clock"]);
        let zones = moved(zones, "status", 0, Some("app"));
        assert_eq!(zones[0], ["system", "status", "app", "desks"]);
        let stored = store(&zones);
        assert!(stored.starts_with("system|status|app|desks;clock;"));
        assert_eq!(arrange(&stored, 1), zones);
        // unknown and repeated ids are left out
        let zones = arrange("x|app|app;;clock", 2);
        assert_eq!(zones[0], ["app", "system", "desks"]);
    }
}
