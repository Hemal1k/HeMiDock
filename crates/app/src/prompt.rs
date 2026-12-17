//! A small window asking for one line of text (a new name …), as HeMiDock's TextPrompt: Enter or OK confirms, Esc,
//! Cancel or closing the window cancels.

use crate::control::on_accent;
use logic::text::t;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use ui::*;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_A, VK_ESCAPE, VK_RETURN};
use windows::core::Result;

const TITLE: Style = Style::new(Font::Semibold, 18.0, Align::Start);
const LABEL: Style = Style::new(Font::Text, 14.0, Align::Start);
const BUTTON: Style = Style::new(Font::Text, 14.0, Align::Middle);
/// The size of the window, as in HeMiDock (with its frame).
const SIZE: (f32, f32) = (440.0, 240.0);

type Answer = Box<dyn FnOnce(String)>;

pub struct Prompt {
    window: Rc<Window>,
    layer: RefCell<Option<Layer>>,
    field: RefCell<TextField>,
    title: RefCell<String>,
    question: RefCell<String>,
    answer: RefCell<Option<Answer>>,
    /// The button under the mouse: 0 = OK, 1 = Cancel.
    hot: Cell<Option<usize>>,
    /// The highlight under the mouse comes and goes gradually (WinUI: 83 ms).
    fade: Fade<usize>,
}

impl Prompt {
    pub fn new(ui: &Rc<Ui>) -> Result<Rc<Prompt>> {
        let window = Window::new(ui, logic::brand::NAME, WindowKind::Dialog)?;
        // Mica of Windows 11
        window.use_mica();
        let me = Rc::new(Prompt {
            window,
            layer: RefCell::default(),
            field: RefCell::default(),
            title: RefCell::default(),
            question: RefCell::default(),
            answer: RefCell::default(),
            hot: Cell::default(),
            fade: Fade::default(),
        });
        let weak: Weak<dyn Handler> = Rc::downgrade(&me) as Weak<Prompt>;
        me.window.set_handler(weak);
        Ok(me)
    }

    /// Asks; `answer` gets the text when it is confirmed (a question still open is cancelled).
    pub fn ask(
        &self,
        title: &str,
        question: &str,
        text: &str,
        answer: impl FnOnce(String) + 'static,
    ) -> Result<()> {
        *self.title.borrow_mut() = title.to_string();
        *self.question.borrow_mut() = question.to_string();
        *self.answer.borrow_mut() = Some(Box::new(answer));
        self.window.set_title(title);
        {
            let mut field = self.field.borrow_mut();
            field.clear();
            field.insert(text);
            let all = Mods {
                ctrl: true,
                ..Mods::default()
            };
            field.key(self.window.hwnd(), VK_A, all);
        }
        let mut at = POINT::default();
        // SAFETY: a local struct.
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) };
        let (work, scale) = monitor_work_area(Some(at));
        let (w, h) = ((SIZE.0 * scale) as i32, (SIZE.1 * scale) as i32);
        let left = work.left + (work.right - work.left - w) / 2;
        let top = work.top + (work.bottom - work.top - h) / 2;
        self.window.place(RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        });
        self.window.show();
        self.resize()
    }

    fn done(&self, confirmed: bool) {
        let text = self.field.borrow().text().to_string();
        self.window.hide();
        if let Some(answer) = self.answer.take()
            && confirmed
        {
            answer(text);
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

    fn buttons(&self) -> [Rect; 2] {
        let (w, h) = self.window.client_size();
        buttons(w, h)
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
        if !self.window.mica() {
            p.fill(
                Rect::new(0.0, 0.0, w, h),
                0.0,
                crate::settings::window::back(c),
            );
        }
        p.text(
            &self.title.borrow(),
            Rect::new(24.0, 18.0, w - 48.0, 28.0),
            TITLE,
            c.text,
        );
        p.text(
            &self.question.borrow(),
            Rect::new(24.0, 58.0, w - 48.0, 20.0),
            LABEL,
            c.text,
        );
        let field = Rect::new(24.0, 84.0, w - 48.0, 32.0);
        p.fill(field, CONTROL_RADIUS, c.control);
        p.outline(field, CONTROL_RADIUS, c.control_stroke);
        // as in Windows: only while the field has the keyboard
        if self.window.active() {
            ui::field_line(p, field, c);
        }
        let inner = Rect::new(field.x + 11.0, field.y, field.w - 22.0, field.h);
        p.clip(inner, |p| self.field.borrow().paint(p, inner, "", c));
        let [ok, cancel] = buttons(w, h);
        p.fill(ok, CONTROL_RADIUS, c.accent);
        self.fade.hover().fill(p, 0, ok, CONTROL_RADIUS, c.hover);
        p.text(t("OK"), ok, BUTTON, on_accent(c));
        p.fill(cancel, CONTROL_RADIUS, c.control);
        p.outline(cancel, CONTROL_RADIUS, c.control_stroke);
        self.fade
            .hover()
            .fill(p, 1, cancel, CONTROL_RADIUS, c.hover);
        p.text(t("Cancel"), cancel, BUTTON, c.text);
    }

    /// A picture of the question, to look at without the window.
    #[cfg(test)]
    pub fn picture(&self, title: &str, question: &str, text: &str, c: &Palette) -> Result<Pixels> {
        *self.title.borrow_mut() = title.to_string();
        *self.question.borrow_mut() = question.to_string();
        self.field.borrow_mut().clear();
        self.field.borrow_mut().insert(text);
        let (w, h) = (424.0, 201.0);
        let gfx = self.window.ui().gfx();
        gfx.off_screen(w, h, 1.0, crate::settings::window::back(c), |p| {
            self.paint(p, w, h, c)
        })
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
            Event::Move(x, y) => {
                let hot = self.buttons().iter().position(|b| b.contains(x, y));
                if self.hot.replace(hot) != hot {
                    self.redraw()?;
                }
            }
            Event::Leave => {
                if self.hot.take().is_some() {
                    self.redraw()?;
                }
            }
            Event::Up(Button::Left, x, y) => {
                match self.buttons().iter().position(|b| b.contains(x, y)) {
                    Some(0) => self.done(true),
                    Some(_) => self.done(false),
                    None => {
                        let (w, _) = self.window.client_size();
                        if Rect::new(24.0, 84.0, w - 48.0, 32.0).contains(x, y) {
                            let gfx = self.window.ui().gfx();
                            self.field.borrow_mut().click(gfx, x - 35.0, false);
                            self.redraw()?;
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// OK and Cancel at the bottom right.
fn buttons(w: f32, h: f32) -> [Rect; 2] {
    let y = h - 24.0 - 32.0;
    let cancel = Rect::new(w - 24.0 - 90.0, y, 90.0, 32.0);
    [Rect::new(cancel.x - 8.0 - 90.0, y, 90.0, 32.0), cancel]
}

impl Handler for Prompt {
    fn event(&self, e: Event) {
        if let Err(err) = self.handle(e) {
            crate::diag::error("prompt", &err.to_string());
        }
    }
}

/// Draws again while the highlight under the mouse changes.
const FADE_TIMER: usize = 1;
