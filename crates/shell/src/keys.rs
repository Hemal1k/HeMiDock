//! The keys of Windows the dock takes over: the Win key alone and Ctrl+Esc open its Start, Win+S Start with the search,
//! Win+X the menu of the Start button, Win+A the control center, Win+1 … 0 the apps of the dock. Other shortcuts with Win go on to Windows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Start,
    /// Start with the search.
    Search,
    PowerMenu,
    Control,
    /// The app at this place of the dock, from 0.
    App(usize),
}

/// What is taken over; the rest goes on to Windows.
pub struct Options {
    pub start: AtomicBool,
    pub search: AtomicBool,
    pub power: AtomicBool,
    pub control: AtomicBool,
    pub apps: AtomicBool,
}

pub static OPTIONS: Options = Options {
    start: AtomicBool::new(true),
    search: AtomicBool::new(true),
    power: AtomicBool::new(true),
    control: AtomicBool::new(false),
    apps: AtomicBool::new(false),
};

/// An unassigned key: put between pressing and letting go of Win, Windows does not take it as Win alone.
const VK_MASK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// What the hook does with a key.
#[derive(Debug, Default, PartialEq)]
struct Answer {
    /// Windows does not get the key.
    swallow: bool,
    /// The blank key goes in.
    mask: bool,
    key: Option<Key>,
}

/// The state between the keys.
#[derive(Default)]
struct Machine {
    win_down: bool,
    /// Win with another key: no Start.
    combo: bool,
    mask: bool,
    /// The key whose press was swallowed: its release goes too.
    swallowed: u16,
}

#[derive(Clone, Copy, Default)]
struct Held {
    /// A Win key is down now (asked of Windows, not followed).
    win: bool,
    ctrl: bool,
    shift: bool,
}

fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
}

impl Machine {
    fn key(&mut self, vk: u16, down: bool, held: Held) -> Answer {
        let on = |o: &AtomicBool| o.load(Ordering::Relaxed);
        let mut a = Answer::default();
        if vk == VK_LWIN.0 || vk == VK_RWIN.0 {
            if down {
                if !self.win_down {
                    (self.win_down, self.combo, self.mask) = (true, false, false);
                }
            } else {
                if self.win_down && !self.combo && on(&OPTIONS.start) {
                    a.mask = true;
                    a.key = Some(Key::Start);
                } else if self.win_down && self.mask {
                    a.mask = true;
                }
                self.win_down = false;
            }
            return a;
        }
        if self.win_down && down && !held.win {
            // the release of Win never came (Win+L: the lock screen takes it), else digits would open apps
            (self.win_down, self.combo, self.mask) = (false, false, false);
            return a;
        }
        if self.win_down && down {
            self.combo = true;
            let taken = match vk {
                0x53 if on(&OPTIONS.search) => Some(Key::Search),
                0x58 if on(&OPTIONS.power) => Some(Key::PowerMenu),
                0x41 if on(&OPTIONS.control) => Some(Key::Control),
                // Win+number, not with Shift or Ctrl
                0x30..=0x39 if !held.shift && !held.ctrl && on(&OPTIONS.apps) => {
                    Some(Key::App(if vk == 0x30 { 9 } else { (vk - 0x31) as usize }))
                }
                _ => None,
            };
            if taken.is_some() {
                self.mask = true;
                self.swallowed = vk;
                a.swallow = true;
                a.key = taken;
            }
            return a;
        }
        if down && vk == VK_ESCAPE.0 && held.ctrl && on(&OPTIONS.start) {
            self.swallowed = vk;
            a.swallow = true;
            a.key = Some(Key::Start);
            return a;
        }
        if !down && vk == self.swallowed && vk != 0 && !is_modifier(vk) {
            self.swallowed = 0;
            a.swallow = true;
        }
        a
    }
}

static MACHINE: Mutex<Machine> = Mutex::new(Machine {
    win_down: false,
    combo: false,
    mask: false,
    swallowed: 0,
});
static PENDING: Mutex<Vec<Key>> = Mutex::new(vec![]);
type Notify = Box<dyn Fn() + Send>;
static NOTIFY: Mutex<Option<Notify>> = Mutex::new(None);

fn down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: a plain call.
    unsafe { GetAsyncKeyState(vk.0.into()) as u16 & 0x8000 != 0 }
}

