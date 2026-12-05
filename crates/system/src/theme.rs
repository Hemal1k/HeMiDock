//! The light and dark mode of Windows and of its apps.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{PCWSTR, w};

const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

fn read(name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4;
    let out = Some((&raw mut value).cast());
    // SAFETY: a local value with its size.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            name,
            RRF_RT_REG_DWORD,
            None,
            out,
            Some(&mut size),
        )
    };
    r.is_ok().then_some(value)
}

/// The apps of Windows are light now.
pub fn windows_light() -> bool {
    read(w!("AppsUseLightTheme")) != Some(0)
}

/// Windows and its apps light or dark, then the message all windows follow (as the switch of Settings does); false
/// when it was so already. Waits up to 200 ms for each hung window: not on the thread of the windows.
pub fn set_windows(light: bool) -> bool {
    let v = u32::from(light);
    let names = [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")];
    if names.iter().all(|n| read(*n) == Some(v)) {
        return false;
    }
    for name in names {
        // SAFETY: a local value with its size.
        let _ = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                name,
                REG_DWORD.0,
                Some((&raw const v).cast()),
                4,
            )
        };
    }
    let what = w!("ImmersiveColorSet");
    // SAFETY: the text lives through the call.
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(what.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
    true
}
