//! The dock: the Start button, pinned apps and the clock.

use crate::clock;
use crate::layout::{Content, Places, Sizes, places};
use crate::search::Search;
use crate::tray::{Clicks, Items, Overflow, cursor};
use config::{Pin, Settings};
use shell::tray::{MouseEvent, Tray};
use shell::{AppBar, Edge, HiddenTaskbar};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use ui::*;
use windows::Win32::Foundation::{POINT, RECT};
use windows::core::Result;

/// What the mouse can point at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Start,
    App(usize),
    Tray(usize),
    Arrow,
    Clock,
}

/// What is drawn, also without any window.
pub struct Look {
    settings: Settings,
    pub sizes: Sizes,
    icons: Vec<Pixels>,
    names: Vec<String>,
    time: RefCell<(String, String)>,
}

impl Look {
    pub fn new(settings: Settings, pins: &[Pin], scale: f32) -> Look {
        let sizes = Sizes::new(&settings);
        // sharp also when magnified
        let px = (sizes.icon * sizes.magnification * scale).round() as u32;
        let mut look = Look {
            settings,
            sizes,
            icons: vec![],
            names: vec![],
            time: RefCell::default(),
        };
        for pin in pins {
            let path = match (&pin.path, &pin.app_id) {
                (Some(p), _) => p.clone(),
                (None, Some(id)) => format!(r"shell:AppsFolder\{id}"),
                _ => continue,
            };
            // an app that is gone has no icon and no place
            if let Ok(icon) = shell_icon(&path, px) {
                look.icons.push(icon);
                look.names.push(pin.name.clone().unwrap_or_default());
            }
        }
        look.tick();
        look
    }

    /// True when the clock shows something else now.
    fn tick(&self) -> bool {
        let now = clock::now();
        let s = &self.settings;
        let new = (clock::time(s, &now), clock::date(s, &now));
        self.time.replace(new.clone()) != new
    }

    fn clock_styles(&self) -> [Style; 2] {
        let s = &self.settings;
        [
            Style::new(Font::Semibold, s.clock_font_size as f32, Align::Middle),
            Style::new(Font::Text, s.date_font_size as f32, Align::Middle),
        ]
    }

    pub fn places(&self, gfx: &Gfx, tray: usize, arrow: bool) -> Places {
        let time = self.time.borrow();
        let [a, b] = self.clock_styles();
        let clock = gfx.measure(&time.0, a).max(gfx.measure(&time.1, b)) + 16.0;
        let content = Content {
            apps: self.icons.len(),
            tray,
            arrow,
            clock,
        };
        places(&self.settings, &self.sizes, content)
    }

    /// The logo, drawn on a grid of 100 units.
    fn start(&self, p: &Painter) {
        let size = self.sizes.system_icon * 0.86;
        let (unit, edge) = (size / 100.0, (self.sizes.slot - size) / 2.0);
        p.at(edge, edge, |p| {
            for (x, y, radius) in [
                (0.0, 0.0, 15.0),
                (55.0, 0.0, 15.0),
                (0.0, 55.0, 15.0),
                (55.0, 55.0, 22.5),
            ] {
                let r = Rect::new(x * unit, y * unit, 45.0 * unit, 45.0 * unit);
                let (from, to) = (Color(0xFF60_CDFF), Color(0xFF00_78D4));
                p.fill_gradient(r, radius * unit, size, from, to);
            }
        });
    }

    fn clock(&self, p: &Painter, r: Rect, c: &Palette) {
        let time = self.time.borrow();
        let [a, b] = self.clock_styles();
        let (ha, hb) = (a.size * 1.33, b.size * 1.33);
        let top = r.y + (r.h - ha - hb) / 2.0;
        p.text(&time.0, Rect::new(r.x, top, r.w, ha), a, c.text);
        p.text(&time.1, Rect::new(r.x, top + ha, r.w, hb), b, c.text);
    }

