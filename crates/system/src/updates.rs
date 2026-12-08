//! Updates of Windows waiting for a restart, and shutting down with them installed (`SystemPower` of the original).

use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Shutdown::{
    InitiateShutdownW, SHTDN_REASON_FLAG_PLANNED, SHUTDOWN_ARSO, SHUTDOWN_FLAGS,
    SHUTDOWN_FORCE_OTHERS, SHUTDOWN_INSTALL_UPDATES, SHUTDOWN_POWEROFF, SHUTDOWN_RESTART,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{GUID, HRESULT, IUnknown, Interface, PCWSTR, w};

/// The last reading and when.
static PENDING: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

/// Updates wait for a restart: only the marks of Windows Update itself, which its own power menu goes by
/// (`Orchestrator\ShutdownFlyoutOptions` other than 0, `Auto Update\RebootRequired`). Read again at most every 30 s.
pub fn update_pending() -> bool {
    let mut last = PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, pending)) = *last
        && at.elapsed() < Duration::from_secs(30)
    {
        return pending;
    }
    let pending = read_pending();
    *last = Some((Instant::now(), pending));
    pending
}

fn read_pending() -> bool {
    let mut options = 0u32;
    let mut size = 4u32;
    // SAFETY: a local value with its size; a key only opened and closed.
    unsafe {
        let flyout = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\WindowsUpdate\Orchestrator"),
            w!("ShutdownFlyoutOptions"),
            RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
            None,
            Some((&raw mut options).cast()),
            Some(&mut size),
        );
        if flyout.is_ok() && options != 0 {
            return true;
        }
        let mut key = HKEY::default();
        let opened = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired"
            ),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        );
        if opened.is_ok() {
            let _ = RegCloseKey(key);
            return true;
        }
    }
    false
}

/// The update orchestrator of Windows (not documented; the same calls as Open-Shell and the original).
const ORCHESTRATOR: GUID = GUID::from_u128(0xB91D5831_B1BD_4608_8198_D72E155020F7);
const ORCHESTRATOR_IID: GUID = GUID::from_u128(0x07F3AFAC_7C8A_4CE7_A5E0_3D24EE8A77E0);
/// IUxUpdateManager of Windows 10 and of Windows 11 and the place of SetAndModifyShutdownFlags among their methods.
const UX_MANAGERS: [(GUID, usize); 2] = [
    (GUID::from_u128(0x833EE9A0_2999_432C_8EF2_87A8EC2D748D), 30),
    (GUID::from_u128(0xB96BA95F_9479_4656_B7A1_6F3A69091910), 31),
];

type CreateUxUpdateManager =
    unsafe extern "system" fn(*mut core::ffi::c_void, *mut *mut core::ffi::c_void) -> HRESULT;
type SetAndModifyShutdownFlags =
    unsafe extern "system" fn(*mut core::ffi::c_void, u32, *mut u32) -> HRESULT;

/// The method at `slot` (after the 3 of IUnknown) of a COM object.
///
/// # Safety
/// `object` is a live COM object with at least that many methods.
unsafe fn method<T: Copy>(object: *mut core::ffi::c_void, slot: usize) -> T {
    // SAFETY: as the caller promises; the table of methods is the first field of the object.
    unsafe {
        let table = *(object as *const *const usize);
        let f = *table.add(3 + slot);
        std::mem::transmute_copy(&f)
    }
}

/// Windows installs the prepared updates at a shutdown only when the shutdown was announced to its orchestrator first,
/// as the shutdown of Windows itself does; it may hand back other flags, which are used then.
fn announce_to_updates(flags: u32) -> u32 {
    // SAFETY: COM objects of the orchestrator, used by their own methods and released (IUnknown drops).
    unsafe {
        let Ok(unknown) = CoCreateInstance::<_, IUnknown>(&ORCHESTRATOR, None, CLSCTX_LOCAL_SERVER)
        else {
            return flags;
        };
        let mut orchestrator = std::ptr::null_mut();
        if unknown.query(&ORCHESTRATOR_IID, &mut orchestrator).is_err() || orchestrator.is_null() {
            return flags;
        }
        let orchestrator = IUnknown::from_raw(orchestrator);
        let create: CreateUxUpdateManager = method(orchestrator.as_raw(), 3);
        let mut manager = std::ptr::null_mut();
        if create(orchestrator.as_raw(), &mut manager).is_err() || manager.is_null() {
            return flags;
        }
        let manager = IUnknown::from_raw(manager);
        for (iid, slot) in UX_MANAGERS {
            let mut ux = std::ptr::null_mut();
            if manager.query(&iid, &mut ux).is_err() || ux.is_null() {
                continue;
            }
            let ux = IUnknown::from_raw(ux);
            let set: SetAndModifyShutdownFlags = method(ux.as_raw(), slot);
            let mut changed = 0u32;
            let hr = set(ux.as_raw(), flags, &mut changed);
            return if hr.is_ok() { changed } else { flags };
        }
        flags
    }
}

/// The right to shut down, for this process.
fn allow_shutdown() {
    // SAFETY: the own token, a local structure, the handle closed.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return;
        }
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(PCWSTR::null(), w!("SeShutdownPrivilege"), &mut luid).is_ok() {
            let p = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let _ = AdjustTokenPrivileges(token, false, Some(&p), 0, None, None);
        }
        let _ = CloseHandle(token);
    }
}

/// Shuts down or restarts Windows; with `update` the waiting updates are installed first. Without the right to shut
/// down `shutdown.exe` does it (without the updates).
pub fn shut_down(restart: bool, update: bool) {
    allow_shutdown();
    let mut flags = if restart {
        SHUTDOWN_RESTART
    } else {
        SHUTDOWN_POWEROFF
    }
    .0 | SHUTDOWN_FORCE_OTHERS.0
        | SHUTDOWN_ARSO.0;
    if update {
        flags |= SHUTDOWN_INSTALL_UPDATES.0;
    }
    let flags = announce_to_updates(flags);
    // SAFETY: plain values.
    let result = unsafe {
        InitiateShutdownW(
            PCWSTR::null(),
            PCWSTR::null(),
            0,
            SHUTDOWN_FLAGS(flags),
            SHTDN_REASON_FLAG_PLANNED,
        )
    };
    if result != 0 {
        let args = if restart {
            ["/r", "/t", "0"]
        } else {
            ["/s", "/t", "0"]
        };
        crate::power::shutdown_exe(&args);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_marks_can_be_read() {
        // only reads the registry; either answer is right
        let first = super::update_pending();
        assert_eq!(super::update_pending(), first);
    }
}
