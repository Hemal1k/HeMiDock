//! "Uninstall" of an app in Start, like the Start menu of Windows (`AppUninstall` of the original): a Store app is
//! removed for this user (after a question), a classic program runs its own uninstaller (found in the Uninstall keys of
//! the registry by its folder or icon); a program without one opens Installed apps of Settings.

use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::PackageManager;
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PCWSTR};

/// The package family of a Store app: `shell:AppsFolder\Family!App` → Family; None for other keys.
pub fn family(key: &str) -> Option<String> {
    let lower = key.to_lowercase();
    if !lower.starts_with(r"shell:appsfolder\") {
        return None;
    }
    let id = &key[key.rfind('\\')? + 1..];
    let bang = id.find('!')?;
    (bang > 0 && !id.starts_with('{')).then(|| id[..bang].to_string())
}

fn package(family: &str) -> Option<windows::ApplicationModel::Package> {
    let manager = PackageManager::new().ok()?;
    let found = manager
        .FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(family))
        .ok()?;
    found.First().ok()?.find(|_| true)
}

/// A Store app that Windows lets remove: not a part of the system, not a framework.
pub fn removable(key: &str) -> bool {
    let Some(p) = family(key).and_then(|f| package(&f)) else {
        return false;
    };
    let system = p
        .SignatureKind()
        .is_ok_and(|k| k == PackageSignatureKind::System);
    let framework = p.IsFramework().unwrap_or(true);
    !system && !framework
}

/// Removes the Store app for this user (waits for Windows: not on the thread of the windows; Windows shows no window).
pub fn remove(key: &str) -> bool {
    let Some(p) = family(key).and_then(|f| package(&f)) else {
        return false;
    };
    let Ok(full) = p.Id().and_then(|id| id.FullName()) else {
        return false;
    };
    let Ok(manager) = PackageManager::new() else {
        return false;
    };
    manager
        .RemovePackageAsync(&full)
        .and_then(|op| op.join())
        .is_ok()
}

/// `"C:\x\unins000.exe" /a`, `C:\x\uninstall.exe /a` or `MsiExec.exe /X{…}`: the program and its arguments.
pub fn split(command: &str) -> (String, String) {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"')
        && let Some(end) = rest.find('"')
    {
        return (rest[..end].to_string(), rest[end + 1..].trim().to_string());
    }
    if let Some(exe) = command.to_lowercase().find(".exe") {
        return (
            command[..exe + 4].to_string(),
            command[exe + 4..].trim().to_string(),
        );
    }
    match command.split_once(' ') {
        Some((file, args)) => (file.to_string(), args.to_string()),
        None => (command.to_string(), String::new()),
    }
}

/// A value of text of a key, None when it is not there.
fn text(key: HKEY, name: &str) -> Option<String> {
    let mut buffer = vec![0u16; 2048];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: the buffer passes its size in bytes.
    let r = unsafe {
        RegGetValueW(
            key,
            PCWSTR::null(),
            &HSTRING::from(name),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    r.is_ok().then(|| {
        let len = (size as usize / 2).saturating_sub(1).min(buffer.len());
        String::from_utf16_lossy(&buffer[..len])
    })
}

fn number(key: HKEY, name: &str) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4;
    // SAFETY: a local value with its size.
    let r = unsafe {
        RegGetValueW(
            key,
            PCWSTR::null(),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    r.is_ok().then_some(value)
}

/// The UninstallString of the program whose folder holds the file (the deepest folder wins) or whose icon is the file.
pub fn find_uninstaller(exe: &str) -> Option<String> {
    let exe = exe.to_lowercase();
    let (mut best, mut best_length) = (None, 0);
    let roots = [
        (HKEY_CURRENT_USER, KEY_READ),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
    ];
    for (hive, access) in roots {
        let mut root = HKEY::default();
        let path = windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall");
        // SAFETY: the key is closed below.
        if unsafe { RegOpenKeyExW(hive, path, None, access, &mut root) }.is_err() {
            continue;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            // SAFETY: the buffer passes its length.
            let r = unsafe {
                RegEnumKeyExW(
                    root,
                    i,
                    Some(windows::core::PWSTR(name.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if r.is_err() {
                break;
            }
            let mut app = HKEY::default();
            // SAFETY: the name ends with 0 in the buffer; the key is closed below.
            if unsafe { RegOpenKeyExW(root, PCWSTR(name.as_ptr()), None, access, &mut app) }
                .is_err()
            {
                continue;
            }
            let found = (|| {
                let command = text(app, "UninstallString").filter(|c| !c.trim().is_empty())?;
                if number(app, "SystemComponent") == Some(1) {
                    return None;
                }
                let icon = text(app, "DisplayIcon").map(|i| {
                    let file = i.split(',').next().unwrap_or_default();
                    file.trim_matches(|c| c == '"' || c == ' ').to_lowercase()
                });
                if icon.as_deref() == Some(exe.as_str()) {
                    return Some((command, usize::MAX));
                }
                let folder = text(app, "InstallLocation")?;
                let folder = folder
                    .trim_matches(|c| c == '"' || c == ' ')
                    .trim_end_matches('\\')
                    .to_lowercase();
                // not a whole drive
                (folder.len() > 3 && exe.starts_with(&format!("{folder}\\")))
                    .then_some((command, folder.len()))
            })();
            // SAFETY: opened above.
            let _ = unsafe { RegCloseKey(app) };
            if let Some((command, length)) = found
                && length > best_length
            {
                best = Some(command);
                best_length = length;
            }
        }
        // SAFETY: opened above.
        let _ = unsafe { RegCloseKey(root) };
        if best_length == usize::MAX {
            break;
        }
    }
    best
}

/// Runs the uninstaller of a classic program (its manifest asks for the administrator itself), or opens Installed apps
/// when none is found.
pub fn run_uninstaller(exe: Option<&str>) {
    match exe.and_then(find_uninstaller) {
        Some(command) => {
            let (file, args) = split(&command);
            crate::programs::open(&file, &args, false);
        }
        None => crate::programs::open("ms-settings:appsfeatures", "", false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_of_uninstallers() {
        let s = |c: &str| split(c);
        assert_eq!(
            s(r#""C:\x\unins000.exe" /SILENT"#),
            (r"C:\x\unins000.exe".into(), "/SILENT".into())
        );
        assert_eq!(
            s(r"C:\x y\uninstall.exe /a"),
            (r"C:\x y\uninstall.exe".into(), "/a".into())
        );
        assert_eq!(
            s("MsiExec.exe /X{1234}"),
            ("MsiExec.exe".into(), "/X{1234}".into())
        );
        assert_eq!(s("rundll32 x,y"), ("rundll32".into(), "x,y".into()));
    }

    #[test]
    fn families_of_store_apps() {
        let key = r"shell:AppsFolder\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        assert_eq!(
            family(key).as_deref(),
            Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe")
        );
        assert_eq!(
            family(r"shell:AppsFolder\{6D809377-6AF0-444B-8957-A3773F02200E}\x.exe"),
            None
        );
        assert_eq!(family(r"C:\x\app.exe"), None);
    }

    #[test]
    fn the_calculator_is_found_and_the_system_is_not_removable() {
        // only read: nothing is removed
        let key = r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
        assert!(!removable(key));
    }
}
