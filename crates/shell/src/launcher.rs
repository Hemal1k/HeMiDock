//! HeMi Launcher: the new versions of the HeMi apps it found (`HeMiLauncher` of the original). Only read; the launcher
//! itself shows and installs them.

use windows::Win32::System::Registry::*;
use windows::core::w;

/// The exe of the launcher (it writes where it is at each start); None when it is not there any more.
pub fn exe() -> Option<String> {
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: the buffer passes its size in bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\HeMi\HeMiLauncher"),
            w!("Path"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if read.is_err() {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buffer.len());
    let path = String::from_utf16_lossy(&buffer[..len]);
    let p = std::path::Path::new(&path);
    let named = p
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("HeMiLauncher.exe"));
    (p.is_absolute() && named && p.is_file()).then_some(path)
}

/// Its list of updates: 1.8.0+ in its Config folder, 1.7 in AppData, older ones in LocalAppData.
fn updates_file() -> Option<std::path::PathBuf> {
    let roaming = std::env::var_os("APPDATA").map(std::path::PathBuf::from)?;
    let launcher = roaming.join("HeMi").join("HeMiLauncher");
    let local = std::env::var_os("LOCALAPPDATA")
        .map(|l| std::path::PathBuf::from(l).join(r"HeMi\HeMiLauncher\updates.txt"));
    [
        Some(launcher.join(r"Config\updates.txt")),
        Some(launcher.join("updates.txt")),
        local,
    ]
    .into_iter()
    .flatten()
    .find(|p| p.is_file())
}

/// "HeMiPix 1.1.0" for each line "id version".
pub fn parse(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let (id, version) = line.trim().split_once(' ')?;
            let name = match id {
                "HeMiDark" => "HeMi Dark",
                "HeMiLauncher" => "HeMi Launcher",
                id => id,
            };
            let version = version.trim();
            (!id.is_empty() && !version.is_empty()).then(|| format!("{name} {version}"))
        })
        .collect()
}

/// The apps with a new version, as the launcher found them; empty without the launcher.
pub fn updates() -> Vec<String> {
    if exe().is_none() {
        return vec![];
    }
    updates_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map_or(vec![], |text| parse(&text))
}

/// Opens the launcher (the running one comes to the front) and lets it look for updates.
pub fn open() {
    if let Some(exe) = exe() {
        crate::programs::open(&exe, "--check", false);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lines_of_the_launcher() {
        let found = super::parse("HeMiPix 1.1.0\nHeMiDark  2.0\nbad\n\nHeMiLauncher 1.9.1\n");
        assert_eq!(
            found,
            ["HeMiPix 1.1.0", "HeMi Dark 2.0", "HeMi Launcher 1.9.1"]
        );
    }
}
