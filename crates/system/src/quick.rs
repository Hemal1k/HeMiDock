//! Quick switches of Windows without a public way: airplane mode, night light and the battery saver.

use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{GUID, HSTRING, w};

mod radio {
    #![allow(non_snake_case)]

    /// The radio manager of Windows (airplane mode); Windows does not document it.
    #[windows_core::interface("DB3AFBFB-08E6-46C6-AA70-BF9A34C30AB7")]
    pub unsafe trait IRadioManager: windows_core::IUnknown {
        fn IsRMSupported(&self, state: *mut u32) -> windows_core::HRESULT;
        fn GetUIRadioInstances(
            &self,
            instances: *mut *mut core::ffi::c_void,
        ) -> windows_core::HRESULT;
        pub fn GetSystemRadioState(
            &self,
            on: *mut i32,
            policy: *mut i32,
            reason: *mut i32,
        ) -> windows_core::HRESULT;
        pub fn SetSystemRadioState(&self, on: i32) -> windows_core::HRESULT;
        fn Refresh(&self) -> windows_core::HRESULT;
        fn OnHardwareSliderChange(&self, a: i32, b: i32) -> windows_core::HRESULT;
    }
}
use radio::IRadioManager;

const RADIO_MANAGER: GUID = GUID::from_u128(0x581333f6_28db_41be_bc7a_ff201f12f3f6);

fn radio_manager() -> Option<IRadioManager> {
    // SAFETY: a plain COM call; COM is ready on the thread of the windows.
    unsafe { CoCreateInstance(&RADIO_MANAGER, None, CLSCTX_ALL) }.ok()
}

/// Airplane mode on or off; None when Windows does not say.
/// The clipboard and its history of Windows (Win+V) emptied.
pub fn clear_clipboard() {
    use windows::ApplicationModel::DataTransfer::Clipboard;
    let _ = Clipboard::ClearHistory();
    let _ = Clipboard::Clear();
}

pub fn airplane() -> Option<bool> {
    let manager = radio_manager()?;
    let (mut on, mut policy, mut reason) = (0, 0, 0);
    // SAFETY: local values.
    let r = unsafe { manager.GetSystemRadioState(&mut on, &mut policy, &mut reason) };
    // the radios are off in airplane mode
    r.is_ok().then_some(on == 0)
}

pub fn set_airplane(on: bool) {
    if let Some(manager) = radio_manager() {
        // SAFETY: a plain call.
        let _ = unsafe { manager.SetSystemRadioState(if on { 0 } else { 1 }) };
    }
}

const NIGHT_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";

fn night_blob() -> Option<Vec<u8>> {
    let key = HSTRING::from(NIGHT_KEY);
    let mut size = 0u32;
    // SAFETY: the size first, then a buffer of that size.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            w!("Data"),
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        )
        .ok()
        .ok()?;
        let mut data = vec![0u8; size as usize];
        let out = Some(data.as_mut_ptr().cast());
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            w!("Data"),
            RRF_RT_REG_BINARY,
            None,
            out,
            Some(&mut size),
        )
        .ok()
        .ok()?;
        data.truncate(size as usize);
        Some(data)
    }
}

/// On or off, None when the state is not in a layout known here.
pub fn night_state(d: &[u8]) -> Option<bool> {
    if d.len() < 25 {
        return None;
    }
    match d[18] {
        0x15 => Some(true),
        0x13 => Some(false),
        _ => None,
    }
}

/// The blob switched; None when it is so already or the layout is unknown.
pub fn night_switched(d: &[u8], on: bool) -> Option<Vec<u8>> {
    if night_state(d)? == on {
        return None;
    }
    let mut v = d.to_vec();
    v[18] = if on { 0x15 } else { 0x13 };
    if on {
        v.splice(23..23, [0x10, 0x00]);
    } else {
        v.drain(23..25);
    }
    // the timestamp is a varint: its first byte that can grow without touching the continuation bit moves on by one
    if let Some(b) = v[10..15].iter_mut().find(|b| **b & 0x7F != 0x7F) {
        *b += 1;
    }
    Some(v)
}

/// Night light on or off; None when it cannot be read.
pub fn night_light() -> Option<bool> {
    night_state(&night_blob()?)
}

/// Switches night light; false when it could not (the caller opens Settings).
pub fn set_night_light(on: bool) -> bool {
    let Some(blob) = night_blob().and_then(|d| night_switched(&d, on)) else {
        return false;
    };
    // SAFETY: the buffer passes its length.
    let r = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(NIGHT_KEY),
            w!("Data"),
            REG_BINARY.0,
            Some(blob.as_ptr().cast()),
            blob.len() as u32,
        )
    };
    r.is_ok()
}

mod tip {
    #![allow(non_snake_case)]

    /// The touch keyboard of Windows; Windows does not document it.
    #[windows_core::interface("37c994e7-432b-4834-a2f7-dce1f13b834b")]
    pub unsafe trait ITipInvocation: windows_core::IUnknown {
        pub fn Toggle(&self, desktop: windows::Win32::Foundation::HWND) -> windows_core::HRESULT;
    }
}

fn toggle_tip() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;
    const TIP: GUID = GUID::from_u128(0x4ce576fa_83dc_4f88_951c_9d0782b4e376);
    // SAFETY: COM calls on a live object.
    unsafe {
        let Ok(tip) = CoCreateInstance::<_, tip::ITipInvocation>(&TIP, None, CLSCTX_ALL) else {
            return false;
        };
        tip.Toggle(GetDesktopWindow()).is_ok()
    }
}

