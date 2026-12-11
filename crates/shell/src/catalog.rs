//! All installed apps: the Applications folder of Windows (`shell:AppsFolder`), programs installed without a shortcut,
//! and the folders of Start.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, PWSTR, Result};

/// An app as Start shows it. `key` is `shell:AppsFolder\…` or a program file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct App {
    pub name: String,
    pub key: String,
    /// Only for classic programs.
    pub exe: Option<String>,
}

impl App {
    /// The key of a pin of the dock: a program matches the key of its running window.
    pub fn pin_key(&self) -> &str {
        self.exe.as_deref().unwrap_or(&self.key)
    }
}

/// A folder of Start with the apps in it, shown as one item.
#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    pub apps: Vec<App>,
}

const SKIP_EXTENSIONS: [&str; 13] = [
    ".url", ".chm", ".pdf", ".htm", ".html", ".txt", ".rtf", ".hlp", ".xml", ".md", ".ini", ".doc",
    ".docx",
];
/// Apps of Windows that are no apps to open (Click to Do opens over the screen by its key).
const HIDDEN_APPS: [&str; 1] = ["!ClickToDoApp"];
const SKIP_FOLDERS: [&str; 2] = ["Startup", "Maintenance"];

fn contains_ignore_case(text: &str, part: &str) -> bool {
    text.to_lowercase().contains(&part.to_lowercase())
}

/// Not an app to start: documents, help, uninstallers. `relative` is the name in the folder.
fn is_app(name: &str, relative: &str) -> bool {
    if HIDDEN_APPS.iter().any(|h| relative.ends_with(h)) {
        return false;
    }
    let extension = relative
        .contains('\\')
        .then(|| Path::new(relative).extension())
        .flatten()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()));
    if extension.is_some_and(|e| SKIP_EXTENSIONS.contains(&e.as_str())) {
        return false;
    }
    !contains_ignore_case(name, "uninstall") && !contains_ignore_case(name, "odinstal")
}