    /// The whole dock in one picture.
    #[cfg(test)]
    pub fn paint(&self, p: &Painter, places: &Places, hot: Option<Part>, c: &Palette) {
        if let Some(r) = hot.and_then(|h| place_of(places, h)) {
            p.fill(r, 6.0, c.hover);
        }
        if let Some(r) = places.start {
            p.at(r.x, r.y, |p| self.start(p));
        }
        for (r, icon) in places.apps.iter().zip(&self.icons) {
            p.picture(icon, r.inset((r.w - self.sizes.icon) / 2.0));
        }
        if let Some(r) = places.clock {
            self.clock(p, r, c);
        }
    }
}

fn place_of(p: &Places, part: Part) -> Option<Rect> {
    match part {
        Part::Start => p.start,
        Part::App(i) => p.apps.get(i).copied(),
        Part::Tray(i) => p.tray.get(i).copied(),
        Part::Arrow => p.arrow,
        Part::Clock => p.clock,
    }
}

/// The drawn parts of the window.
struct Layers {
    places: Places,
    highlight: Layer,
    start: Option<Layer>,
    apps: Vec<Layer>,
    /// The tray icons and the arrow, as wide as the dock.
    tray: Layer,
    clock: Option<Layer>,
}

/// The notification area in place of the one of Windows.
pub struct TrayParts {
    pub tray: Rc<Tray>,
    overflow: Rc<Overflow>,
    clicks: Clicks,
    /// Identifiers of the icons outside the arrow.
    pins: Vec<String>,
}

pub struct Dock {
    tray: RefCell<Option<Rc<TrayParts>>>,
    items: RefCell<Rc<Items>>,
    tip: Rc<Tooltip>,
    /// Before the window: it goes first.
    bar: AppBar,
    taskbar: RefCell<Option<Rc<HiddenTaskbar>>>,
    window: Rc<Window>,
    menu: Rc<Menu>,
    search: Rc<Search>,
    pins: Vec<Pin>,
    look: RefCell<Rc<Look>>,
    layers: RefCell<Option<Rc<Layers>>>,
    hot: Cell<Option<Part>>,
    /// The wave of bigger icons follows the mouse.
    magnifying: Cell<bool>,
    monitor: Option<POINT>,
}

const TICK: usize = 1;

impl Dock {
    /// On the monitor with the point, or on the main one.
    pub fn new(
        ui: &Rc<Ui>,
        settings: Settings,
        pins: Vec<Pin>,
        monitor: Option<POINT>,
        taskbar: Option<HiddenTaskbar>,
    ) -> Result<Rc<Dock>> {
        let (_, scale) = monitor_work_area(monitor);
        let window = Window::new(ui, crate::TITLE, WindowKind::Bar)?;
        let dock = Rc::new(Dock {
            tray: RefCell::default(),
            items: RefCell::default(),
            tip: Tooltip::new(ui)?,
            bar: AppBar::new(window.hwnd()),
            taskbar: RefCell::new(taskbar.map(Rc::new)),
            window,
            menu: Menu::new(ui)?,
            search: Search::new(ui)?,
            look: RefCell::new(Rc::new(Look::new(settings, &pins, scale))),
            pins,
            layers: RefCell::default(),
            hot: Cell::default(),
            magnifying: Cell::default(),
            monitor,
        });
        let weak: Weak<Dock> = Rc::downgrade(&dock);
        dock.window.set_handler(weak);
        dock.build()?;
        dock.window.show();
        dock.window.timer(TICK, 1000);
        Ok(dock)
    }

    /// Takes the tray icons over from Explorer.
    pub fn start_tray(&self, pins: Vec<String>) -> Result<()> {
        let waker = self.window.waker();
        let tray = Rc::new(Tray::new(move || waker.wake())?);
        *self.tray.borrow_mut() = Some(Rc::new(TrayParts {
            overflow: Overflow::new(self.window.ui(), tray.clone())?,
            tray,
            clicks: Clicks::default(),
            pins,
        }));
        self.update_tray()
    }

    fn tray(&self) -> Option<Rc<TrayParts>> {
        self.tray.borrow().clone()
    }

    fn items(&self) -> Rc<Items> {
        self.items.borrow().clone()
    }

