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
    /// An own shortcut: the action at this place of `ACTIONS`.
    Shortcut(usize),
    /// The app at this place of the dock, from 0.
    App(usize),
    /// Pressed while the settings record a shortcut: modifiers << 16 | key.
    Recorded(u32),
}

/// What is taken over; the rest goes on to Windows.
pub struct Options {
    pub start: AtomicBool,
    pub search: AtomicBool,
    pub power: AtomicBool,
    pub control: AtomicBool,
    pub apps: AtomicBool,
    /// The settings record a shortcut: the next key with its modifiers goes there, not to Windows.
    pub record: AtomicBool,
}

pub static OPTIONS: Options = Options {
    start: AtomicBool::new(true),
    search: AtomicBool::new(true),
    power: AtomicBool::new(true),
    control: AtomicBool::new(false),
    apps: AtomicBool::new(false),
    record: AtomicBool::new(false),
};

/// The actions of the own shortcuts, as the original stores them.
pub const ACTIONS: [&str; 15] = [
    "start",
    "spotlight",
    "powermenu",
    "autohide",
    "desktop",
    "control",
    "mute",
    "calendar",
    "dnd",
    "zones",
    "zonelayout",
    "ontop",
    "wsave",
    "wopen",
    "settings",
];

/// The modifiers of a shortcut, as stored.
pub const ALT: u32 = 1;
pub const CTRL: u32 = 2;
pub const SHIFT: u32 = 4;
pub const WIN: u32 = 8;

/// Modifiers << 16 | key → the action.
type Shortcuts = Vec<(u32, usize)>;

/// From "id=modifiers:key|…"; an action that is not stored has its default: only the quick search has one, Alt+Space.
pub fn parse_shortcuts(stored: &str) -> Shortcuts {
    let mut set: Vec<Option<(u32, u32)>> = ACTIONS
        .iter()
        .map(|&a| (a == "spotlight").then_some((ALT, 0x20)))
        .collect();
    for part in stored.split('|') {
        let Some((id, value)) = part.split_once('=') else {
            continue;
        };
        let Some(i) = ACTIONS.iter().position(|&a| a == id) else {
            continue;
        };
        let combo = value.split_once(':').and_then(|(m, k)| {
            let (m, k) = (m.parse().ok()?, k.parse().ok()?);
            (k != 0).then_some((m, k))
        });
        set[i] = combo;
    }
    let mut all: Shortcuts = vec![];
    for (i, combo) in set.into_iter().enumerate() {
        if let Some((m, k)) = combo {
            let code = m << 16 | k;
            if !all.iter().any(|(c, _)| *c == code) {
                all.push((code, i));
            }
        }
    }
    all
}

static SHORTCUTS: Mutex<Shortcuts> = Mutex::new(vec![]);

/// The own shortcuts from the settings.
pub fn set_shortcuts(stored: &str) {
    *SHORTCUTS.lock().unwrap_or_else(PoisonError::into_inner) = parse_shortcuts(stored);
}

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
    /// The settings record a shortcut (`OPTIONS.record` when the key came).
    record: bool,
}

#[derive(Clone, Copy, Default)]
struct Held {
    /// A Win key is down now (asked of Windows, not followed).
    win: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
}

impl Held {
    fn modifiers(self) -> u32 {
        let bit = |on: bool, b: u32| if on { b } else { 0 };
        bit(self.alt, ALT) | bit(self.ctrl, CTRL) | bit(self.shift, SHIFT) | bit(self.win, WIN)
    }
}

fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
}

impl Machine {
    fn key(&mut self, vk: u16, down: bool, held: Held, shortcuts: &[(u32, usize)]) -> Answer {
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
        let lost = self.win_down && down && !held.win;
        if lost {
            // the release of Win never came (Win+L: the lock screen takes it), else digits would open apps
            (self.win_down, self.combo, self.mask) = (false, false, false);
        }
        // the own shortcuts come before the built-in ones
        let code = held.modifiers() << 16 | u32::from(vk);
        let own = shortcuts.iter().find(|(c, _)| *c == code);
        if down
            && !is_modifier(vk)
            && let Some(&(_, action)) = own
        {
            if held.win {
                (self.win_down, self.combo, self.mask) = (true, true, true);
            } else if held.alt {
                // the released Alt does not open the menu bar of the app
                a.mask = true;
            }
            self.swallowed = vk;
            a.swallow = true;
            a.key = Some(Key::Shortcut(action));
            return a;
        }
        if lost {
            return a;
        }
        if down && !is_modifier(vk) && self.record {
            if held.win {
                (self.win_down, self.combo, self.mask) = (true, true, true);
            } else if held.alt {
                a.mask = true;
            }
            self.swallowed = vk;
            a.swallow = true;
            a.key = Some(Key::Recorded(code));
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
    record: false,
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
            alt: k.flags.0 & LLKHF_ALTDOWN.0 != 0 || down(VK_MENU),
        };
        let shortcuts = SHORTCUTS.lock().unwrap_or_else(PoisonError::into_inner);
        let mut machine = MACHINE.lock().unwrap_or_else(PoisonError::into_inner);
        machine.record = OPTIONS.record.load(Ordering::Relaxed);
        let answer = machine.key(k.vkCode as u16, pressed, held, &shortcuts);
        drop(machine);
        drop(shortcuts);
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
        alt: false,
    };
    const FREE: Held = Held {
        win: false,
        ctrl: false,
        shift: false,
        alt: false,
    };