fn take_text(text: PWSTR) -> Option<String> {
    // SAFETY: a text from the shell, freed after it is copied.
    unsafe {
        let copy = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

fn read_item(item: &IShellItem) -> Option<App> {
    // SAFETY: calls on a live object.
    let (name, relative) = unsafe {
        (
            take_text(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)?,
            take_text(item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok()?)?,
        )
    };
    if name.trim().is_empty() || relative.trim().is_empty() || !is_app(&name, &relative) {
        return None;
    }
    let target = item.cast::<IShellItem2>().ok().and_then(|i| {
        // SAFETY: a call on a live object.
        take_text(unsafe { i.GetString(&PKEY_Link_TargetParsingPath) }.ok()?)
    });
    let exe = target.map(|t| expand(&t)).filter(|t| {
        let lower = t.to_lowercase();
        // a remote app (RDP) is not mstsc itself
        lower.ends_with(".exe") && !lower.ends_with(r"\mstsc.exe") && Path::new(t).exists()
    });
    Some(App {
        name,
        key: format!(r"shell:AppsFolder\{relative}"),
        exe,
    })
}

fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        let Some(len) = rest[start + 1..].find('%') else {
            break;
        };
        let name = &rest[start + 1..start + 1 + len];
        out.push_str(&rest[..start]);
        match std::env::var(name) {
            Ok(value) => out.push_str(&value),
            Err(_) => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out + rest
}

fn apps_folder() -> Result<Vec<App>> {
    let mut list = vec![];
    // SAFETY: COM calls on live objects.
    unsafe {
        let folder: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from("shell:AppsFolder"), None)?;
        let all: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut seen = HashSet::new();
        loop {
            let mut item = [None];
            if all.Next(&mut item, None).is_err() {
                break;
            }
            let Some(item) = item[0].take() else {
                break;
            };
            if let Some(app) = read_item(&item)
                && seen.insert(format!("{}|{}", app.name, app.pin_key()))
            {
                list.push(app);
            }
        }
    }
    Ok(list)
}

struct Key(HKEY);

impl Key {
    fn open(root: HKEY, path: &str) -> Option<Key> {
        let mut key = HKEY::default();
        // SAFETY: a local value.
        let r = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) };
        r.is_ok().then_some(Key(key))
    }

    fn keys(&self) -> Vec<String> {
        let mut all = vec![];
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let out = Some(PWSTR(name.as_mut_ptr()));
            // SAFETY: the buffer passes its length.
            let r = unsafe { RegEnumKeyExW(self.0, i, out, &mut len, None, None, None, None) };
            if r.is_err() {
                break;
            }
            all.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        all
    }

    fn has(&self, name: &str) -> bool {
        let name = HSTRING::from(name);
        // SAFETY: only asks whether it is there.
        unsafe { RegQueryValueExW(self.0, &name, None, None, None, None) }.is_ok()
    }

    fn text(&self, name: &str) -> Option<String> {
        let mut buffer = vec![0u16; 2048];
        let mut size = (buffer.len() * 2) as u32;
        let out = Some(buffer.as_mut_ptr().cast());
        // SAFETY: the buffer passes its size in bytes.
        let r = unsafe {
            RegGetValueW(
                self.0,
                None,
                &HSTRING::from(name),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
                None,
                out,
                Some(&mut size),
            )
        };
        r.is_ok().then(|| {
            let len = (size as usize / 2).saturating_sub(1);
            String::from_utf16_lossy(&buffer[..len.min(buffer.len())])
        })
    }

    fn number(&self, name: &str) -> Option<u32> {
        let mut value = 0u32;
        let mut size = 4;
        let out = Some((&raw mut value).cast());
        // SAFETY: a local value with its size.
        let r = unsafe {
            RegGetValueW(
                self.0,
                None,
                &HSTRING::from(name),
                RRF_RT_REG_DWORD,
                None,
                out,
                Some(&mut size),
            )
        };
        r.is_ok().then_some(value)
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the own key.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// A program of an entry of the installed programs, or None for what is no app.
fn installed_program(icon: &str, windows: &str) -> Option<String> {
    let exe = expand(icon.split(',').next()?.trim().trim_matches('"'));
    let lower = exe.to_lowercase();
    let file = lower.rsplit('\\').next()?;
    let no_app = !lower.ends_with(".exe")
        // installers kept by Windows and by setups
        || lower.contains(r"\package cache\")
        || lower.contains(r"\installer\")
        || lower.starts_with(&windows.to_lowercase())
        || ["unins", "setup", "update", "install"].iter().any(|w| file.contains(w));
    (!no_app).then_some(exe)
}

/// Programs installed without a shortcut in Start (VLC can be installed so).
fn installed_programs(list: &mut Vec<App>) {
    let mut exes: HashSet<String> = list
        .iter()
        .filter_map(|a| a.exe.as_ref())
        .map(|e| e.to_lowercase())
        .collect();
    let mut names: HashSet<String> = list.iter().map(|a| a.name.to_lowercase()).collect();
    let windows = std::env::var("windir").unwrap_or_else(|_| r"C:\Windows".into());
    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let roots = [
        (HKEY_LOCAL_MACHINE, UNINSTALL.to_string()),
        (
            HKEY_LOCAL_MACHINE,
            UNINSTALL.replace(r"SOFTWARE\", r"SOFTWARE\WOW6432Node\"),
        ),
        (HKEY_CURRENT_USER, UNINSTALL.to_string()),
    ];
    for (hive, path) in roots {
        let Some(root) = Key::open(hive, &path) else {
            continue;
        };
        for id in root.keys() {
            let Some(k) = Key::open(root.0, &id) else {
                continue;
            };
            let Some(name) = k.text("DisplayName").map(|n| n.trim().to_string()) else {
                continue;
            };
            let part = k.number("SystemComponent") == Some(1)
                || k.has("ParentKeyName")
                || k.has("ReleaseType");
            let exe = k
                .text("DisplayIcon")
                .and_then(|i| installed_program(&i, &windows));
            let Some(exe) = exe.filter(|e| !name.is_empty() && !part && Path::new(e).exists())
            else {
                continue;
            };
            if !exes.insert(exe.to_lowercase()) || !names.insert(name.to_lowercase()) {
                continue;
            }
            list.push(App {
                name,
                key: exe.clone(),
                exe: Some(exe),
            });
        }
    }
}

/// A word for comparing names as Windows sorts them, without the case.
fn order(a: &App, b: &App) -> std::cmp::Ordering {
    let key = |s: &str| s.to_lowercase();
    key(&a.name)
        .cmp(&key(&b.name))
        .then_with(|| a.name.cmp(&b.name))
}

/// The file in the name of an app (`StartMenuFile` of the original): `shell:AppsFolder\{known folder}\dsa.msc` with
/// the folder written out, or the rest as it is.
pub fn start_menu_file(key: &str) -> String {
    const PREFIX: &str = "shell:AppsFolder\\";
    let name = match key.get(..PREFIX.len()) {
        Some(p) if p.eq_ignore_ascii_case(PREFIX) => &key[PREFIX.len()..],
        _ => key,
    };
    let folder = name
        .strip_prefix('{')
        .and_then(|rest| rest.split_once('}'))
        .and_then(|(id, rest)| Some((windows::core::GUID::try_from(id).ok()?, rest)));
    if let Some((id, rest)) = folder
        // SAFETY: the text is freed after it is copied.
        && let Ok(path) = unsafe { SHGetKnownFolderPath(&id, KNOWN_FOLDER_FLAG(0), None) }
        && let Some(path) = take_text(path)
    {
        return path + rest;
    }
    name.to_string()
}

/// The app id Start knows a program by (`{known folder}\rest` as Windows writes it for a shortcut without its own id,
/// or the full path), when Start has it: the notifications of its balloons then come with its name and icon, not with
/// those of the dock (the user, 2026-12-11). Needs COM on the thread.
pub fn app_id_of(program: &str) -> Option<String> {
    let folders = [
        FOLDERID_ProgramFilesX64,
        FOLDERID_ProgramFilesX86,
        FOLDERID_System,
        FOLDERID_SystemX86,
        FOLDERID_Windows,
        FOLDERID_UserProgramFiles,
        FOLDERID_LocalAppData,
        FOLDERID_RoamingAppData,
    ];
    let mut ids: Vec<String> = folders
        .iter()
        .filter_map(|id| {
            // SAFETY: the text is freed after it is copied.
            let path = unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None) }.ok()?;
            let path = take_text(path)?;
            let head = program.get(..path.len())?;
            let rest = &program[path.len()..];
            (head.eq_ignore_ascii_case(&path) && rest.starts_with('\\')).then(|| {
                let guid = format!("{id:?}").to_uppercase();
                format!("{{{guid}}}{rest}")
            })
        })
        .collect();
    ids.push(program.to_string());
    let known = |id: &String| {
        let key = HSTRING::from(format!("shell:AppsFolder\\{id}"));
        // SAFETY: a plain call; the item is released.
        unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&key, None) }.is_ok()
    };
    if let Some(id) = ids.into_iter().find(known) {
        return Some(id);
    }
    // a shortcut in Start with its own app id (apps of Electron and Squirrel such as Discord)
    let mut links = vec![];
    for folder in program_folders() {
        shortcuts(&folder, &mut links);
    }
    links.iter().find_map(|l| {
        let link = crate::programs::link(&l.to_string_lossy());
        let same = link.target.is_some_and(|t| t.eq_ignore_ascii_case(program));
        link.app_id.filter(|id| same && known(id))
    })
}