    fn read_tray(&self, scale: f32) {
        if let Some(t) = self.tray() {
            let look = self.look();
            let px = (look.sizes.tray_icon * scale).round() as u32;
            let new = Items::new(&t.tray, &look.settings, &t.pins, px, &self.items());
            *self.items.borrow_mut() = Rc::new(new);
        }
    }

    fn update_tray(&self) -> Result<()> {
        let count = |i: &Items| (i.pinned.len(), i.hidden.is_empty());
        let before = count(&self.items());
        self.read_tray(self.window.scale());
        if let Some(t) = self.tray() {
            t.overflow.update(&self.items().hidden);
        }
        if count(&self.items()) == before {
            self.draw_tray()
        } else {
            self.build()
        }
    }

    fn draw_tray(&self) -> Result<()> {
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let (ui, items, hot) = (self.window.ui(), self.items(), self.hot.get());
        let (colors, size) = (ui.palette(), self.look().sizes.tray_icon);
        l.tray.draw(ui, |p| {
            for (i, (r, item)) in l.places.tray.iter().zip(&items.pinned).enumerate() {
                item.paint(p, *r, size, hot == Some(Part::Tray(i)), &colors);
            }
            if let Some(r) = l.places.arrow {
                if hot == Some(Part::Arrow) {
                    p.fill(r, 4.0, colors.hover);
                }
                p.glyph('\u{E70E}', r, 10.0, colors.text);
            }
        })
    }

    /// The content and the place of the tray icon.
    fn tray_icon(&self, i: usize) -> Option<(shell::tray::TrayIcon, RECT)> {
        let icon = self.items().pinned.get(i)?.icon.clone();
        let r = *self.layers()?.places.tray.get(i)?;
        Some((icon, self.window.to_screen(r)))
    }

    fn look(&self) -> Rc<Look> {
        self.look.borrow().clone()
    }

    fn layers(&self) -> Option<Rc<Layers>> {
        self.layers.borrow().clone()
    }

    /// Makes the window as long as its content and draws all of it.
    fn build(&self) -> Result<()> {
        let (screen, scale) = monitor_bounds(self.monitor);
        let (look, ui) = (self.look(), self.window.ui());
        let items = self.items();
        let places = look.places(ui.gfx(), items.pinned.len(), !items.hidden.is_empty());
        let px = |points: f32| (points * scale).round() as i32;
        let (w, h) = (px(places.width), px(look.sizes.height()));
        let gap = px(look.settings.bottom_margin as f32);
        // the prototype is always at the bottom
        let area = self.bar.reserve(h + gap, Edge::Bottom, screen);
        let left = area.left + (area.right - area.left - w) / 2;
        let bottom = area.bottom - gap;
        self.window.place(RECT {
            left,
            top: bottom - h,
            right: left + w,
            bottom,
        });
        self.window.clear()?;
        let slot = Rect::new(0.0, 0.0, look.sizes.slot, look.sizes.slot);
        let add = |r: Rect| -> Result<Layer> {
            let l = Layer::new(ui, r.w, r.h, scale)?;
            l.place(r.x, r.y)?;
            self.window.add(&l.visual()?)?;
            Ok(l)
        };
        let highlight = add(slot)?;
        highlight.draw(ui, |p| p.fill(slot, 6.0, ui.palette().hover))?;
        let start = places.start.map(add).transpose()?;
        if let Some(l) = &start {
            l.draw(ui, |p| look.start(p))?;
        }
        let mut apps = vec![];
        for (r, icon) in places.apps.iter().zip(&look.icons) {
            let l = add(*r)?;
            let at = slot.inset((slot.w - look.sizes.icon) / 2.0);
            l.draw(ui, |p| p.picture(icon, at))?;
            apps.push(l);
        }
        if ui.speed() > 0.0 {
            for l in apps.iter().chain(&start) {
                motion::soften_scale(&l.visual()?, 100.0 * ui.speed())?;
            }
        }
        let tray = add(Rect::new(0.0, 0.0, places.width, look.sizes.height()))?;
        let clock = places.clock.map(add).transpose()?;
        *self.layers.borrow_mut() = Some(Rc::new(Layers {
            places,
            highlight,
            start,
            apps,
            tray,
            clock,
        }));
        self.point(None)?;
        self.draw_tray()?;
        self.draw_clock()
    }

