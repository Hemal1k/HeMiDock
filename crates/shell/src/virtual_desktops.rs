//! Virtual desktops (VirtualDesktops of the original): their order, names and the current one from the registry of
//! Explorer, and Ctrl+Win with the arrows, D and F4 to switch, add and close them (the keyboard hook ignores injected
//! keys, so nothing of the dock reacts to them).

use std::time::Duration;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::{HSTRING, PCWSTR, w};

const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops");

/// The desktops in their order: the name given in Task view (None: "Desktop 2"), and the current one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Desktops {
    pub names: Vec<Option<String>>,
    pub current: usize,
}

/// A binary value of the key of the desktops.
fn binary(name: PCWSTR) -> Vec<u8> {
    let mut size = 0u32;
    // SAFETY: first the size, then a buffer of that size.
    unsafe {
        if RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            name,
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        )
        .is_err()
        {
            return vec![];
        }
        let mut data = vec![0u8; size as usize];
        let read = RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            name,
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        );
        if read.is_err() {
            return vec![];
        }
        data.truncate(size as usize);
        data
    }
}

/// A GUID as the registry writes it in a key name: {xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}.
fn guid_text(b: &[u8]) -> String {
    let d1 = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let d2 = u16::from_le_bytes([b[4], b[5]]);
    let d3 = u16::from_le_bytes([b[6], b[7]]);
    let rest: String = b[10..16].iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{{{d1:08x}-{d2:04x}-{d3:04x}-{:02x}{:02x}-{rest}}}",
        b[8], b[9]
    )
}

fn name_of(id: &[u8]) -> Option<String> {
    let key = HSTRING::from(format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops\Desktops\{}",
        guid_text(id)
    ));
    let mut text = [0u16; 260];
    let mut size = (text.len() * 2) as u32;
    // SAFETY: the buffer passes its size in bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            w!("Name"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if read.is_err() {
        return None;
    }
    let len = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    Some(String::from_utf16_lossy(&text[..len])).filter(|n| !n.is_empty())
}

/// The desktops now (one when Windows has not stored any).
pub fn read() -> Desktops {
    let ids = binary(w!("VirtualDesktopIDs"));
    let ids: Vec<&[u8; 16]> = ids.as_chunks::<16>().0.iter().collect();
    if ids.is_empty() {
        return Desktops {
            names: vec![None],
            current: 0,
        };
    }
    let current = binary(w!("CurrentVirtualDesktop"));
    Desktops {
        names: ids.iter().map(|id| name_of(*id)).collect(),
        current: ids
            .iter()
            .position(|id| *id == current.as_slice())
            .unwrap_or(0),
    }
}

/// Ctrl+Win with a key pressed `times` times.
fn ctrl_win(key: VIRTUAL_KEY, times: usize, extended: bool) {
    let input = |k: VIRTUAL_KEY, up: bool, ext: bool| {
        let mut flags = if up {
            KEYEVENTF_KEYUP
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: k,
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        }
    };
    let mut all = vec![
        input(VK_LCONTROL, false, false),
        input(VK_LWIN, false, false),
    ];
    for _ in 0..times {
        all.push(input(key, false, extended));
        all.push(input(key, true, extended));
    }
    all.push(input(VK_LWIN, true, false));
    all.push(input(VK_LCONTROL, true, false));
    // SAFETY: a local array with its size.
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
}

pub fn switch_to(index: usize) {
    let d = read();
    let to = index.min(d.names.len() - 1);
    let key = if to > d.current { VK_RIGHT } else { VK_LEFT };
    let times = to.abs_diff(d.current);
    if times > 0 {
        ctrl_win(key, times, true);
    }
}

/// A new desktop (Windows goes to it).
pub fn add() {
    ctrl_win(VK_D, 1, false);
}

/// Closes any desktop but the last one: Windows closes only the current one, so it goes there and back. Its windows move
/// to the desktop next to it.
pub fn close(index: usize) {
    let d = read();
    if d.names.len() < 2 || index >= d.names.len() {
        return;
    }
    let current = d.current;
    std::thread::spawn(move || {
        let pause = Duration::from_millis(350);
        if index != current {
            switch_to(index);
            std::thread::sleep(pause);
        }
        ctrl_win(VK_F4, 1, false);
        if index != current {
            std::thread::sleep(pause);
            switch_to(if current > index {
                current - 1
            } else {
                current
            });
        }
    });
}

/// Calls `changed` (on its own thread) whenever the desktops change: no polling.
pub fn watch(changed: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let mut key = HKEY::default();
        // SAFETY: an own key, closed when the loop ends.
        unsafe {
            let flags = REG_OPTION_NON_VOLATILE;
            let access = KEY_NOTIFY | KEY_READ;
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                KEY,
                None,
                None,
                flags,
                access,
                None,
                &mut key,
                None,
            )
            .is_err()
            {
                return;
            }
            // names, values
            let filter = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
            while RegNotifyChangeKeyValue(key, true, filter, None, false).is_ok() {
                changed();
            }
            let _ = RegCloseKey(key);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_as_in_the_registry() {
        let b = [
            0x78, 0x56, 0x34, 0x12, 0x34, 0x12, 0x78, 0x56, 0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34,
            0x56, 0x78,
        ];
        assert_eq!(guid_text(&b), "{12345678-1234-5678-9abc-def012345678}");
    }
}
