//! Quick search in the middle of the screen (like Spotlight on a Mac), opened by its shortcut (Alt+Space by default). It
//! searches the same as Start; Enter opens the chosen result (the arrows move it), Esc clears the text or closes it.

use crate::quick_row;
use crate::start::Start;
use crate::start::model::{Row, What};
use logic::text::t;
use shell::programs;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use ui::*;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::core::Result;
use windows_numerics::Vector2;

const WIDTH: f32 = 680.0;
/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 1;
const FIELD: f32 = 56.0;
const MOST: f32 = 440.0;
const ROW: f32 = 44.0;
const GROUP: f32 = 30.0;
const NOTE: f32 = 36.0;
const ICON: f32 = 28.0;

const NAME: Style = Style::new(Font::Text, 14.0, Align::Start);
const SUB: Style = Style::new(Font::Text, 12.0, Align::Start);
/// The head of a group, as the heads of the calendar.
const GROUP_STYLE: Style = Style::new(Font::Semibold, 12.5, Align::Start);

fn row_height(r: &Row) -> f32 {
    match r {
        Row::Item(_) => ROW,
        Row::Heading(_) | Row::Letter(_) => GROUP,
        Row::Note(_) | Row::Small(_) => NOTE,
        // only on the home page of Start
        Row::Tiles(..) => 0.0,
    }
}

/// The chosen row (SubtleFillColorSecondary).
fn chosen(c: &Palette) -> Color {
    if c.light {
        Color(0x0900_0000)
    } else {
        Color(0x0FFF_FFFF)
    }
}

/// The work area of the monitor of the active window, in pixels.
fn active_work_area() -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: plain calls with a local struct.
    unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info.rcWork
}

pub struct Spotlight {
    window: Rc<Window>,
    start: Rc<Start>,
    field: RefCell<TextField>,
    back: RefCell<Option<Layer>>,
    caret: RefCell<Option<Layer>>,
    rows: RefCell<Vec<Row>>,
    selected: Cell<usize>,
    scroll: Cell<f32>,
    hot: Cell<Option<usize>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<usize>,
    /// A slider of a control being dragged (its row), or a press on a control that is no click.
    quick_drag: Cell<Option<usize>>,
    quick_pressed: Cell<bool>,
}

impl Spotlight {
    pub fn new(ui: &Rc<Ui>, start: Rc<Start>) -> Result<Rc<Spotlight>> {
        let spotlight = Rc::new(Spotlight {
            window: Window::new(ui, "Quick search", WindowKind::Popup)?,
            start,
            field: RefCell::new(TextField::big()),
            back: RefCell::default(),
            caret: RefCell::default(),
            rows: RefCell::default(),
            selected: Cell::default(),
            scroll: Cell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
            quick_drag: Cell::default(),
            quick_pressed: Cell::default(),
        });
        let weak: Weak<Spotlight> = Rc::downgrade(&spotlight);
        spotlight.window.set_handler(weak.clone());
        // the files of the index come later: the results again, the chosen one kept
        spotlight.start.set_on_files(move || {
            if let Some(s) = weak.upgrade()
                && s.window.visible()
            {
                let chosen = s.selected.get();
                s.search();
                s.selected.set(chosen);
                if let Err(e) = s.replace() {
                    crate::diag::error("quick search", &e.to_string());
                }
            }
        });
        Ok(spotlight)
    }

    /// Opens it on the monitor of the active window, empty, or closes it.
    pub fn toggle(&self) -> Result<()> {
        if self.window.visible() {
            self.window.hide();
            return Ok(());
        }
        let work = active_work_area();
        self.field.borrow_mut().clear();
        self.hot.set(None);
        self.fade.set_speed(self.window.ui().speed());
        self.fade.reset(None);
        self.search();
        let at = POINT {
            x: (work.left + work.right) / 2,
            y: work.top + (work.bottom - work.top) / 4,
        };
        self.place(at)?;
        let ui = self.window.ui();
        let from = Vector2 {
            X: 0.0,
            Y: -10.0 * self.window.scale(),
        };
        self.window
            .show_coming((from.X, from.Y), 190.0 * ui.speed(), false);
        self.window.activate();
        Ok(())
    }

