//! The language the user types in.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout(isize);

/// The installed ones.
pub fn all() -> Vec<Layout> {
    let mut list = [HKL::default(); 32];
    // SAFETY: the buffer passes its length.
    let n = unsafe { GetKeyboardLayoutList(Some(&mut list)) };
    let layouts = list.iter().take(n.max(0) as usize);
    layouts.map(|l| Layout(l.0 as isize)).collect()
}

/// Of the window in front.
pub fn current() -> Layout {
    // SAFETY: plain calls.
    let layout = unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        GetKeyboardLayout(thread)
    };
    Layout(layout.0 as isize)
}

impl Layout {
    fn text(self, what: u32) -> String {
        let mut text = [0u16; 128];
        let language = self.0 as u32 & 0xFFFF;
        // SAFETY: the buffer passes its length.
        let n = unsafe { GetLocaleInfoW(language, what, Some(&mut text)) };
        String::from_utf16_lossy(&text[..(n as usize).saturating_sub(1)])
    }

    /// `CES`, `ENG`…
    pub fn short(self) -> String {
        self.text(LOCALE_SISO639LANGNAME2).to_uppercase()
    }

    /// `čeština (Česko)`
    pub fn name(self) -> String {
        self.text(LOCALE_SNATIVEDISPLAYNAME)
    }

    /// Asks a window to type with this layout.
    pub fn switch(self, window: HWND) {
        let (wp, lp) = (WPARAM(0), LPARAM(self.0));
        // SAFETY: a message without pointers.
        let _ = unsafe { PostMessageW(Some(window), WM_INPUTLANGCHANGEREQUEST, wp, lp) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages() {
        let czech = Layout(0x0405_0405);
        assert_eq!(czech.short(), "CES");
        assert_eq!(czech.name(), "čeština (Česko)");
        assert!(!all().is_empty());
    }
}