    #[test]
    fn recording_takes_the_next_key() {
        let mut m = Machine {
            record: true,
            ..Machine::default()
        };
        let win = Held {
            win: true,
            ..Held::default()
        };
        assert!(m.key(VK_LWIN.0, true, win, &[]).key.is_none());
        let a = m.key(0x53, true, win, &[]);
        m.record = false;
        assert_eq!(a.key, Some(Key::Recorded(super::WIN << 16 | 0x53)));
        assert!(a.swallow);
        // Win let go after it: no Start
        assert_eq!(m.key(VK_LWIN.0, false, Held::default(), &[]).key, None);
    }

    #[test]
    fn win_alone_and_with_keys() {
        OPTIONS.apps.store(true, Ordering::Relaxed);
        OPTIONS.control.store(true, Ordering::Relaxed);
        let mut m = Machine::default();
        assert_eq!(m.key(WIN, true, HELD, &[]), Answer::default());
        let up = m.key(WIN, false, FREE, &[]);
        assert_eq!((up.mask, up.key), (true, Some(Key::Start)));
        // Win+E goes on to Windows, and Start does not open
        m.key(WIN, true, HELD, &[]);
        assert_eq!(m.key(0x45, true, HELD, &[]), Answer::default());
        assert_eq!(m.key(WIN, false, FREE, &[]).key, None);
        // Win+2: the second app, its release swallowed too
        m.key(WIN, true, HELD, &[]);
        let two = m.key(0x32, true, HELD, &[]);
        assert!(two.swallow && two.key == Some(Key::App(1)));
        assert!(m.key(0x32, false, HELD, &[]).swallow);
        let up = m.key(WIN, false, FREE, &[]);
        assert!(up.mask && up.key.is_none());
        // Win+Shift+2 is for Windows
        m.key(WIN, true, HELD, &[]);
        assert!(
            !m.key(
                0x32,
                true,
                Held {
                    shift: true,
                    ..HELD
                },
                &[]
            )
            .swallow
        );
        m.key(WIN, false, FREE, &[]);
        // Win+A: the control center
        m.key(WIN, true, HELD, &[]);
        assert_eq!(m.key(0x41, true, HELD, &[]).key, Some(Key::Control));
        m.key(0x41, false, HELD, &[]);
        m.key(WIN, false, FREE, &[]);
        // Ctrl+Esc
        let held = Held { ctrl: true, ..FREE };
        assert_eq!(m.key(0x1B, true, held, &[]).key, Some(Key::Start));
        assert!(m.key(0x1B, false, held, &[]).swallow);
        // the release of Win was lost: a digit is a digit
        m.key(WIN, true, HELD, &[]);
        assert_eq!(m.key(0x31, true, FREE, &[]), Answer::default());
    }

    #[test]
    fn own_shortcuts() {
        let all = parse_shortcuts("spotlight=1:32|powermenu=0:0|control=10:65|bad|calendar=x:1");
        assert_eq!(
            all,
            [(ALT << 16 | 0x20, 1), ((super::WIN | CTRL) << 16 | 0x41, 5)]
        );
        assert_eq!(parse_shortcuts(""), [(ALT << 16 | 0x20, 1)]);
        assert!(parse_shortcuts("spotlight=0:0").is_empty());
        let mut m = Machine::default();
        let alt = Held { alt: true, ..FREE };
        let space = m.key(0x20, true, alt, &all);
        assert!(space.swallow && space.mask && space.key == Some(Key::Shortcut(1)));
        assert!(m.key(0x20, false, alt, &all).swallow);
        // Ctrl+Win+A: Start does not open when Win goes up
        let held = Held { ctrl: true, ..HELD };
        m.key(WIN, true, held, &all);
        assert_eq!(m.key(0x41, true, held, &all).key, Some(Key::Shortcut(5)));
        let up = m.key(WIN, false, FREE, &all);
        assert!(up.mask && up.key.is_none());
    }
}
