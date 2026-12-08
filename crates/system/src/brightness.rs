//! Display brightness for the control center: the built-in display (laptops, tablets) through WMI, external monitors
//! through DDC/CI when the monitor allows it. Everything here is slow: not on the thread of the windows.

use std::sync::Mutex;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::System::Com::*;
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VARIANT, VariantToUInt32};
use windows::Win32::System::Wmi::*;
use windows::core::{BOOL, BSTR, Result, w};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    None,
    Wmi,
    Ddc,
}

/// One command at a time (DDC/CI is a slow bus), and the kind found by the last reading.
static GATE: Mutex<Kind> = Mutex::new(Kind::None);

/// "Change brightness automatically when lighting changes" (a setting of the power plan), for the power source now; None
/// without a light sensor, as in the settings of Windows.
pub fn auto() -> Option<bool> {
    use windows::Devices::Sensors::LightSensor;
    use windows::Win32::System::Power::{PowerReadACValueIndex, PowerReadDCValueIndex};
    LightSensor::GetDefault().ok()?;
    let scheme = active_scheme()?;
    let mut value = 0u32;
    // SAFETY: local values.
    // the two calls give their result in two kinds
    let read = unsafe {
        if crate::on_battery() {
            PowerReadDCValueIndex(
                None,
                Some(&scheme),
                Some(&SUB_VIDEO),
                Some(&ADAPTIVE),
                &mut value,
            ) == 0
        } else {
            PowerReadACValueIndex(
                None,
                Some(&scheme),
                Some(&SUB_VIDEO),
                Some(&ADAPTIVE),
                &mut value,
            )
            .is_ok()
        }
    };
    Some(read && value != 0)
}

/// For both power sources, as the switch in the settings of Windows; the plan is applied at once.
pub fn set_auto(on: bool) {
    use windows::Win32::System::Power::{
        PowerSetActiveScheme, PowerWriteACValueIndex, PowerWriteDCValueIndex,
    };
    let Some(scheme) = active_scheme() else {
        return;
    };
    let value = u32::from(on);
    // SAFETY: local values.
    unsafe {
        let _ = PowerWriteACValueIndex(None, &scheme, Some(&SUB_VIDEO), Some(&ADAPTIVE), value);
        let _ = PowerWriteDCValueIndex(None, &scheme, Some(&SUB_VIDEO), Some(&ADAPTIVE), value);
        let _ = PowerSetActiveScheme(None, Some(&scheme));
    }
}

const SUB_VIDEO: windows::core::GUID =
    windows::core::GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99);
const ADAPTIVE: windows::core::GUID =
    windows::core::GUID::from_u128(0xfbd9aa66_9553_4097_ba44_ed6e9d65eab8);

fn active_scheme() -> Option<windows::core::GUID> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::System::Power::PowerGetActiveScheme;
    let mut p = std::ptr::null_mut();
    // SAFETY: Windows gives memory with the GUID, freed here.
    unsafe {
        if PowerGetActiveScheme(None, &mut p).is_err() || p.is_null() {
            return None;
        }
        let scheme = *p;
        let _ = LocalFree(Some(HLOCAL(p.cast())));
        Some(scheme)
    }
}

/// The brightness in percent; None when no display can be set.
pub fn get() -> Option<u8> {
    let mut kind = GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _com = Com::new();
    if let Some(level) = wmi_get() {
        *kind = Kind::Wmi;
        return Some(level);
    }
    if let Some(level) = ddc_get() {
        *kind = Kind::Ddc;
        return Some(level);
    }
    *kind = Kind::None;
    None
}

/// On the displays found by the last `get`.
pub fn set(percent: u8) {
    let percent = percent.min(100);
    let kind = GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _com = Com::new();
    match *kind {
        Kind::Wmi => {
            let _ = wmi_set(percent);
        }
        Kind::Ddc => ddc_set(percent),
        Kind::None => {}
    }
}

/// COM for this thread while it lives.
struct Com(bool);