    /// A picture of the results without showing the window, for comparing.
    #[cfg(test)]
    pub fn picture(&self, query: &str, c: &Palette, back: Color) -> Result<Pixels> {
        self.field.borrow_mut().clear();
        self.field.borrow_mut().insert(query);
        self.search();
        self.selected.set(1);
        let gfx = self.window.ui().gfx();
        gfx.off_screen(WIDTH, self.height(), 1.5, back, |p| self.paint(p, 42, c))
    }

    fn list_height(&self) -> f32 {
        let total: f32 = self.rows.borrow().iter().map(row_height).sum();
        if total > 0.0 {
            // the card (6 inside it) and the margin under it, as the calendar
            total.min(MOST) + 24.0
        } else {
            0.0
        }
    }

    fn height(&self) -> f32 {
        let list = self.list_height();
        FIELD + list
    }

    /// `at`: the middle of its top edge.
    fn place(&self, at: POINT) -> Result<()> {
        let (_, scale) = monitor_work_area(Some(at));
        let height = self.height();
        let (w, h) = (
            (WIDTH * scale).round() as i32,
            (height * scale).round() as i32,
        );
        let left = at.x - w / 2;
        self.window.place(RECT {
            left,
            top: at.y,
            right: left + w,
            bottom: at.y + h,
        });
        let ui = self.window.ui();
        self.window.clear()?;
        let back = Layer::new(ui, WIDTH, height, scale)?;
        let caret = Layer::new(ui, 1.0, 26.0, scale)?;
        self.window.add(&back.visual()?)?;
        self.window.add(&caret.visual()?)?;
        *self.back.borrow_mut() = Some(back);
        *self.caret.borrow_mut() = Some(caret);
        self.redraw()
    }

    /// The window grows and shrinks with the results; its top stays.
    fn replace(&self) -> Result<()> {
        let b = self.window.bounds();
        self.place(POINT {
            x: (b.left + b.right) / 2,
            y: b.top,
        })
    }

    fn search(&self) {
        let query = self.field.borrow().text().trim().to_string();
        let rows = if query.is_empty() {
            vec![]
        } else {
            self.start.search(&query)
        };
        *self.rows.borrow_mut() = rows;
        self.selected.set(0);
        self.scroll.set(0.0);
    }

    fn items(&self) -> Vec<usize> {
        let rows = self.rows.borrow();
        (0..rows.len())
            .filter(|&i| matches!(rows[i], Row::Item(_)))
            .collect()
    }

    fn text_rect() -> Rect {
        Rect::new(52.0, 0.0, WIDTH - 76.0, FIELD)
    }

    /// The field around the text, as the search of Start (the user, 2026-12-17: the same look, with the line).
    fn field_rect() -> Rect {
        Rect::new(12.0, 10.0, WIDTH - 24.0, FIELD - 20.0)
    }

    /// The results on a card under the field (the user, 2026-12-17: the look of the calendar everywhere).
    fn card_rect(&self) -> Rect {
        Rect::new(12.0, FIELD, WIDTH - 24.0, self.list_height() - 12.0)
    }

    fn list_rect(&self) -> Rect {
        self.card_rect().inset(6.0)
    }