fn mask() {
    // SAFETY: plain calls.
    unsafe {
        keybd_event(VK_MASK.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(VK_MASK.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Windows gives a KBDLLHOOKSTRUCT with every key.
    let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
    // the own blank keys come back here
    if code >= 0 && k.flags.0 & LLKHF_INJECTED.0 == 0 {
        let pressed = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let held = Held {
            win: down(VK_LWIN) || down(VK_RWIN),
            ctrl: down(VK_CONTROL),
            shift: down(VK_SHIFT),
        };
        let answer = MACHINE.lock().unwrap_or_else(PoisonError::into_inner).key(
            k.vkCode as u16,
            pressed,
            held,
        );
        if answer.mask {
            mask();
        }
        if let Some(key) = answer.key {
            PENDING
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(key);
            // the dock works later: a hook must answer at once
            if let Some(notify) = &*NOTIFY.lock().unwrap_or_else(PoisonError::into_inner) {
                notify();
            }
        }
        if answer.swallow {
            return LRESULT(1);
        }
    }
    // SAFETY: the next hook gets what came.
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Presses the keys one after another and lets them go in the other order (Win+R).
pub fn tap(keys: &[VIRTUAL_KEY]) {
    let input = |k: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: k,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    };
    let all: Vec<INPUT> = keys
        .iter()
        .map(|&k| input(k, false))
        .chain(keys.iter().rev().map(|&k| input(k, true)))
        .collect();
    // SAFETY: a local array with its size.
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
}

/// Removed when dropped. Put on the thread with the message loop of the windows.
pub struct Hook(HHOOK);

impl Hook {
    pub fn new(notify: impl Fn() + Send + 'static) -> windows::core::Result<Hook> {
        *NOTIFY.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(notify));
        *MACHINE.lock().unwrap_or_else(PoisonError::into_inner) = Machine::default();
        // SAFETY: the procedure lives as long as the program.
        let h = unsafe {
            SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(hook),
                Some(GetModuleHandleW(None)?.into()),
                0,
            )?
        };
        Ok(Hook(h))
    }

    /// The keys pressed since the last time.
    pub fn take() -> Vec<Key> {
        std::mem::take(&mut *PENDING.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// A held Win key is forgotten (the session was locked: its release never comes).
    pub fn reset() {
        *MACHINE.lock().unwrap_or_else(PoisonError::into_inner) = Machine::default();
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: the own hook.
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
        *NOTIFY.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: u16 = 0x5B;
    const HELD: Held = Held {
        win: true,
        ctrl: false,
        shift: false,
    };
    const FREE: Held = Held {
        win: false,
        ctrl: false,
        shift: false,
    };

    #[test]
    fn win_alone_and_with_keys() {
        OPTIONS.apps.store(true, Ordering::Relaxed);
        OPTIONS.control.store(true, Ordering::Relaxed);
        let mut m = Machine::default();
        assert_eq!(m.key(WIN, true, HELD), Answer::default());
        let up = m.key(WIN, false, FREE);
        assert_eq!((up.mask, up.key), (true, Some(Key::Start)));
        // Win+E goes on to Windows, and Start does not open
        m.key(WIN, true, HELD);
        assert_eq!(m.key(0x45, true, HELD), Answer::default());
        assert_eq!(m.key(WIN, false, FREE).key, None);
        // Win+2: the second app, its release swallowed too
        m.key(WIN, true, HELD);
        let two = m.key(0x32, true, HELD);
        assert!(two.swallow && two.key == Some(Key::App(1)));
        assert!(m.key(0x32, false, HELD).swallow);
        let up = m.key(WIN, false, FREE);
        assert!(up.mask && up.key.is_none());
        // Win+Shift+2 is for Windows
        m.key(WIN, true, HELD);
        assert!(
            !m.key(
                0x32,
                true,
                Held {
                    shift: true,
                    ..HELD
                }
            )
            .swallow
        );
        m.key(WIN, false, FREE);
        // Win+A: the control center
        m.key(WIN, true, HELD);
        assert_eq!(m.key(0x41, true, HELD).key, Some(Key::Control));
        m.key(0x41, false, HELD);
        m.key(WIN, false, FREE);
        // Ctrl+Esc
        let held = Held { ctrl: true, ..FREE };
        assert_eq!(m.key(0x1B, true, held).key, Some(Key::Start));
        assert!(m.key(0x1B, false, held).swallow);
        // the release of Win was lost: a digit is a digit
        m.key(WIN, true, HELD);
        assert_eq!(m.key(0x31, true, FREE), Answer::default());
    }
}