    fn draw_clock(&self) -> Result<()> {
        let Some(layers) = self.layers() else {
            return Ok(());
        };
        let (Some(l), Some(r)) = (&layers.clock, layers.places.clock) else {
            return Ok(());
        };
        let ui = self.window.ui();
        let colors = ui.palette();
        l.draw(ui, |p| {
            let r = Rect::new(0.0, 0.0, r.w, r.h);
            if self.hot.get() == Some(Part::Clock) {
                p.fill(r, 6.0, colors.hover);
            }
            self.look().clock(p, r, &colors);
        })
    }

    fn under(&self, x: f32, y: f32) -> Option<Part> {
        let layers = self.layers()?;
        let p = &layers.places;
        let apps = (0..p.apps.len()).map(Part::App);
        let tray = (0..p.tray.len()).map(Part::Tray);
        let single = [Part::Start, Part::Arrow, Part::Clock].into_iter();
        let mut parts = single.chain(apps).chain(tray);
        parts.find(|part| place_of(p, *part).is_some_and(|r| r.contains(x, y)))
    }

    /// The highlight and the magnification for the mouse at `at`.
    fn point(&self, at: Option<(f32, f32)>) -> Result<()> {
        let hot = at.and_then(|(x, y)| self.under(x, y));
        let old = self.hot.replace(hot);
        let changed = old != hot;
        if changed {
            self.tell_tray(old, hot);
        }
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let look = self.look();
        let icon = hot.filter(|h| matches!(h, Part::Start | Part::App(_)));
        // the magnification starts over an icon and stays until the mouse leaves the dock
        let wave = at.is_some() && (icon.is_some() || self.magnifying.get());
        self.magnifying.set(wave);
        let x = at.filter(|_| wave).map(|(x, _)| x);
        let zoom = |r: &Rect| x.map_or(1.0, |x| look.sizes.magnified(x - r.x - r.w / 2.0));
        for (r, app) in l.places.apps.iter().zip(&l.apps) {
            app.set_scale(zoom(r))?;
        }
        if let (Some(r), Some(start)) = (&l.places.start, &l.start) {
            start.set_scale(zoom(r))?;
        }
        let lit = icon.filter(|_| look.settings.hover_effect != 0);
        let lit = lit.and_then(|h| place_of(&l.places, h));
        if let Some(r) = lit {
            l.highlight.place(r.x, r.y)?;
        }
        let opacity = if lit.is_some() { 1.0 } else { 0.0 };
        l.highlight.visual()?.SetOpacity(opacity)?;
        if changed {
            self.draw_tray()?;
            self.draw_clock()?;
        }
        Ok(())
    }

    /// Apps learn when the mouse is over their tray icon.
    fn tell_tray(&self, old: Option<Part>, new: Option<Part>) {
        self.tip.hide();
        if let Some(Part::Tray(i)) = old
            && let Some((icon, _)) = self.tray_icon(i)
        {
            icon.mouse(MouseEvent::Leave, cursor());
        }
        if let Some(Part::Tray(i)) = new
            && let Some((icon, place)) = self.tray_icon(i)
        {
            icon.mouse(MouseEvent::Enter, cursor());
            let mut at = self.above(0.0);
            at.x = (place.left + place.right) / 2;
            self.tip.show(&icon.title, at);
        }
    }

    fn release(&self, button: Button, x: f32, y: f32) -> Result<()> {
        let part = self.under(x, y);
        if let Some(Part::Tray(i)) = part {
            if let (Some(t), Some((icon, place))) = (self.tray(), self.tray_icon(i)) {
                self.tip.hide();
                // the app needs the foreground to show (and close) its menu
                self.window.activate();
                t.clicks.up(&t.tray, &icon, button, place);
            }
            return Ok(());
        }
        match button {
            Button::Left => part.map_or(Ok(()), |p| self.click(p)),
            Button::Right => self.open_menu(part, x),
            Button::Middle => Ok(()),
        }
    }