    fn redraw(&self) -> Result<()> {
        let back = self.back.borrow();
        let Some(back) = back.as_ref() else {
            return Ok(());
        };
        let ui = self.window.ui();
        let c = ui.palette();
        let px = (ICON * self.window.scale()).round() as u32;
        self.fade.follow(self.hot.get());
        back.draw(ui, |p| self.paint(p, px, &c))?;
        // the highlight still changing: drawn again in a moment
        if self.fade.running() {
            self.window.timer(FADE_TIMER, ui::fade::FRAME_MS);
        } else {
            self.window.stop_timer(FADE_TIMER);
        }
        if let Some(caret) = self.caret.borrow().as_ref() {
            caret.draw(ui, |p| p.fill(Rect::new(0.0, 0.0, 1.0, 26.0), 0.0, c.text))?;
            let text = Self::text_rect();
            let x = text.x + self.field.borrow().caret_x(ui.gfx()).min(text.w);
            let y = (FIELD - 26.0) / 2.0;
            caret.place(x, y)?;
            self.window.caret(x, y);
            motion::blink(&caret.visual()?)?;
        }
        Ok(())
    }

    fn paint(&self, p: &Painter, px: u32, c: &Palette) {
        let field = Self::field_rect();
        p.fill(field, CONTROL_RADIUS, c.control);
        p.outline(field, CONTROL_RADIUS, c.control_stroke);
        // as in Windows: only while the field has the keyboard
        if self.window.active() {
            field_line(p, field, c);
        }
        p.glyph('\u{E721}', Rect::new(24.0, 0.0, 18.0, FIELD), 16.0, c.text2);
        self.field
            .borrow()
            .paint(p, Self::text_rect(), t("Search"), c);
        if self.list_height() <= 0.0 {
            return;
        }
        let card = self.card_rect();
        p.fill(card, CARD_RADIUS, card_fill(c));
        p.outline(card, CARD_RADIUS, card_stroke(c));
        let list = self.list_rect();
        let rows = self.rows.borrow();
        let chosen_row = self.items().get(self.selected.get()).copied();
        p.clip(list, |p| {
            let mut y = list.y - self.scroll.get();
            for (i, row) in rows.iter().enumerate() {
                let h = row_height(row);
                let r = Rect::new(list.x, y, list.w, h);
                y += h;
                if r.y + r.h < list.y || r.y > list.y + list.h {
                    continue;
                }
                match row {
                    Row::Heading(text) | Row::Letter(text) => p.text(
                        text,
                        Rect::new(r.x + 8.0, r.y + 6.0, r.w - 8.0, r.h - 8.0),
                        GROUP_STYLE,
                        c.text,
                    ),
                    Row::Note(text) | Row::Small(text) => p.text(
                        text,
                        Rect::new(r.x + 8.0, r.y, r.w - 8.0, r.h),
                        NAME,
                        c.text2,
                    ),
                    Row::Tiles(..) => {}
                    Row::Item(item) => {
                        if chosen_row == Some(i) {
                            p.fill(r, CONTROL_RADIUS, chosen(c));
                        }
                        self.fade.hover().fill(p, i, r, CONTROL_RADIUS, c.hover);
                        let icon = Rect::new(r.x + 10.0, r.y + (r.h - ICON) / 2.0, ICON, ICON);
                        match item.what.sign() {
                            Some(sign) => p.glyph(sign, icon, 20.0, c.text),
                            None => match self.start.icon_of(item.icon_key(), px) {
                                Some(pixels) => p.picture(&pixels, icon),
                                None => p.glyph(item.what.fallback(), icon, 20.0, c.text),
                            },
                        }
                        let mut text = Rect::new(icon.x + ICON + 12.0, r.y, r.w - ICON - 40.0, r.h);
                        // a control: its slider, switch or choice right of the name
                        if let What::Control(_, widget) = &item.what {
                            let need = p.gfx.measure(&item.name, NAME);
                            let (area, name_w) = quick_row::place(widget, r, text.x, need);
                            if let Some(area) = area {
                                text.w = name_w;
                                quick_row::paint(p, widget, area, c);
                            }
                        }
                        match (&item.what, &item.sub) {
                            // a control says what Enter does, or that it is not on this PC
                            (What::Control(..), Some(sub)) => {
                                let mid = r.y + r.h / 2.0;
                                let name = Rect::new(text.x, mid - 19.0, text.w, 19.0);
                                p.text(&item.name, name, NAME, c.text);
                                let line = Rect::new(text.x, mid + 1.0, text.w, 16.0);
                                p.text(sub, line, SUB, c.text2);
                            }
                            _ => p.text(&item.name, text, NAME, c.text),
                        }
                    }
                }
            }
        });
    }

