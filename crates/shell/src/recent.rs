//! Recent files of an app for the menu of its icon (like the jump list of the taskbar): the newest files of the Recent
//! folder of Windows that open with this app by default.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, PCWSTR, w};

/// A file and the program that opens it.
type Found = Vec<(String, String)>;

#[derive(Default)]
struct Kept {
    files: Found,
    at: Option<Instant>,
}

/// Read in the background: resolving the shortcuts takes time, the menu opens at once with the last reading.
#[derive(Clone, Default)]
pub struct Recent {
    kept: Arc<Mutex<Kept>>,
    reading: Arc<AtomicBool>,
}

/// The program that opens files of this type, with its full path.
fn program_for(extension: &str) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut size = b.len() as u32;
    let extension = HSTRING::from(extension);
    // SAFETY: the buffer passes its length.
    unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            PCWSTR(extension.as_ptr()),
            w!("open"),
            Some(windows::core::PWSTR(b.as_mut_ptr())),
            &mut size,
        )
        .ok()
        .ok()?;
    }
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    Some(String::from_utf16_lossy(&b[..end]))
}

fn recent_folder() -> Option<PathBuf> {
    // SAFETY: the text from Windows is copied and freed.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Recent, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let path = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        path.map(PathBuf::from)
    }
}

fn read_all() -> Found {
    // SAFETY: the apartment of this thread, which ends after the reading.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let Some(folder) = recent_folder() else {
        return vec![];
    };
    let Ok(entries) = folder.read_dir() else {
        return vec![];
    };
    let mut links: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    links.sort_by_key(|l| std::cmp::Reverse(l.0));
    let mut programs: HashMap<String, Option<String>> = HashMap::new();
    let mut found = vec![];
    for (_, link) in links.into_iter().take(80) {
        let Some(target) = crate::programs::link(&link.to_string_lossy()).target else {
            continue;
        };
        let file = Path::new(&target);
        let Some(extension) = file
            .extension()
            .map(|x| format!(".{}", x.to_string_lossy()))
        else {
            continue;
        };
        if !file.is_file() {
            continue;
        }
        let key = extension.to_lowercase();
        let program = programs
            .entry(key)
            .or_insert_with(|| program_for(&extension));
        if let Some(program) = program {
            found.push((target, program.clone()));
        }
    }
    found
}

/// The newest shortcuts of the Recent folder with their times, for Start.
pub fn newest(count: usize) -> Vec<(PathBuf, std::time::SystemTime)> {
    let Some(entries) = recent_folder().and_then(|f| f.read_dir().ok()) else {
        return vec![];
    };
    let mut links: Vec<(PathBuf, std::time::SystemTime)> = entries
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
        })
        .filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?)))
        .collect();
    links.sort_by_key(|l| std::cmp::Reverse(l.1));
    links.truncate(count);
    links
}

impl Recent {
    /// Reads again in the background when the last reading is older than 15 s.
    pub fn refresh(&self) {
        let old = {
            let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
            kept.at
                .is_none_or(|at| at.elapsed() > Duration::from_secs(15))
        };
        if !old || self.reading.swap(true, Ordering::SeqCst) {
            return;
        }
        let (kept, reading) = (self.kept.clone(), self.reading.clone());
        std::thread::spawn(move || {
            let files = read_all();
            *kept.lock().unwrap_or_else(PoisonError::into_inner) = Kept {
                files,
                at: Some(Instant::now()),
            };
            reading.store(false, Ordering::SeqCst);
        });
    }

    /// The newest files that open with this program, from the last reading; a new one starts.
    pub fn files(&self, program: &str, count: usize) -> Vec<String> {
        self.refresh();
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let mut files: Vec<String> = vec![];
        for (file, by) in &kept.files {
            let same = |f: &String| f.eq_ignore_ascii_case(file);
            if by.eq_ignore_ascii_case(program) && !files.iter().any(same) {
                files.push(file.clone());
            }
        }
        files.truncate(count);
        files
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_of_file_types() {
        let notepad = program_for(".txt").unwrap_or_default().to_lowercase();
        assert!(notepad.ends_with(".exe"), "{notepad}");
        // the reading of the folder works (it may be empty)
        for (file, program) in read_all() {
            assert!(Path::new(&file).is_file() && program.to_lowercase().ends_with(".exe"));
        }
    }
}