/// Shows or hides the touch keyboard; started first when it does not run, the keyboard on the screen without it. On a
/// thread of its own.
pub fn toggle_touch_keyboard() {
    std::thread::spawn(|| {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        // SAFETY: the apartment of this thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if toggle_tip() {
            return;
        }
        let common = std::env::var_os("CommonProgramFiles").unwrap_or_default();
        let tab_tip = std::path::PathBuf::from(common).join(r"microsoft shared\ink\TabTip.exe");
        if tab_tip.exists() {
            shell::programs::open(&tab_tip.to_string_lossy(), "", false);
            for _ in 0..10 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if toggle_tip() {
                    return;
                }
            }
        }
        shell::programs::open("osk.exe", "", false);
    });
}

/// The battery saver; None while it cannot be used (on the charger Windows saves only on battery).
pub fn battery_saver() -> Option<bool> {
    use windows::System::Power::{EnergySaverStatus, PowerManager};
    match PowerManager::EnergySaverStatus().ok()? {
        EnergySaverStatus::On => Some(true),
        EnergySaverStatus::Off => Some(false),
        _ => None,
    }
}

/// The energy saver of Windows (also on a PC without a battery), the battery saver, or on battery at 20 % or less: the
/// lighter drawing comes then.
pub fn saving_energy() -> bool {
    use windows::System::Power::{EnergySaverStatus, PowerManager};
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    if PowerManager::EnergySaverStatus().is_ok_and(|s| s == EnergySaverStatus::On) {
        return true;
    }
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: a local struct.
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return false;
    }
    let battery = s.BatteryFlag != 128 && s.BatteryLifePercent != 255;
    battery && (s.SystemStatusFlag == 1 || s.ACLineStatus != 1 && s.BatteryLifePercent <= 20)
}

/// Graphics drivers of the old model (WDDM 1.x, version below 20): the transparent windows were black on them, so the
/// lighter drawing is used instead.
pub fn legacy_gpu() -> bool {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyW, RegOpenKeyExW,
    };
    const CLASS: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut key = HKEY::default();
    // SAFETY: the key is closed at the end; the buffers pass their lengths.
    unsafe {
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(CLASS),
            None,
            KEY_READ,
            &mut key,
        )
        .is_err()
        {
            return false;
        }
        let mut majors = vec![];
        for i in 0.. {
            let mut name = [0u16; 64];
            if RegEnumKeyW(key, i, Some(&mut name)).is_err() {
                break;
            }
            let len = name.iter().position(|&c| c == 0).unwrap_or(0);
            let sub = String::from_utf16_lossy(&name[..len]);
            if sub.is_empty() || !sub.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let mut text = [0u16; 64];
            let mut size = (text.len() * 2) as u32;
            let read = RegGetValueW(
                key,
                &HSTRING::from(sub),
                w!("DriverVersion"),
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&mut size),
            );
            if read.is_ok() {
                let len = text.iter().position(|&c| c == 0).unwrap_or(0);
                let version = String::from_utf16_lossy(&text[..len]);
                majors.push(
                    version
                        .split('.')
                        .next()
                        .and_then(|m| m.parse::<u32>().ok())
                        .unwrap_or(99),
                );
            }
        }
        let _ = RegCloseKey(key);
        !majors.is_empty() && majors.iter().all(|&m| m < 20)
    }
}

fn powercfg(args: &str) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("powercfg.exe")
        .args(args.split(' '))
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// The battery level at which the saver starts: 100 % turns it on now, the level before turns it off. Waits for
/// powercfg: not on the thread of the windows.
pub fn set_battery_saver(on: bool, previous: &mut u32) {
    const THRESHOLD: &str = "ESBATTTHRESHOLD";
    if on {
        // "Current DC Power Setting Index: 0x00000014": the last hex number of the output
        let text = powercfg(&format!(
            "/query SCHEME_CURRENT SUB_ENERGYSAVER {THRESHOLD}"
        ));
        let last = text
            .rsplit("0x")
            .next()
            .and_then(|h| u32::from_str_radix(h.get(..8)?, 16).ok());
        if let Some(now) = last.filter(|&n| n < 100) {
            *previous = now;
        }
    }
    let level = if on { 100 } else { (*previous).min(99) };
    powercfg(&format!(
        "/setdcvalueindex SCHEME_CURRENT SUB_ENERGYSAVER {THRESHOLD} {level}"
    ));
    // applies it right away
    powercfg("/setactive SCHEME_CURRENT");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_light_switches_its_blob() {
        let mut off = vec![0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06];
        off.extend([
            0x90, 0xB5, 0x81, 0xC6, 0x06, 0x2A, 0x2B, 0x0E, 0x13, 0x43, 0x42, 0x01, 0x00,
        ]);
        off.extend([0xD0, 0x0A, 0x02, 0xC6, 0x14, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(night_state(&off), Some(false));
        let on = night_switched(&off, true).unwrap();
        assert_eq!(night_state(&on), Some(true));
        assert_eq!(on.len(), off.len() + 2);
        assert_eq!(&on[23..25], &[0x10, 0x00]);
        // the timestamp moved on
        assert_eq!(on[10], 0x91);
        assert_eq!(night_switched(&on, true), None);
        let back = night_switched(&on, false).unwrap();
        assert_eq!(night_state(&back), Some(false));
        assert_eq!(back.len(), off.len());
        assert_eq!(night_state(&[0; 10]), None);
    }

    #[test]
    fn the_states_can_be_read() {
        eprintln!(
            "airplane {:?}, night light {:?}, saver {:?}, saving {}, legacy {}",
            airplane(),
            night_light(),
            battery_saver(),
            saving_energy(),
            legacy_gpu()
        );
    }
}
