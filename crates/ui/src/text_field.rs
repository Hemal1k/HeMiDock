//! A line of text to type in: caret, selection, clipboard.

use crate::{Align, Font, Gfx, Mods, Painter, Palette, Rect, Style};
use std::ops::Range;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::DirectWrite::DWRITE_HIT_TEST_METRICS;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::BOOL;

const CF_UNICODETEXT: u32 = 13;

/// Places in the text are bytes, always at the edge of a character.
#[derive(Default, Debug)]
pub struct TextField {
    text: String,
    caret: usize,
    anchor: usize,
    /// The bigger text of the quick search.
    big: bool,
    /// A key: shown as dots, never copied.
    secret: bool,
}

impl TextField {
    pub const STYLE: Style = Style::new(Font::Text, 14.0, Align::Start);
    pub const BIG: Style = Style::new(Font::Text, 20.0, Align::Start);

    pub fn big() -> TextField {
        TextField {
            big: true,
            ..TextField::default()
        }
    }

    /// For a key: shown as dots, never copied.
    pub fn secret() -> TextField {
        TextField {
            secret: true,
            ..TextField::default()
        }
    }

    /// What is drawn: the text, or a dot for each of its characters.
    fn shown(&self) -> std::borrow::Cow<'_, str> {
        if self.secret {
            "\u{2022}".repeat(self.text.chars().count()).into()
        } else {
            self.text.as_str().into()
        }
    }

    pub fn style(&self) -> Style {
        if self.big { Self::BIG } else { Self::STYLE }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn clear(&mut self) {
        *self = TextField {
            big: self.big,
            secret: self.secret,
            ..TextField::default()
        };
    }

    fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    /// Instead of the selected text.
    pub fn insert(&mut self, s: &str) {
        let r = self.selection();
        self.text.replace_range(r.clone(), s);
        self.go(r.start + s.len(), false);
    }

    fn before(&self, at: usize, word: bool) -> usize {
        let text = &self.text[..at];
        if word {
            let text = text.trim_end_matches(|c: char| !c.is_alphanumeric());
            return text.trim_end_matches(char::is_alphanumeric).len();
        }
        text.char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn after(&self, at: usize, word: bool) -> usize {
        let text = &self.text[at..];
        let rest = if word {
            let rest = text.trim_start_matches(char::is_alphanumeric);
            rest.trim_start_matches(|c: char| !c.is_alphanumeric())
        } else {
            let mut c = text.chars();
            c.next();
            c.as_str()
        };
        self.text.len() - rest.len()
    }

    /// The word at the caret (a double click).
    pub fn select_word(&mut self) {
        let at = self.caret.min(self.text.len());
        let start = self.text[..at].rfind(' ').map_or(0, |i| i + 1);
        let end = self.text[at..]
            .find(' ')
            .map_or(self.text.len(), |i| at + i);
        (self.anchor, self.caret) = (start, end);
    }

    /// Some text is selected.
    pub fn has_selection(&self) -> bool {
        !self.selection().is_empty()
    }

    fn go(&mut self, to: usize, select: bool) {
        self.caret = to;
        if !select {
            self.anchor = to;
        }
    }

    /// True when the key was one of the field.
    pub fn key(&mut self, hwnd: HWND, key: VIRTUAL_KEY, m: Mods) -> bool {
        let r = self.selection();
        match key {
            VK_LEFT if !r.is_empty() && !m.shift => self.go(r.start, false),
            VK_RIGHT if !r.is_empty() && !m.shift => self.go(r.end, false),
            VK_LEFT => self.go(self.before(self.caret, m.ctrl), m.shift),
            VK_RIGHT => self.go(self.after(self.caret, m.ctrl), m.shift),
            VK_HOME => self.go(0, m.shift),
            VK_END => self.go(self.text.len(), m.shift),
            VK_BACK | VK_DELETE => {
                if r.is_empty() {
                    self.anchor = if key == VK_BACK {
                        self.before(self.caret, m.ctrl)
                    } else {
                        self.after(self.caret, m.ctrl)
                    };
                }
                self.insert("");
            }
            VK_A if m.ctrl => (self.anchor, self.caret) = (0, self.text.len()),
            VK_C | VK_X if m.ctrl => {
                // not cut when the clipboard did not take it
                if !r.is_empty() && !self.secret && copy(hwnd, &self.text[r]) && key == VK_X {
                    self.insert("");
                }
            }
            VK_V if m.ctrl => {
                if let Some(s) = paste(hwnd) {
                    self.insert(s.replace(char::is_control, " ").trim_end());
                }
            }
            _ => return false,
        }
        true
    }

    /// The caret goes where the mouse is (`x` from the start of the text).
    pub fn click(&mut self, gfx: &Gfx, x: f32, select: bool) {
        let Ok(l) = gfx.layout(&self.shown(), self.style(), 10_000.0, 20.0) else {
            return;
        };
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        let (mut trailing, mut inside) = (BOOL(0), BOOL(0));
        // SAFETY: a COM call into local values.
        if unsafe { l.HitTestPoint(x, 10.0, &mut trailing, &mut inside, &mut m) }.is_ok() {
            let unit = m.textPosition + if trailing.as_bool() { m.length } else { 0 };
            self.go(self.byte(unit as usize), select);
        }
    }

    /// The place of a UTF-16 unit of DirectWrite.
    fn byte(&self, unit: usize) -> usize {
        let mut n = 0;
        for (i, c) in self.text.char_indices() {
            if n >= unit {
                return i;
            }
            // a dot is one unit
            n += if self.secret { 1 } else { c.len_utf16() };
        }
        self.text.len()
    }

    fn x_of(&self, gfx: &Gfx, at: usize) -> f32 {
        let unit = if self.secret {
            self.text[..at].chars().count() as u32
        } else {
            self.text[..at].encode_utf16().count() as u32
        };
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        let (mut x, mut y) = (0.0, 0.0);
        if let Ok(l) = gfx.layout(&self.shown(), self.style(), 10_000.0, 20.0) {
            // SAFETY: a COM call into local values.
            let _ = unsafe { l.HitTestTextPosition(unit, false, &mut x, &mut y, &mut m) };
        }
        x
    }

    /// The caret from the start of the text.
    pub fn caret_x(&self, gfx: &Gfx) -> f32 {
        self.x_of(gfx, self.caret)
    }

    pub fn paint(&self, p: &Painter, r: Rect, hint: &str, c: &Palette) {
        if self.text.is_empty() {
            return p.text(hint, r, self.style(), c.text2);
        }
        let s = self.selection();
        if !s.is_empty() {
            let (a, b) = (self.x_of(p.gfx, s.start), self.x_of(p.gfx, s.end));
            let h = if self.big { 28.0 } else { 20.0 };
            let back = Rect::new(r.x + a, r.y + (r.h - h) / 2.0, b - a, h);
            p.fill(back, 2.0, c.accent.with_alpha(110));
        }
        p.text(&self.shown(), r, self.style(), c.text);
    }
}

/// Puts the text into the clipboard.
pub fn copy(hwnd: HWND, text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory has the size of the text; the clipboard owns it once SetClipboardData succeeds, else it is freed.
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) else {
            return false;
        };
        let to = GlobalLock(memory).cast::<u16>();
        if !to.is_null() {
            to.copy_from_nonoverlapping(units.as_ptr(), units.len());
            let _ = GlobalUnlock(memory);
        }
        let opened = !to.is_null() && OpenClipboard(Some(hwnd)).is_ok();
        let taken = opened
            && EmptyClipboard().is_ok()
            && SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))).is_ok();
        if opened {
            let _ = CloseClipboard();
        }
        if !taken {
            let _ = GlobalFree(Some(memory));
        }
        taken
    }
}