    /// The point of the screen above the dock, over `x` in it.
    fn above(&self, x: f32) -> POINT {
        let (b, scale) = (self.window.bounds(), self.window.scale());
        POINT {
            x: b.left + (x * scale) as i32,
            y: b.top - (8.0 * scale) as i32,
        }
    }

    fn click(&self, part: Part) -> Result<()> {
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let Some(r) = place_of(&l.places, part) else {
            return Ok(());
        };
        match part {
            Part::Arrow => self.tray().map_or(Ok(()), |t| {
                let size = self.look().sizes.tray_icon;
                let at = self.above(r.x + r.w / 2.0);
                t.overflow.toggle(self.items().hidden.clone(), size, at)
            }),
            Part::Start => self.search.toggle(self.above(r.x + r.w / 2.0)),
            // the prototype starts nothing, it only shows the hop of a starting app
            Part::App(i) if self.window.ui().speed() > 0.0 => {
                let hop = ((r.w - self.look().sizes.icon) / 2.0).max(3.0) * self.window.scale();
                let at = l.apps[i].pixel_place(r.x, r.y);
                // HeMiDock has its own speeds for the hop
                let speed = match self.look().settings.animation_speed {
                    0 => 1.6,
                    1 => 1.2,
                    _ => 1.0,
                };
                motion::bounce(&l.apps[i].visual()?, at, hop, speed)
            }
            _ => Ok(()),
        }
    }

    fn open_menu(&self, part: Option<Part>, x: f32) -> Result<()> {
        let mut items = vec![];
        if let Some(Part::App(i)) = part {
            items.push(MenuItem::new('\u{E8A7}', &self.look().names[i], || {}));
            items.push(MenuItem::line());
        }
        items.push(MenuItem::new('\u{E7E8}', "Ukončit prototyp", quit));
        self.menu.open(items, self.above(x))
    }

    fn handle(&self, e: Event) -> Result<()> {
        match e {
            Event::Move(x, y) => self.point(Some((x, y))),
            Event::Leave => self.point(None),
            Event::Down(b, x, y) => {
                if let Some(Part::Tray(i)) = self.under(x, y)
                    && let (Some(t), Some((icon, _))) = (self.tray(), self.tray_icon(i))
                {
                    t.clicks.down(&icon, b);
                }
                Ok(())
            }
            Event::Up(b, x, y) => self.release(b, x, y),
            Event::Wake => self.update_tray(),
            Event::Timer(TICK) => {
                // a copy: Windows can end the session in the middle of the check
                let taskbar = self.taskbar.borrow().clone();
                if let Some(t) = taskbar {
                    t.check();
                }
                if self.tray().is_some_and(|t| t.tray.forget_dead()) {
                    self.update_tray()?;
                }
                if !self.look().tick() {
                    return Ok(());
                }
                // another width of the clock moves everything
                let items = self.items();
                let (tray, arrow) = (items.pinned.len(), !items.hidden.is_empty());
                let gfx = self.window.ui().gfx();
                let width = self.look().places(gfx, tray, arrow).width;
                if self.layers().is_some_and(|l| l.places.width == width) {
                    self.draw_clock()
                } else {
                    self.build()
                }
            }
            Event::Scale => {
                let (_, scale) = monitor_work_area(self.monitor);
                let new = Look::new(self.look().settings.clone(), &self.pins, scale);
                *self.look.borrow_mut() = Rc::new(new);
                self.read_tray(scale);
                self.build()
            }
            Event::Theme | Event::Screens => self.build(),
            Event::Explorer => {
                self.bar.forget();
                self.build()
            }
            // at once: Windows would remember the taskbar as hidden
            Event::EndSession => {
                let taskbar = self.taskbar.take();
                drop(taskbar);
                Ok(())
            }
            Event::Close => {
                quit();
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

impl Handler for Dock {
    fn event(&self, e: Event) {
        if let Err(err) = self.handle(e) {
            eprintln!("{e:?}: {err}");
        }
    }
}