/// The file name without its last extension, as `Path.GetFileNameWithoutExtension`.
pub fn stem(path: &str) -> &str {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    file.rsplit_once('.').map_or(file, |(s, _)| s)
}

/// The folder of the programs Windows starts at the sign-in of this user (shell:startup).
pub fn startup_folder() -> Option<PathBuf> {
    // SAFETY: the text is freed after it is copied.
    let path =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Startup, KNOWN_FOLDER_FLAG(0), None) }.ok()?;
    take_text(path).map(PathBuf::from)
}

/// Both folders of programs in Start: of all users and of this one.
fn program_folders() -> Vec<PathBuf> {
    [FOLDERID_CommonPrograms, FOLDERID_Programs]
        .iter()
        .filter_map(|id| {
            // SAFETY: the text is freed after it is copied.
            let path = unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None) }.ok()?;
            take_text(path).map(PathBuf::from)
        })
        .collect()
}

fn shortcuts(folder: &Path, into: &mut Vec<PathBuf>) {
    for entry in folder.read_dir().into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            shortcuts(&path, into);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            into.push(path);
        }
    }
}

/// What the shell calls a folder ("Příslušenství" for Accessories).
fn display_name(path: &Path) -> Option<String> {
    let path = HSTRING::from(path.as_os_str());
    // SAFETY: calls on a live object.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&path, None).ok()?;
        take_text(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?)
    }
}