/// Grows with each change of the clipboard.
pub fn clipboard_number() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetClipboardSequenceNumber() }
}

/// The text of the clipboard for a history: None without one and when the app that copied it keeps it out of
/// clipboard monitors or the history (passwords). `CanIncludeInClipboardHistory` keeps it out only with the value 0
/// (HeMiDock skips the text whenever the format is there, even when it allows the history: fixed here, asked
/// 2026-12-06).
pub fn clipboard_text(hwnd: HWND) -> Option<String> {
    // SAFETY: names of formats; asks only whether they are there.
    let (excluded, history) = unsafe {
        let excluded = RegisterClipboardFormatW(windows::core::w!(
            "ExcludeClipboardContentFromMonitorProcessing"
        ));
        let history = RegisterClipboardFormatW(windows::core::w!("CanIncludeInClipboardHistory"));
        (excluded, history)
    };
    // SAFETY: as above.
    if unsafe { IsClipboardFormatAvailable(excluded) }.is_ok() {
        return None;
    }
    // SAFETY: as above.
    if unsafe { IsClipboardFormatAvailable(history) }.is_ok()
        && history_value(hwnd, history) == Some(0)
    {
        return None;
    }
    paste(hwnd).filter(|t| !t.trim().is_empty())
}

/// The DWORD of the format `CanIncludeInClipboardHistory`.
fn history_value(hwnd: HWND, format: u32) -> Option<u32> {
    // SAFETY: the number is read within the size of its memory while the clipboard is open.
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let value = GetClipboardData(format).ok().and_then(|h| {
            let memory = HGLOBAL(h.0);
            if GlobalSize(memory) < 4 {
                return None;
            }
            let p = GlobalLock(memory).cast::<u32>();
            if p.is_null() {
                return None;
            }
            let v = p.read_unaligned();
            let _ = GlobalUnlock(memory);
            Some(v)
        });
        let _ = CloseClipboard();
        value
    }
}

fn paste(hwnd: HWND) -> Option<String> {
    // SAFETY: the text is read within the size of its memory while the clipboard is open.
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|h| {
            let memory = HGLOBAL(h.0);
            let p = GlobalLock(memory).cast::<u16>();
            if p.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(p, GlobalSize(memory) / 2);
            let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
            let s = String::from_utf16_lossy(&units[..end]);
            let _ = GlobalUnlock(memory);
            Some(s)
        });
        let _ = CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_selecting() {
        let none = Mods::default();
        let shift = Mods {
            shift: true,
            ctrl: false,
        };
        let ctrl = Mods {
            shift: false,
            ctrl: true,
        };
        let mut f = TextField::default();
        let key = |f: &mut TextField, k, m| assert!(f.key(HWND::default(), k, m));
        f.insert("příliš žluťoučký");
        key(&mut f, VK_BACK, none);
        assert_eq!(f.text(), "příliš žluťoučk");
        key(&mut f, VK_BACK, ctrl);
        assert_eq!(f.text(), "příliš ");
        key(&mut f, VK_HOME, none);
        key(&mut f, VK_RIGHT, shift);
        key(&mut f, VK_RIGHT, shift);
        f.insert("Ř");
        assert_eq!(f.text(), "Říliš ");
        key(&mut f, VK_RIGHT, ctrl);
        assert_eq!(f.caret, f.text().len());
        key(&mut f, VK_A, ctrl);
        key(&mut f, VK_DELETE, none);
        assert_eq!(f.text(), "");
        assert!(!f.key(HWND::default(), VK_RETURN, none));
    }

    #[test]
    fn places_of_utf16() {
        let mut f = TextField::default();
        f.insert("a😀b");
        assert_eq!([0, 1, 3, 4].map(|u| f.byte(u)), [0, 1, 5, 6]);
    }
}
