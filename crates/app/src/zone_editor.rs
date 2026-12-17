//! A window for an own zone layout: its name and a picture of the screen in its
//! proportions. A click divides a zone at the mouse into columns or rows as chosen above it (the right button the other
//! way); a line under the mouse shows where. The lines between zones are dragged to set their sizes (by 1 %, the share
//! is shown while dragging). Back undoes, Start again begins with the whole screen; OK or Enter confirms.

use crate::control::on_accent;
use logic::text::t;
use logic::zone_edit;
use logic::zones::Zone;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use ui::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_A, VK_ESCAPE, VK_RETURN};
use windows::core::Result;

const TITLE: Style = Style::new(Font::Semibold, 18.0, Align::Start);
const LABEL: Style = Style::new(Font::Text, 14.0, Align::Start);
const HINT: Style = Style::new(Font::Text, 12.5, Align::Start);
const BUTTON: Style = Style::new(Font::Text, 14.0, Align::Middle);
const ZONE: Style = Style::new(Font::Text, 14.0, Align::Middle);
const SHARE: Style = Style::new(Font::Text, 12.0, Align::Start);
/// The width of the picture of the screen.
const W: f32 = 560.0;
const MARGIN: f32 = 24.0;
/// Points from a line where it is taken.
const GRAB: f64 = 6.0;
/// The top of the picture of the screen.
const CANVAS_TOP: f32 = 200.0;

/// Gets the name and the stored zones when confirmed.
type Answer = Box<dyn FnOnce(String, String)>;

/// A dragged line (its place and whether it is upright) with the zones from before.
type Dragged = ((f64, bool), Vec<Zone>);

/// The buttons of the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Spot {
    Ok,
    Cancel,
    Back,
    Again,
    Columns,
    Rows,
}

const SPOTS: [Spot; 6] = [
    Spot::Ok,
    Spot::Cancel,
    Spot::Back,
    Spot::Again,
    Spot::Columns,
    Spot::Rows,
];

pub struct ZoneEditor {
    window: Rc<Window>,
    layer: RefCell<Option<Layer>>,
    field: RefCell<TextField>,
    title: RefCell<String>,
    answer: RefCell<Option<Answer>>,
    zones: RefCell<Vec<Zone>>,
    undo: RefCell<Vec<Vec<Zone>>>,
    /// A click divides into columns (else rows).
    columns: Cell<bool>,
    /// The height of the picture of the screen.
    height: Cell<f32>,
    /// The line being dragged, with the zones from before, and where it is now.
    dragging: RefCell<Option<Dragged>>,
    share: Cell<Option<f64>>,
    /// The mouse over the picture, for the line of the next division.
    mouse: Cell<Option<(f32, f32)>>,
    hot: Cell<Option<Spot>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<Spot>,
}

impl ZoneEditor {
    pub fn new(ui: &Rc<Ui>) -> Result<Rc<ZoneEditor>> {
        let window = Window::new(ui, logic::brand::NAME, WindowKind::Dialog)?;
        let me = Rc::new(ZoneEditor {
            window,
            layer: RefCell::default(),
            field: RefCell::default(),
            title: RefCell::default(),
            answer: RefCell::default(),
            zones: RefCell::default(),
            undo: RefCell::default(),
            columns: Cell::new(true),
            height: Cell::new(315.0),
            dragging: RefCell::default(),
            share: Cell::default(),
            mouse: Cell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
        });
        let weak: Weak<dyn Handler> = Rc::downgrade(&me) as Weak<ZoneEditor>;
        me.window.set_handler(weak);
        Ok(me)
    }

