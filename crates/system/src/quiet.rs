//! Do not disturb. Windows has no public way to it, this is what its own settings use.

use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows_core::{
    GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR, Result, interface,
};

#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: IUnknown {
    unsafe fn selected(&self, id: *mut PWSTR) -> HRESULT;
    unsafe fn select(&self, id: PCWSTR) -> HRESULT;
}

const SETTINGS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
const OFF: &str = "Microsoft.QuietHoursProfile.Unrestricted";
const ON: &str = "Microsoft.QuietHoursProfile.PriorityOnly";

fn settings() -> Result<IQuietHoursSettings> {
    // SAFETY: a plain call.
    unsafe { CoCreateInstance(&SETTINGS, None, CLSCTX_ALL) }
}

pub fn is_on() -> bool {
    let mut id = PWSTR::null();
    let Ok(s) = settings() else {
        return false;
    };
    // SAFETY: a local pointer; the text is freed after it is read.
    unsafe {
        if s.selected(&mut id).is_err() || id.is_null() {
            return false;
        }
        let on = id.to_string().is_ok_and(|id| id != OFF);
        CoTaskMemFree(Some(id.0.cast()));
        on
    }
}

pub fn set(on: bool) -> Result<()> {
    let id = HSTRING::from(if on { ON } else { OFF });
    // SAFETY: the text lives through the call.
    unsafe { settings()?.select(PCWSTR(id.as_ptr())) }.ok()
}