impl Com {
    fn new() -> Com {
        // SAFETY: paired with CoUninitialize when it worked.
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: after a CoInitializeEx that worked on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn wmi() -> Result<IWbemServices> {
    wmi_at("root\\WMI")
}

/// A namespace of WMI ("root\\SecurityCenter2").
pub(crate) fn wmi_at(namespace: &str) -> Result<IWbemServices> {
    // SAFETY: COM calls on live objects.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let empty = BSTR::new();
        let server = locator.ConnectServer(
            &BSTR::from(namespace),
            &empty,
            &empty,
            &empty,
            0,
            &empty,
            None,
        )?;
        CoSetProxyBlanket(
            &server,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(server)
    }
}

pub(crate) fn query(server: &IWbemServices, wql: &str) -> Result<Vec<IWbemClassObject>> {
    let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
    // SAFETY: COM calls on live objects.
    unsafe {
        let rows = server.ExecQuery(&BSTR::from("WQL"), &BSTR::from(wql), flags, None)?;
        let mut all = vec![];
        loop {
            let mut row = [None];
            let mut n = 0;
            if rows.Next(WBEM_INFINITE, &mut row, &mut n).is_err() || n == 0 {
                break;
            }
            all.extend(row[0].take());
        }
        Ok(all)
    }
}

fn wmi_get() -> Option<u8> {
    let server = wmi().ok()?;
    let row = query(
        &server,
        "SELECT CurrentBrightness FROM WmiMonitorBrightness",
    )
    .ok()?;
    let mut value = VARIANT::default();
    // SAFETY: COM calls on a live object with a local variant.
    unsafe {
        row.first()?
            .Get(w!("CurrentBrightness"), 0, &mut value, None, None)
            .ok()?;
        VariantToUInt32(&value).ok().map(|v| v.min(100) as u8)
    }
}

fn wmi_set(percent: u8) -> Result<()> {
    let server = wmi()?;
    // SAFETY: COM calls on live objects with local variants.
    unsafe {
        let mut class = None;
        server.GetObject(
            &BSTR::from("WmiMonitorBrightnessMethods"),
            WBEM_GENERIC_FLAG_TYPE(0),
            None,
            Some(&mut class),
            None,
        )?;
        let class = class.ok_or_else(windows::core::Error::empty)?;
        let mut input = None;
        class.GetMethod(w!("WmiSetBrightness"), 0, &mut input, std::ptr::null_mut())?;
        let input = input.ok_or_else(windows::core::Error::empty)?;
        for row in query(&server, "SELECT * FROM WmiMonitorBrightnessMethods")? {
            let mut path = VARIANT::default();
            row.Get(w!("__PATH"), 0, &mut path, None, None)?;
            let path = BSTR::try_from(&path)?;
            let params = input.SpawnInstance(0)?;
            params.Put(w!("Timeout"), 0, &VARIANT::from(1i32), 0)?;
            params.Put(w!("Brightness"), 0, &VARIANT::from(percent), 0)?;
            server.ExecMethod(
                &path,
                &BSTR::from("WmiSetBrightness"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                &params,
                None,
                None,
            )?;
        }
    }
    Ok(())
}

unsafe extern "system" fn add_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    all: LPARAM,
) -> BOOL {
    // SAFETY: the list passed by `ddc` lives during the call of EnumDisplayMonitors.
    unsafe { (*(all.0 as *mut Vec<HMONITOR>)).push(monitor) };
    BOOL(1)
}

/// `act` for each physical monitor that answers brightness requests, with its handle, least, now and most; false stops.
fn ddc(mut act: impl FnMut(windows::Win32::Foundation::HANDLE, u32, u32, u32) -> bool) {
    let mut monitors: Vec<HMONITOR> = vec![];
    // SAFETY: the list lives during the call; the physical monitors are destroyed after their use.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(add_monitor),
            LPARAM(&raw mut monitors as isize),
        );
        for monitor in monitors {
            let mut n = 0;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut n).is_err() || n == 0 {
                continue;
            }
            let mut physical = vec![PHYSICAL_MONITOR::default(); n as usize];
            if GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical).is_err() {
                continue;
            }
            let mut go_on = true;
            for m in &physical {
                let (mut least, mut now, mut most) = (0, 0, 0);
                if GetMonitorBrightness(m.hPhysicalMonitor, &mut least, &mut now, &mut most) != 0
                    && most > least
                    && !act(m.hPhysicalMonitor, least, now, most)
                {
                    go_on = false;
                    break;
                }
            }
            let _ = DestroyPhysicalMonitors(&physical);
            if !go_on {
                return;
            }
        }
    }
}

fn ddc_get() -> Option<u8> {
    let mut level = None;
    ddc(|_, least, now, most| {
        level = Some(((now - least) as f64 * 100.0 / (most - least) as f64).round() as u8);
        // the first monitor is enough
        false
    });
    level
}

fn ddc_set(percent: u8) {
    ddc(|monitor, least, _, most| {
        let value = least as f64 + (most - least) as f64 * f64::from(percent) / 100.0;
        // SAFETY: a physical monitor that lives during the call.
        unsafe { SetMonitorBrightness(monitor, value.round() as u32) };
        true
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn reading_does_not_fail() {
        // a desktop PC may have no display to set
        if let Some(level) = super::get() {
            assert!(level <= 100);
        }
    }
}