    /// The place of the slider or choice of the control in a row, and the control.
    fn control_at(&self, i: usize) -> Option<(Rect, String, quick_row::Widget)> {
        let list = self.list_rect();
        let rows = self.rows.borrow();
        let Some(Row::Item(item)) = rows.get(i) else {
            return None;
        };
        let What::Control(_, widget) = &item.what else {
            return None;
        };
        let top = list.y - self.scroll.get() + rows[..i].iter().map(row_height).sum::<f32>();
        let r = Rect::new(list.x, top, list.w, row_height(&rows[i]));
        let text_x = r.x + 10.0 + ICON + 12.0;
        let need = self.window.ui().gfx().measure(&item.name, NAME);
        let (area, _) = quick_row::place(widget, r, text_x, need);
        Some((area?, item.key.clone(), widget.clone()))
    }

    /// A press on a row: true when it landed on a slider or a choice (no click then); the row and Start show it.
    fn press_control(&self, i: usize, x: f32, y: f32, dragging: bool) -> bool {
        let Some((area, id, widget)) = self.control_at(i) else {
            return false;
        };
        let y = if dragging { area.y + area.h / 2.0 } else { y };
        let Some(hit) = quick_row::hit(&widget, area, x, y) else {
            return false;
        };
        if matches!(hit, quick_row::Hit::Slider(_)) && !dragging {
            self.quick_drag.set(Some(i));
            self.window.capture();
        }
        self.show_control(i, hit);
        self.start.set_control(&id, hit, false);
        true
    }

    fn show_control(&self, i: usize, hit: quick_row::Hit) {
        if let Some(Row::Item(item)) = self.rows.borrow_mut().get_mut(i)
            && let What::Control(_, widget) = &mut item.what
        {
            quick_row::apply(widget, hit);
        }
    }

    /// The slider let go: its last value, also for the brightness.
    fn release_control(&self) {
        let Some(i) = self.quick_drag.take() else {
            return;
        };
        self.window.release_capture();
        if let Some((_, id, quick_row::Widget::Slider(level))) = self.control_at(i) {
            self.start
                .set_control(&id, quick_row::Hit::Slider(level), true);
        }
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let list = self.list_rect();
        if !list.contains(x, y) {
            return None;
        }
        let mut top = list.y - self.scroll.get();
        for (i, row) in self.rows.borrow().iter().enumerate() {
            let h = row_height(row);
            if y >= top && y < top + h {
                return matches!(row, Row::Item(_)).then_some(i);
            }
            top += h;
        }
        None
    }

    /// `admin`: Ctrl+Shift, as administrator.
    fn run(&self, i: usize, admin: bool) {
        let item = match self.rows.borrow().get(i) {
            Some(Row::Item(item)) => item.clone(),
            _ => return,
        };
        self.window.hide();
        match item.what {
            What::Copy(_) => {
                ui::copy_text(self.window.hwnd(), &item.key);
            }
            What::DockSetting => self.start.open_dock_setting(&item.key),
            What::Control(..) => {
                if !self.start.run_control(&item.key) {
                    // a switch flipped or waiting for a second Enter: stays open
                    self.window.show();
                    self.search();
                    let _ = self.replace();
                }
            }
            What::Folder(_) | What::App | What::Setting | What::Tool(_) => {
                programs::open(&item.key, "", admin)
            }
            What::Back => {}
        }
    }

    /// The chosen result stays in view.
    fn show_chosen(&self) {
        let Some(&row) = self.items().get(self.selected.get()) else {
            return;
        };
        let rows = self.rows.borrow();
        let top: f32 = rows[..row].iter().map(row_height).sum();
        let h = row_height(&rows[row]);
        let list = self.list_rect();
        if top < self.scroll.get() {
            self.scroll.set(top);
        } else if top + h > self.scroll.get() + list.h {
            self.scroll.set(top + h - list.h);
        }
    }