/// Folders with at least two apps: a folder with one app shows the app itself, as in Windows. The apps of the
/// Applications folder are flat, so they are matched to the shortcuts by their names.
fn folders_in(roots: &[PathBuf], apps: &[App]) -> Vec<Folder> {
    let mut by_name: HashMap<String, &App> = HashMap::new();
    for a in apps {
        by_name.entry(a.name.to_lowercase()).or_insert(a);
    }
    let mut folders: Vec<(String, PathBuf, Vec<App>)> = vec![];
    let mut taken = HashSet::new();
    for root in roots {
        let mut dirs: Vec<PathBuf> = root
            .read_dir()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if SKIP_FOLDERS.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let i = match folders.iter().position(|f| f.0.eq_ignore_ascii_case(&name)) {
                Some(i) => i,
                None => {
                    folders.push((name, dir.clone(), vec![]));
                    folders.len() - 1
                }
            };
            let mut links = vec![];
            shortcuts(&dir, &mut links);
            for link in links {
                let stem = link.file_stem().map(|s| s.to_string_lossy().to_lowercase());
                if let Some(app) = stem.and_then(|s| by_name.get(&s))
                    && taken.insert(app.key.clone())
                {
                    folders[i].2.push((*app).clone());
                }
            }
        }
    }
    folders
        .into_iter()
        .filter(|f| f.2.len() >= 2)
        .map(|(name, path, mut apps)| {
            apps.sort_by(order);
            Folder {
                name: display_name(&path).unwrap_or(name),
                path,
                apps,
            }
        })
        .collect()
}

/// Reads everything; takes a second or more, so it runs on a thread of its own.
pub fn load() -> (Vec<App>, Vec<Folder>) {
    // SAFETY: the apartment of this thread, closed in the end.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut apps = apps_folder().unwrap_or_default();
    installed_programs(&mut apps);
    apps.sort_by(order);
    let folders = folders_in(&program_folders(), &apps);
    if com.is_ok() {
        // SAFETY: after a successful CoInitializeEx.
        unsafe { CoUninitialize() };
    }
    (apps, folders)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_ids_of_programs() {
        // SAFETY: the apartment of the test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let notepad = app_id_of(r"C:\Windows\System32\notepad.exe");
        assert!(
            notepad.is_none_or(|id| id.starts_with("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\"))
        );
        assert_eq!(app_id_of(r"C:\Nothing\nobody.exe"), None);
    }

    #[test]
    fn files_in_the_names_of_apps() {
        let msi = r"shell:AppsFolder\4]f!!L7Nz@[Msdp3gMRl>K!LrR$~2z9$0q3CGs$.x";
        assert_eq!(
            start_menu_file(msi),
            r"4]f!!L7Nz@[Msdp3gMRl>K!LrR$~2z9$0q3CGs$.x"
        );
        assert_eq!(stem(msi), "4]f!!L7Nz@[Msdp3gMRl>K!LrR$~2z9$0q3CGs$");
        assert_eq!(stem(r"C:\a\b.c\Tool.v2.exe"), "Tool.v2");
        // the Windows folder as a known folder
        let file =
            start_menu_file(r"shell:AppsFolder\{F38BF404-1D43-42F2-9305-67DE0B28FC23}\regedit.exe");
        assert!(
            file.to_lowercase().ends_with(r"\windows\regedit.exe"),
            "{file}"
        );
    }

    #[test]
    fn what_is_an_app() {
        assert!(is_app(
            "Poznámkový blok",
            "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"
        ));
        assert!(!is_app("Readme", r"{6D809377}\VLC\Documentation.url"));
        assert!(!is_app("Uninstall VLC", r"C:\x\uninstall.exe"));
        assert!(!is_app(
            "Click to Do",
            "MicrosoftWindows.Client.CoreAI_cw5n1h2txyewy!ClickToDoApp"
        ));
        let windows = r"C:\Windows";
        assert_eq!(
            installed_program(r#""C:\Program Files\VLC\vlc.exe",0"#, windows).as_deref(),
            Some(r"C:\Program Files\VLC\vlc.exe")
        );
        assert_eq!(
            installed_program(r"C:\Program Files\VLC\uninstall.exe", windows),
            None
        );
        assert_eq!(
            installed_program(r"C:\Windows\system32\x.exe", windows),
            None
        );
        assert!(expand("%windir%\\x").to_lowercase().ends_with(r"windows\x"));
        assert_eq!(expand("100%"), "100%");
    }

    #[test]
    fn the_apps_of_this_pc() {
        let (apps, folders) = load();
        assert!(apps.len() > 20, "{}", apps.len());
        assert!(apps.windows(2).all(|w| order(&w[0], &w[1]).is_le()));
        assert!(apps.iter().any(|a| a.exe.is_some()));
        assert!(
            apps.iter()
                .any(|a| a.key.starts_with(r"shell:AppsFolder\") && a.key.contains('!'))
        );
        assert!(folders.iter().all(|f| f.apps.len() >= 2));
    }
}
