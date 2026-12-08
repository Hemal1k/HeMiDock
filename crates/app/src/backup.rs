//! Backups of the settings (SettingsBackup of the original): copies of the files of the settings before an import,
//! a reset or after an update, the newest five kept, in `Backup\Config` beside the folder of the settings.

use std::path::{Path, PathBuf};

const FILES: [&str; 5] = [
    "settings.json",
    "pinned.json",
    "startpins.json",
    "startpins-own.json",
    "tray.json",
];
const KEEP: usize = 5;

/// `Backup\Config` beside the folder of the settings (the test copy: `testdata\Backup\Config`).
pub fn root(folder: &Path) -> PathBuf {
    folder
        .parent()
        .unwrap_or(folder)
        .join("Backup")
        .join("Config")
}

/// The name of a backup made now, as the original: `yyyyMMdd-HHmmss-fff`, sorting by time.
fn stamp() -> String {
    let t = crate::clock::now();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

fn backups(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs.reverse();
    dirs
}

/// Saves the current files of the settings.
pub fn save(folder: &Path, reason: &str) {
    save_as(folder, &root(folder), &stamp(), reason);
}

fn save_as(folder: &Path, root: &Path, name: &str, reason: &str) {
    let dir = root.join(name);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        crate::diag::error("backup", &e.to_string());
        return;
    }
    for file in FILES {
        let from = folder.join(file);
        if from.exists()
            && let Err(e) = std::fs::copy(&from, dir.join(file))
        {
            eprintln!("backup {file}: {e}");
        }
    }
    for old in backups(root).into_iter().skip(KEEP) {
        let _ = std::fs::remove_dir_all(old);
    }
    crate::diag::error("backup", reason);
}

/// When the newest backup was made: its name, `yyyyMMdd-HHmmss-fff`.
pub fn newest(folder: &Path) -> Option<String> {
    let dir = backups(&root(folder)).into_iter().next()?;
    Some(dir.file_name()?.to_string_lossy().into_owned())
}

/// "5. 12. 2026 18:05" of a backup's name.
pub fn when(name: &str) -> String {
    let d = |a: usize, b: usize| {
        name.get(a..b)
            .and_then(|t| t.parse::<u32>().ok())
            .unwrap_or(0)
    };
    format!(
        "{}. {}. {} {}:{:02}",
        d(6, 8),
        d(4, 6),
        d(0, 4),
        d(9, 11),
        d(11, 13)
    )
}

/// Once after an update (`last-version.txt`): the settings of the previous version are kept.
pub fn after_update(folder: &Path) {
    let mark = folder.join("last-version.txt");
    let now = env!("CARGO_PKG_VERSION");
    let last = std::fs::read_to_string(&mark).ok();
    if last.as_deref() == Some(now) {
        return;
    }
    if let Some(last) = last {
        save(folder, &format!("update from {last}"));
    } else if logic::brand::PRODUCTION && folder.join("settings.json").exists() {
        // the first start after the original: its settings are kept before anything is written
        save(folder, "before the first start");
    }
    if let Err(e) = std::fs::write(&mark, now) {
        crate::diag::error("last-version.txt", &e.to_string());
    }
}

/// Back to the newest backup; the state until now becomes a backup itself, so this can be undone the same way.
pub fn restore_newest(folder: &Path) -> bool {
    restore_from(folder, &root(folder), &stamp())
}

fn restore_from(folder: &Path, root: &Path, now: &str) -> bool {
    let Some(dir) = backups(root).into_iter().next() else {
        return false;
    };
    let read: Vec<(&str, Option<Vec<u8>>)> = FILES
        .iter()
        .map(|f| (*f, std::fs::read(dir.join(f)).ok()))
        .collect();
    if std::fs::remove_dir_all(&dir).is_err() {
        return false;
    }
    save_as(folder, root, now, "before restoring");
    for (file, bytes) in read {
        let to = folder.join(file);
        let done = match bytes {
            Some(b) => std::fs::write(&to, b),
            None if to.exists() => std::fs::remove_file(&to),
            None => Ok(()),
        };
        if let Err(e) = done {
            eprintln!("restore {file}: {e}");
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_kept_and_restored() {
        let base = std::env::temp_dir().join(format!("hemidockrs-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let folder = base.join("config");
        std::fs::create_dir_all(&folder).unwrap();
        let root = root(&folder);
        assert_eq!(root, base.join("Backup").join("Config"));
        std::fs::write(folder.join("settings.json"), "one").unwrap();
        for i in 0..7 {
            save_as(&folder, &root, &format!("20261205-1200{i:02}-000"), "test");
        }
        assert_eq!(backups(&root).len(), KEEP);
        assert_eq!(newest(&folder).as_deref(), Some("20261205-120006-000"));
        assert_eq!(when("20261205-180559-000"), "5. 12. 2026 18:05");
        std::fs::write(folder.join("settings.json"), "two").unwrap();
        std::fs::write(folder.join("tray.json"), "[]").unwrap();
        assert!(restore_from(&folder, &root, "20261205-130000-000"));
        assert_eq!(
            std::fs::read_to_string(folder.join("settings.json")).unwrap(),
            "one"
        );
        assert!(!folder.join("tray.json").exists());
        // the state before restoring is the newest backup now
        let back = root.join("20261205-130000-000");
        assert_eq!(
            std::fs::read_to_string(back.join("settings.json")).unwrap(),
            "two"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