    /// Asks for a layout: `title` of the window, its `name` and stored `zones` (empty: the whole screen).
    pub fn ask(
        &self,
        title: &str,
        name: &str,
        zones: &str,
        answer: impl FnOnce(String, String) + 'static,
    ) -> Result<()> {
        // the picture in the proportions of the main monitor
        let (work, scale) = monitor_work_area(None);
        let ratio = f64::from(work.bottom - work.top) / f64::from((work.right - work.left).max(1));
        self.height
            .set((f64::from(W) * ratio.clamp(0.3, 1.2)).round() as f32);
        self.start(title, name, zones);
        *self.answer.borrow_mut() = Some(Box::new(answer));
        self.window.set_title(title);
        // with the frame of the window
        let (cw, ch) = self.size();
        let (w, h) = (((cw + 16.0) * scale) as i32, ((ch + 39.0) * scale) as i32);
        let left = work.left + (work.right - work.left - w) / 2;
        let top = work.top + ((work.bottom - work.top - h) / 2).max(0);
        self.window.place(RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        });
        self.window.show();
        self.resize()
    }

    fn start(&self, title: &str, name: &str, zones: &str) {
        *self.title.borrow_mut() = title.to_string();
        let mut list = logic::zones::parse(zones);
        if list.is_empty() {
            list = zone_edit::whole();
        }
        *self.zones.borrow_mut() = list;
        self.undo.borrow_mut().clear();
        self.columns.set(true);
        *self.dragging.borrow_mut() = None;
        self.share.set(None);
        self.mouse.set(None);
        let mut field = self.field.borrow_mut();
        field.clear();
        field.insert(name);
        let all = Mods {
            ctrl: true,
            ..Mods::default()
        };
        field.key(self.window.hwnd(), VK_A, all);
    }

    /// The size of the content.
    fn size(&self) -> (f32, f32) {
        let bottom = CANVAS_TOP + self.height.get() + 10.0 + 32.0;
        (W + 2.0 * MARGIN, bottom + 24.0 + 32.0 + MARGIN)
    }

    fn canvas(&self) -> Rect {
        Rect::new(MARGIN, CANVAS_TOP, W, self.height.get())
    }

    fn name_field() -> Rect {
        Rect::new(MARGIN, 82.0, 300.0, 32.0)
    }

    /// Where the buttons are, for this width and height.
    fn spot_rect(&self, gfx: &Gfx, spot: Spot) -> Rect {
        let (w, h) = self.size();
        let below = CANVAS_TOP + self.height.get() + 10.0;
        let wide = |text: &'static str| gfx.measure(t(text), BUTTON) + 32.0;
        let radio = |text: &'static str| 28.0 + gfx.measure(t(text), LABEL);
        let divide = MARGIN + gfx.measure(t("Divide into:"), LABEL) + 12.0;
        let y = h - MARGIN - 32.0;
        match spot {
            Spot::Cancel => Rect::new(w - MARGIN - 90.0, y, 90.0, 32.0),
            Spot::Ok => Rect::new(w - MARGIN - 90.0 - 8.0 - 90.0, y, 90.0, 32.0),
            Spot::Back => Rect::new(MARGIN, below, wide("Back"), 32.0),
            Spot::Again => Rect::new(
                MARGIN + wide("Back") + 6.0,
                below,
                wide("Start again"),
                32.0,
            ),
            Spot::Columns => Rect::new(divide, 164.0, radio("Columns"), 24.0),
            Spot::Rows => Rect::new(divide + radio("Columns") + 12.0, 164.0, radio("Rows"), 24.0),
        }
    }

    fn done(&self, confirmed: bool) {
        let name = self.field.borrow().text().trim().to_string();
        let zones = zone_edit::store(&self.zones.borrow());
        self.window.release_capture();
        self.window.hide();
        if let Some(answer) = self.answer.take()
            && confirmed
        {
            answer(name, zones);
        }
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

    fn redraw(&self) -> Result<()> {
        let layer = self.layer.borrow();
        let Some(layer) = layer.as_ref() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let c = ui.palette();
        let (w, h) = self.window.client_size();
        self.fade.set_speed(ui.speed());
        self.fade.follow(self.hot.get());
        layer.draw(ui, |p| self.paint(p, w, h, &c))?;
        // the highlight still changing: drawn again in a moment
        if self.fade.running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        Ok(())
    }

    fn paint(&self, p: &Painter, w: f32, h: f32, c: &Palette) {
        p.fill(
            Rect::new(0.0, 0.0, w, h),
            0.0,
            crate::settings::window::back(c),
        );
        let inner = w - 2.0 * MARGIN;
        p.text(
            &self.title.borrow(),
            Rect::new(MARGIN, 18.0, inner, 28.0),
            TITLE,
            c.text,
        );
        p.text(
            t("Name"),
            Rect::new(MARGIN, 58.0, inner, 20.0),
            LABEL,
            c.text,
        );
        let field = Self::name_field();
        p.fill(field, CONTROL_RADIUS, c.control);
        p.outline(field, CONTROL_RADIUS, c.control_stroke);
        // as in Windows: only while the field has the keyboard
        if self.window.active() {
            ui::field_line(p, field, c);
        }
        let text = Rect::new(field.x + 11.0, field.y, field.w - 22.0, field.h);
        p.clip(text, |p| self.field.borrow().paint(p, text, "", c));
        let hint = t(
            "A click divides a zone (the right button the other way). Drag the lines between zones to set their size.",
        );
        p.text_wrapped(hint, Rect::new(MARGIN, 124.0, inner, 36.0), HINT, c.text);
        p.text(
            t("Divide into:"),
            Rect::new(MARGIN, 164.0, inner, 24.0),
            Style::new(Font::Text, 14.0, Align::Start),
            c.text,
        );
        let gfx = p.gfx;
        for (spot, on) in [
            (Spot::Columns, self.columns.get()),
            (Spot::Rows, !self.columns.get()),
        ] {
            let r = self.spot_rect(gfx, spot);
            let dot = Rect::new(r.x, r.y + 2.0, 20.0, 20.0);
            if on {
                p.fill(dot, 10.0, c.accent);
                let inner = Rect::new(dot.x + 5.0, dot.y + 5.0, 10.0, 10.0);
                p.fill(inner, 5.0, on_accent(c));
            } else {
                p.fill(dot, 10.0, c.control);
                p.outline(dot, 10.0, c.text2);
            }
            let name = if spot == Spot::Columns {
                "Columns"
            } else {
                "Rows"
            };
            let label = Rect::new(r.x + 28.0, r.y, r.w - 28.0, r.h);
            p.text(t(name), label, LABEL, c.text);
        }
        self.paint_canvas(p, c);
        for (spot, name) in [(Spot::Back, "Back"), (Spot::Again, "Start again")] {
            let r = self.spot_rect(gfx, spot);
            p.fill(r, CONTROL_RADIUS, c.control);
            p.outline(r, CONTROL_RADIUS, c.control_stroke);
            self.fade.hover().fill(p, spot, r, CONTROL_RADIUS, c.hover);
            p.text(t(name), r, BUTTON, c.text);
        }
        let ok = self.spot_rect(gfx, Spot::Ok);
        p.fill(ok, CONTROL_RADIUS, c.accent);
        self.fade
            .hover()
            .fill(p, Spot::Ok, ok, CONTROL_RADIUS, c.hover);
        p.text(t("OK"), ok, BUTTON, on_accent(c));
        let cancel = self.spot_rect(gfx, Spot::Cancel);
        p.fill(cancel, CONTROL_RADIUS, c.control);
        p.outline(cancel, CONTROL_RADIUS, c.control_stroke);
        self.fade
            .hover()
            .fill(p, Spot::Cancel, cancel, CONTROL_RADIUS, c.hover);
        p.text(t("Cancel"), cancel, BUTTON, c.text);
    }

    /// The zones with their numbers and sizes, the line of the next division and the share of a dragged line.
    fn paint_canvas(&self, p: &Painter, c: &Palette) {
        let area = self.canvas();
        let (cw, ch) = (area.w, area.h);
        let zones = self.zones.borrow();
        for (i, z) in zones.iter().enumerate() {
            let r = Rect::new(
                area.x + z.x as f32 * cw + 2.0,
                area.y + z.y as f32 * ch + 2.0,
                (z.w as f32 * cw - 4.0).max(0.0),
                (z.h as f32 * ch - 4.0).max(0.0),
            );
            p.fill(r, ITEM_RADIUS, c.control);
            p.outline(r, ITEM_RADIUS, c.accent);
            let inside = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
            p.outline(inside, ITEM_RADIUS - 1.0, c.accent);
            let middle = r.y + r.h / 2.0;
            let number = Rect::new(r.x, middle - 20.0, r.w, 20.0);
            p.text(&(i + 1).to_string(), number, ZONE, c.text);
            let size = format!("{} × {} %", (z.w * 100.0).round(), (z.h * 100.0).round());
            p.text(&size, Rect::new(r.x, middle, r.w, 20.0), ZONE, c.text);
        }
        if let Some(to) = self.share.get()
            && let Some(((_, upright), _)) = &*self.dragging.borrow()
        {
            let to = to as f32;
            let (x, y) = if *upright {
                ((to * cw + 6.0).min(cw - 44.0), 6.0)
            } else {
                (6.0, (to * ch + 4.0).min(ch - 20.0))
            };
            let r = Rect::new(area.x + x, area.y + y, 60.0, 18.0);
            p.text(&format!("{} %", (to * 100.0).round()), r, SHARE, c.text);
            return;
        }
        // the line where a click divides
        let Some((mx, my)) = self.mouse.get() else {
            return;
        };
        let (x, y) = (f64::from(mx / cw), f64::from(my / ch));
        let Some(i) = zone_edit::zone_at(&zones, x, y) else {
            return;
        };
        let z = zones[i];
        let guide = if self.columns.get() {
            let at = zone_edit::snap(x) as f32;
            Rect::new(at * cw - 1.0, z.y as f32 * ch, 2.0, z.h as f32 * ch)
        } else {
            let at = zone_edit::snap(y) as f32;
            Rect::new(z.x as f32 * cw, at * ch - 1.0, z.w as f32 * cw, 2.0)
        };
        let guide = Rect::new(guide.x + area.x, guide.y + area.y, guide.w, guide.h);
        p.fill(guide, 0.0, c.accent);
    }

    /// A picture of the editor, to look at without the window.
    #[cfg(test)]
    pub fn picture(&self, title: &str, name: &str, zones: &str, c: &Palette) -> Result<Pixels> {
        self.height.set(315.0);
        self.start(title, name, zones);
        self.mouse.set(Some((400.0, 100.0)));
        let (w, h) = self.size();
        let gfx = self.window.ui().gfx();
        gfx.off_screen(w, h, 1.0, crate::settings::window::back(c), |p| {
            self.paint(p, w, h, c)
        })
    }

    /// A point of the window in the picture of the screen.
    fn in_canvas(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let area = self.canvas();
        area.contains(x, y).then_some((x - area.x, y - area.y))
    }

    fn press(&self, x: f32, y: f32, right: bool) -> Result<()> {
        let Some((px, py)) = self.in_canvas(x, y) else {
            return Ok(());
        };
        let (cw, ch) = (f64::from(W), f64::from(self.height.get()));
        let zones = self.zones.borrow().clone();
        if !right
            && let Some(line) =
                zone_edit::line_at(&zones, f64::from(px), f64::from(py), cw, ch, GRAB)
        {
            self.undo.borrow_mut().push(zones.clone());
            *self.dragging.borrow_mut() = Some((line, zones));
            self.mouse.set(None);
            self.window.capture();
            return Ok(());
        }
        let upright = self.columns.get() != right;
        let (x, y) = (f64::from(px) / cw, f64::from(py) / ch);
        if let Some(split) = zone_edit::split(&zones, x, y, upright) {
            self.undo.borrow_mut().push(zones);
            *self.zones.borrow_mut() = split;
            self.redraw()?;
        }
        Ok(())
    }

    fn mouse_move(&self, x: f32, y: f32) -> Result<()> {
        let area = self.canvas();
        let (cw, ch) = (f64::from(W), f64::from(self.height.get()));
        if let Some((line, before)) = &*self.dragging.borrow() {
            let to = if line.1 {
                f64::from(x - area.x) / cw
            } else {
                f64::from(y - area.y) / ch
            };
            let (zones, at) = zone_edit::drag(before, *line, to);
            *self.zones.borrow_mut() = zones;
            self.share.set(Some(at));
        } else if let Some((px, py)) = self.in_canvas(x, y) {
            let zones = self.zones.borrow();
            match zone_edit::line_at(&zones, f64::from(px), f64::from(py), cw, ch, GRAB) {
                Some((_, true)) => self.window.set_cursor(Cursor::SizeWestEast),
                Some((_, false)) => self.window.set_cursor(Cursor::SizeNorthSouth),
                None => self.window.set_cursor(Cursor::Cross),
            }
            let over_line = zone_edit::line_at(&zones, f64::from(px), f64::from(py), cw, ch, GRAB);
            self.mouse.set(over_line.is_none().then_some((px, py)));
        } else {
            self.window.set_cursor(Cursor::Arrow);
            self.mouse.set(None);
        }
        let gfx = self.window.ui().gfx();
        let hot = SPOTS
            .into_iter()
            .find(|&s| self.spot_rect(gfx, s).contains(x, y));
        self.hot.set(hot);
        self.redraw()
    }

    fn release(&self, x: f32, y: f32) -> Result<()> {
        if self.dragging.borrow_mut().take().is_some() {
            self.share.set(None);
            self.window.release_capture();
            return self.redraw();
        }
        let gfx = self.window.ui().gfx();
        let spot = SPOTS
            .into_iter()
            .find(|&s| self.spot_rect(gfx, s).contains(x, y));
        match spot {
            Some(Spot::Ok) => self.done(true),
            Some(Spot::Cancel) => self.done(false),
            Some(Spot::Back) => {
                if let Some(zones) = self.undo.borrow_mut().pop() {
                    *self.zones.borrow_mut() = zones;
                }
            }
            Some(Spot::Again) => {
                let zones = self.zones.replace(zone_edit::whole());
                self.undo.borrow_mut().push(zones);
            }
            Some(Spot::Columns) => self.columns.set(true),
            Some(Spot::Rows) => self.columns.set(false),
            None => {
                if Self::name_field().contains(x, y) {
                    let gfx = self.window.ui().gfx();
                    let at = x - Self::name_field().x - 11.0;
                    self.field.borrow_mut().click(gfx, at, false);
                }
            }
        }
        self.redraw()
    }

    fn handle(&self, e: Event) -> Result<()> {
        match e {
            Event::Timer(FADE_TIMER) | Event::Active(_) => self.redraw()?,
            Event::Size | Event::Scale | Event::Theme => self.resize()?,
            Event::Close => self.done(false),
            Event::Key(VK_RETURN, _) => self.done(true),
            Event::Key(VK_ESCAPE, _) => self.done(false),
            Event::Key(key, mods) => {
                if self.field.borrow_mut().key(self.window.hwnd(), key, mods) {
                    self.redraw()?;
                }
            }
            Event::Char(ch) => {
                self.field.borrow_mut().insert(ch.encode_utf8(&mut [0; 4]));
                self.redraw()?;
            }
            Event::Down(Button::Left, x, y) => self.press(x, y, false)?,
            Event::Down(Button::Right, x, y) => self.press(x, y, true)?,
            Event::Move(x, y) => self.mouse_move(x, y)?,
            Event::Leave => {
                if self.dragging.borrow().is_none() {
                    self.mouse.set(None);
                    self.hot.set(None);
                    self.redraw()?;
                }
            }
            Event::Up(Button::Left, x, y) => self.release(x, y)?,
            _ => {}
        }
        Ok(())
    }
}

impl Handler for ZoneEditor {
    fn event(&self, e: Event) {
        if let Err(err) = self.handle(e) {
            crate::diag::error("zone editor", &err.to_string());
        }
    }
}

/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 1;