    fn key(&self, k: VIRTUAL_KEY, m: Mods) -> Result<()> {
        let count = self.items().len();
        match k {
            VK_ESCAPE if self.field.borrow().text().is_empty() => {
                self.window.hide();
                return Ok(());
            }
            VK_ESCAPE => {
                self.field.borrow_mut().clear();
                self.search();
                return self.replace();
            }
            // as in Start (the user, 2026-12-04): Tab, Page Up and Down too
            VK_DOWN | VK_UP | VK_TAB if count > 0 => {
                let back = k == VK_UP || k == VK_TAB && m.shift;
                let step = if back { count - 1 } else { 1 };
                self.selected.set((self.selected.get() + step) % count);
                self.show_chosen();
            }
            VK_NEXT | VK_PRIOR if count > 0 => {
                let now = self.selected.get() as i32;
                let by = if k == VK_NEXT { 6 } else { -6 };
                self.selected
                    .set((now + by).clamp(0, count as i32 - 1) as usize);
                self.show_chosen();
            }
            VK_RETURN => {
                if let Some(&i) = self.items().get(self.selected.get()) {
                    self.run(i, m.ctrl && m.shift);
                }
                return Ok(());
            }
            _ => {
                let before = self.field.borrow().text().to_string();
                if self.field.borrow_mut().key(self.window.hwnd(), k, m)
                    && self.field.borrow().text() != before
                {
                    self.search();
                    return self.replace();
                }
            }
        }
        self.redraw()
    }
}

impl Handler for Spotlight {
    fn event(&self, e: Event) {
        let result = match e {
            Event::Char(ch) => {
                self.field.borrow_mut().insert(ch.encode_utf8(&mut [0; 4]));
                self.search();
                self.replace()
            }
            Event::Key(k, m) => self.key(k, m),
            Event::Active(false) if self.window.focus_lost_early() => Ok(()),
            Event::Active(true) => self.redraw(),
            Event::Active(false) | Event::Close => {
                self.window.hide();
                Ok(())
            }
            Event::Down(Button::Left, x, y) => {
                let on = self
                    .row_at(x, y)
                    .is_some_and(|i| self.press_control(i, x, y, false));
                self.quick_pressed.set(on);
                if on { self.redraw() } else { Ok(()) }
            }
            Event::Move(x, y) if self.quick_drag.get().is_some() => {
                if let Some(i) = self.quick_drag.get() {
                    self.press_control(i, x, y, true);
                }
                self.redraw()
            }
            Event::Up(Button::Left, _, _) if self.quick_pressed.take() => {
                self.release_control();
                self.redraw()
            }
            Event::Move(x, y) => {
                let row = self.row_at(x, y);
                if self.hot.replace(row) == row {
                    return;
                }
                self.redraw()
            }
            Event::Leave => {
                self.hot.set(None);
                self.redraw()
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(i) = self.row_at(x, y) {
                    self.run(i, false);
                    Ok(())
                } else if y < FIELD {
                    let gfx = self.window.ui().gfx();
                    let text = Self::text_rect();
                    self.field.borrow_mut().click(gfx, x - text.x, false);
                    self.redraw()
                } else {
                    Ok(())
                }
            }
            Event::Wheel(w) => {
                let total: f32 = self.rows.borrow().iter().map(row_height).sum();
                let most = (total - self.list_rect().h).max(0.0);
                self.scroll
                    .set((self.scroll.get() - w * 100.0).clamp(0.0, most));
                self.redraw()
            }
            Event::Theme | Event::Timer(FADE_TIMER) => self.redraw(),
            _ => Ok(()),
        };
        if let Err(err) = result {
            crate::diag::error("quick search", &err.to_string());
        }
    }
}
