//! A window with a field to type in: the try-out of text, of the keyboard and of the animation.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use ui::*;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

pub const SIZE: (f32, f32) = (420.0, 60.0);
const FIELD: Rect = Rect::new(12.0, 12.0, 396.0, 36.0);
const TEXT: Rect = Rect::new(48.0, 12.0, 348.0, 36.0);

struct Layers {
    back: Layer,
    caret: Layer,
}

pub struct Search {
    window: Rc<Window>,
    field: RefCell<TextField>,
    layers: RefCell<Option<Layers>>,
    /// The mouse selects text.
    selecting: Cell<bool>,
}

pub fn paint(p: &Painter, field: &TextField, c: &Palette) {
    p.fill(FIELD, 4.0, c.control);
    p.outline(FIELD, 4.0, c.control_stroke);
    let line = Rect::new(FIELD.x + 1.0, FIELD.y + FIELD.h - 2.0, FIELD.w - 2.0, 2.0);
    p.fill(line, 1.0, c.accent);
    let icon = Rect::new(FIELD.x + 8.0, FIELD.y, 20.0, FIELD.h);
    p.glyph('\u{E721}', icon, 14.0, c.text2);
    field.paint(p, TEXT, "Hledat", c);
}

impl Search {
    pub fn new(ui: &Rc<Ui>) -> Result<Rc<Search>> {
        let search = Rc::new(Search {
            window: Window::new(ui, "Search", WindowKind::Popup)?,
            field: RefCell::default(),
            layers: RefCell::default(),
            selecting: Cell::default(),
        });
        let weak: Weak<Search> = Rc::downgrade(&search);
        search.window.set_handler(weak);
        Ok(search)
    }

    pub fn shown(&self) -> bool {
        self.window.visible()
    }

    /// Above the point of the screen.
    pub fn toggle(&self, at: POINT) -> Result<()> {
        if self.window.visible() {
            self.window.hide();
            return Ok(());
        }
        self.field.borrow_mut().clear();
        let (work, scale) = monitor_work_area(Some(at));
        let (w, h) = ((SIZE.0 * scale) as i32, (SIZE.1 * scale) as i32);
        let left = (at.x - w / 2).clamp(work.left, (work.right - w).max(work.left));
        self.window.place(RECT {
            left,
            top: at.y - h,
            right: left + w,
            bottom: at.y,
        });
        let ui = self.window.ui();
        self.window.clear()?;
        let back = Layer::new(ui, SIZE.0, SIZE.1, scale)?;
        let caret = Layer::new(ui, 1.0, 18.0, scale)?;
        self.window.add(&back.visual()?)?;
        self.window.add(&caret.visual()?)?;
        *self.layers.borrow_mut() = Some(Layers { back, caret });
        self.redraw()?;
        let from = Vector2 {
            X: 0.0,
            Y: 14.0 * scale,
        };
        let content = self.window.content().cast()?;
        motion::come_in(&content, from, Vector2::default(), 190.0 * ui.speed())?;
        self.window.show();
        Ok(())
    }

    fn redraw(&self) -> Result<()> {
        let layers = self.layers.borrow();
        let Some(l) = layers.as_ref() else {
            return Ok(());
        };
        let (ui, field) = (self.window.ui(), self.field.borrow());
        let colors = ui.palette();
        l.back.draw(ui, |p| paint(p, &field, &colors))?;
        let line = Rect::new(0.0, 0.0, 1.0, 18.0);
        l.caret.draw(ui, |p| p.fill(line, 0.0, colors.text))?;
        let x = TEXT.x + field.caret_x(ui.gfx()).min(TEXT.w);
        l.caret.place(x, TEXT.y + 9.0)?;
        self.window.caret(x, TEXT.y + 9.0);
        // from the start: the caret is visible while typing
        motion::blink(&l.caret.visual()?)
    }

    fn click(&self, x: f32, select: bool) {
        let gfx = self.window.ui().gfx();
        self.field.borrow_mut().click(gfx, x - TEXT.x, select);
    }
}

impl Handler for Search {
    fn event(&self, e: Event) {
        match e {
            Event::Char(c) => self.field.borrow_mut().insert(c.encode_utf8(&mut [0; 4])),
            Event::Key(VK_ESCAPE, _) | Event::Active(false) | Event::Close => {
                return self.window.hide();
            }
            Event::Key(k, m) => {
                if !self.field.borrow_mut().key(self.window.hwnd(), k, m) {
                    return;
                }
            }
            Event::Down(Button::Left, x, _) => {
                self.selecting.set(true);
                self.click(x, false);
            }
            Event::Move(x, _) if self.selecting.get() => self.click(x, true),
            Event::Up(..) | Event::Leave => return self.selecting.set(false),
            Event::Theme => {}
            _ => return,
        }
        if let Err(err) = self.redraw() {
            eprintln!("search: {err}");
        }
    }
}
