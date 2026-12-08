//! Removable drives (`RemovableDrives` of the original): USB sticks, cards and outer disks with their volumes, and
//! ejecting a device safely through the shell, as "Eject" in Explorer does.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW,
    GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, CMINVOKECOMMANDINFO, IContextMenu, IShellItem, SHCreateItemFromParsingName,
};
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu};
use windows::core::{HSTRING, PCSTR, PCWSTR};

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x2D_1400;
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x2D_1080;
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_CDROM: u32 = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    /// "E:\".
    pub root: String,
    /// "STICK (E:)", or "E:" without a label.
    pub label: String,
    /// Free bytes, None when it cannot be asked.
    pub free: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub number: i64,
    pub name: String,
    pub volumes: Vec<Volume>,
}

struct Asked {
    bus: u32,
    name: String,
    number: Option<u32>,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn read_u32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// The bus (USB 7, FireWire 4, SD 12, MMC 13), name and number of the device of a volume ("E:").
fn ask(letter: &str) -> Option<Asked> {
    let name = HSTRING::from(format!(r"\\.\{letter}"));
    // SAFETY: no access asked, only the questions below; the handle is closed at the end.
    let h: HANDLE = unsafe {
        CreateFileW(
            &name,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()?;
    let mut out = [0u8; 1024];
    // StorageDeviceProperty, PropertyStandardQuery
    let query = [0u8; 12];
    // SAFETY: the buffers live through the calls.
    let asked = unsafe {
        DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(query.as_ptr().cast()),
            12,
            Some(out.as_mut_ptr().cast()),
            out.len() as u32,
            None,
            None,
        )
    };
    let result = asked.ok().map(|()| {
        let text = |at: usize| {
            let off = read_u32(&out, at) as usize;
            if off == 0 || off >= out.len() {
                return String::new();
            }
            let end = out[off..]
                .iter()
                .position(|b| *b == 0)
                .map_or(out.len(), |e| off + e);
            String::from_utf8_lossy(&out[off..end]).trim().to_string()
        };
        let mut number = [0u8; 12];
        // SAFETY: as above.
        let has_number = unsafe {
            DeviceIoControl(
                h,
                IOCTL_STORAGE_GET_DEVICE_NUMBER,
                None,
                0,
                Some(number.as_mut_ptr().cast()),
                12,
                None,
                None,
            )
        }
        .is_ok();
        Asked {
            bus: read_u32(&out, 28),
            name: format!("{} {}", text(12), text(16)).trim().to_string(),
            number: has_number.then(|| read_u32(&number, 4)),
        }
    });
    // SAFETY: opened above.
    let _ = unsafe { CloseHandle(h) };
    result
}

/// The label and whether the volume is ready (a card reader without a card is not).
fn label(root: &str) -> Option<String> {
    let mut name = [0u16; 261];
    let root = wide(root);
    // SAFETY: the buffer lives through the call.
    unsafe {
        GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            Some(&mut name),
            None,
            None,
            None,
            None,
        )
    }
    .ok()?;
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..end]))
}

fn free(root: &str) -> Option<u64> {
    let root = wide(root);
    let mut free = 0u64;
    // SAFETY: plain call.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// The drive of Windows ("C:\"), never offered.
fn system_root() -> String {
    let mut buf = [0u16; 260];
    // SAFETY: the buffer lives through the call.
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    String::from_utf16_lossy(&buf[..n.min(3)])
}

/// The removable devices connected now, each with its ready volumes.
pub fn now() -> Vec<Device> {
    let mut buf = [0u16; 512];
    // SAFETY: the buffer lives through the call.
    let n = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    let system = system_root();
    let mut list: Vec<Device> = vec![];
    for root in String::from_utf16_lossy(&buf[..n.min(buf.len())]).split('\0') {
        if root.is_empty() || root.eq_ignore_ascii_case(&system) {
            continue;
        }
        let w = wide(root);
        // SAFETY: plain call.
        let kind = unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) };
        if !matches!(kind, DRIVE_REMOVABLE | DRIVE_FIXED | DRIVE_CDROM) {
            continue;
        }
        let Some(name) = label(root) else {
            continue;
        };
        let letter = root.trim_end_matches('\\');
        let asked = ask(letter);
        // an inner disk
        if kind != DRIVE_REMOVABLE
            && !asked
                .as_ref()
                .is_some_and(|a| matches!(a.bus, 4 | 7 | 12 | 13))
        {
            continue;
        }
        let label = if name.trim().is_empty() {
            letter.to_string()
        } else {
            format!("{name} ({letter})")
        };
        let number = asked.as_ref().and_then(|a| a.number).map(i64::from);
        let volume = Volume {
            root: root.to_string(),
            label: label.clone(),
            free: free(root),
        };
        if let Some(d) = number.and_then(|n| list.iter_mut().find(|d| d.number == n)) {
            d.volumes.push(volume);
            continue;
        }
        let device_name = asked
            .map(|a| a.name)
            .filter(|n| !n.is_empty())
            .unwrap_or(label);
        let number = number.unwrap_or(-1 - list.len() as i64);
        list.push(Device {
            number,
            name: device_name,
            volumes: vec![volume],
        });
    }
    list
}

/// Safe removal of all volumes of a device, through the verb "Eject" of the shell. Call on a thread with COM.
pub fn eject(device: &Device) {
    for v in &device.volumes {
        if let Err(e) = eject_volume(&v.root) {
            eprintln!("eject {}: {e}", v.root);
        }
    }
}

fn eject_volume(root: &str) -> windows::core::Result<()> {
    // SAFETY: COM calls on objects that live through them; the menu is destroyed at the end.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(root), None)?;
        let menu: IContextMenu = item.BindToHandler(None, &BHID_SFUIObject)?;
        let popup = CreatePopupMenu()?;
        let _ = menu.QueryContextMenu(popup, 0, 1, 0x7FFF, 0);
        let info = CMINVOKECOMMANDINFO {
            cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
            lpVerb: PCSTR(c"eject".as_ptr().cast()),
            nShow: 1,
            ..Default::default()
        };
        let done = menu.InvokeCommand(&info);
        let _ = DestroyMenu(popup);
        done
    }
}

/// "850 MB", "12,4 GB" (a comma as in Czech when `comma`).
pub fn size(bytes: u64, comma: bool) -> String {
    const GB: f64 = (1u64 << 30) as f64;
    const MB: f64 = (1u64 << 20) as f64;
    let b = bytes as f64;
    let text = if b >= GB {
        let v = (b / GB * 10.0).round() / 10.0;
        if v.fract() == 0.0 {
            format!("{v:.0} GB")
        } else {
            format!("{v:.1} GB")
        }
    } else {
        format!("{:.0} MB", b / MB)
    };
    if comma { text.replace('.', ",") } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size(850 << 20, false), "850 MB");
        assert_eq!(size((124u64 << 30) / 10, true), "12,4 GB");
        assert_eq!(size(2u64 << 30, false), "2 GB");
        // the drive of Windows is never among them
        let system = system_root();
        assert!(
            now()
                .iter()
                .all(|d| d.volumes.iter().all(|v| v.root != system))
        );
    }
}
