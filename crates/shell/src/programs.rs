//! Programs, their names and shortcuts; starting them and switching to their windows.

use std::path::Path;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_FileDescription};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToStringAlloc};
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_MENU, keybd_event,
};
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Result, w};

/// Closes the handle in the end.
struct Process(HANDLE);

impl Process {
    fn open(id: u32) -> Option<Process> {
        // SAFETY: a plain call.
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) };
        h.ok().map(Process)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the own handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The program file of a process.
pub fn program(process: u32) -> Option<String> {
    let p = Process::open(process)?;
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    let out = PWSTR(path.as_mut_ptr());
    // SAFETY: the buffer passes its length.
    unsafe { QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, out, &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&path[..len as usize]))
}

/// The app id of a process of a packaged app.
pub fn package_app(process: u32) -> Option<String> {
    let p = Process::open(process)?;
    let mut id = [0u16; 256];
    let mut len = id.len() as u32;
    // SAFETY: the buffer passes its length.
    let r = unsafe { GetApplicationUserModelId(p.0, &mut len, Some(PWSTR(id.as_mut_ptr()))) };
    // the length counts the zero at the end
    r.is_ok()
        .then(|| String::from_utf16_lossy(&id[..(len as usize).saturating_sub(1)]))
}

/// The process that started this one.
pub(crate) fn parent(process: u32) -> Option<u32> {
    find(|e| (e.th32ProcessID == process).then_some(e.th32ParentProcessID))
}

/// Does a process run from exactly this file?
pub fn runs(file: &str) -> bool {
    let name = file.rsplit('\\').next().unwrap_or(file).to_lowercase();
    let fits = |e: &PROCESSENTRY32W| {
        let end = e.szExeFile.iter().position(|&c| c == 0);
        let exe = String::from_utf16_lossy(&e.szExeFile[..end.unwrap_or(0)]);
        // one that does not let the dock look counts too
        let same = || program(e.th32ProcessID).is_none_or(|p| p.eq_ignore_ascii_case(file));
        (exe.to_lowercase() == name && same()).then_some(())
    };
    find(fits).is_some()
}

/// The program file of a running process with this file name ("Spotify.exe").
pub fn running_program(name: &str) -> Option<String> {
    let name = name.to_lowercase();
    find(|e| {
        let end = e.szExeFile.iter().position(|&c| c == 0);
        let exe = String::from_utf16_lossy(&e.szExeFile[..end.unwrap_or(0)]);
        if exe.to_lowercase() == name {
            program(e.th32ProcessID)
        } else {
            None
        }
    })
}

/// The first process that gives an answer.
fn find<T>(answer: impl Fn(&PROCESSENTRY32W) -> Option<T>) -> Option<T> {
    let mut e = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: a local struct with its size; the snapshot is closed by its owner.
    unsafe {
        let all = Process(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?);
        let mut next = Process32FirstW(all.0, &mut e);
        while next.is_ok() {
            if let Some(found) = answer(&e) {
                return Some(found);
            }
            next = Process32NextW(all.0, &mut e);
        }
    }
    None
}

pub(crate) fn kill(process: u32) {
    // SAFETY: the handle is closed by its owner.
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, process) {
            let p = Process(h);
            let _ = TerminateProcess(p.0, 1);
        }
    }
}

/// Some packaged programs have no icon of their own.
pub(crate) fn has_icon(program: &str) -> bool {
    // SAFETY: only counts the icons.
    unsafe { ExtractIconExW(&HSTRING::from(program), -1, None, None, 0) != 0 }
}

fn text_of(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: calls on a live object; the text is freed after it is copied.
    unsafe {
        let value: PROPVARIANT = store.GetValue(key).ok()?;
        let text = PropVariantToStringAlloc(&value).ok()?;
        let copy = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        copy.filter(|t| !t.is_empty())
    }
}

/// The app id a window has of its own.
pub(crate) fn window_app(window: HWND) -> Option<String> {
    // SAFETY: a plain call, it fails for a window that is gone.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(window) }.ok()?;
    text_of(&store, &PKEY_AppUserModel_ID)
}

/// What Windows calls a program, or an app in `shell:AppsFolder\…`.
pub fn name(program: &str) -> Option<String> {
    let path = HSTRING::from(program);
    // SAFETY: calls on live objects; the text is freed after it is copied.
    unsafe {
        if program.starts_with("shell:") {
            let item: IShellItem = SHCreateItemFromParsingName(&path, None).ok()?;
            let text = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
            let copy = text.to_string().ok();
            CoTaskMemFree(Some(text.0.cast()));
            copy
        } else {
            let store: IPropertyStore =
                SHGetPropertyStoreFromParsingName(&path, None, GPS_DEFAULT).ok()?;
            text_of(&store, &PKEY_FileDescription)
        }
    }
}

/// A pin that leads nowhere any more: an app of `shell:AppsFolder` Windows does not know (uninstalled), a file or
/// folder that is not there, a shortcut whose program is not there. Only what can be told for sure: a path on a
/// drive that is not there now (a NAS, a USB disk), a network path, a shortcut into the shell and other `shell:` keys
/// are never gone. Needs COM on the thread.
pub fn gone(key: &str) -> bool {
    const APPS: &str = "shell:AppsFolder\\";
    if key
        .get(..APPS.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(APPS))
    {
        // SAFETY: a plain call; the item is released.
        let item: Result<IShellItem> =
            unsafe { SHCreateItemFromParsingName(&HSTRING::from(key), None) };
        return item.is_err();
    }
    let lost = |path: &str| {
        let p = Path::new(path);
        // only a full path on a drive that is there
        let drive = p.is_absolute() && !path.starts_with(r"\\");
        drive && p.ancestors().last().is_some_and(Path::exists) && !p.exists()
    };
    if lost(key) {
        return true;
    }
    let shortcut = Path::new(key)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    shortcut && link(key).target.is_some_and(|t| lost(&t))
}

/// Where a shortcut leads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub target: Option<String>,
    /// The id the windows of the app get.
    pub app_id: Option<String>,
}

pub fn link(path: &str) -> Link {
    read_link(path).unwrap_or_default()
}

/// Writes a shortcut at `path` that starts `target` with `arguments`.
pub fn write_link(path: &str, target: &str, arguments: &str) -> Result<()> {
    // SAFETY: COM calls on a live object, the texts live through the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target))?;
        link.SetArguments(&HSTRING::from(arguments))?;
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(path), true)
    }
}

fn read_link(path: &str) -> Result<Link> {
    let text = |b: &[u16]| {
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf16_lossy(&b[..end])
    };
    // SAFETY: COM calls on live objects, the buffers pass their length.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?
            .Load(&HSTRING::from(path), STGM_READ)?;
        let (mut target, mut arguments) = ([0u16; 1024], [0u16; 2048]);
        // a shortcut into the shell has no file
        let _ = link.GetPath(&mut target, std::ptr::null_mut(), 0);
        let _ = link.GetArguments(&mut arguments);
        let target = Some(text(&target)).filter(|t| !t.is_empty());
        let squirrel = target
            .as_deref()
            .and_then(|t| squirrel(t, &text(&arguments)));
        Ok(Link {
            target: squirrel.or(target),
            app_id: text_of(&link.cast()?, &PKEY_AppUserModel_ID),
        })
    }
}

/// Apps installed by Squirrel are started by `Update.exe --processStart Discord.exe`: the program in the newest version.
fn squirrel(target: &str, arguments: &str) -> Option<String> {
    let target = Path::new(target);
    if !target.file_name()?.eq_ignore_ascii_case("Update.exe") {
        return None;
    }
    let start = arguments.to_ascii_lowercase().find("--processstart")? + "--processstart".len();
    let rest = arguments[start..].trim_start_matches(['=', ' ', '"']);
    let program = rest.split(['"', ' ']).next().filter(|p| !p.is_empty())?;
    let folders = target.parent()?.read_dir().ok()?.flatten();
    folders
        .filter(|f| f.file_name().to_string_lossy().starts_with("app-"))
        .map(|f| f.path().join(program))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f)))
        .max()
        .map(|(_, f)| f.to_string_lossy().into_owned())
}

/// Runs a program of Windows without a window (`Fg.Run` of the original: `CreateNoWindow`): `shutdown.exe`,
/// `rundll32.exe`, `MpCmdRun.exe` … Through the shell their console flashed up, also before the PC shut down.
pub fn run_hidden(program: &str, arguments: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let run = std::process::Command::new(program)
        .raw_arg(arguments)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(err) = run {
        eprintln!("{program}: {err}");
    }
}

/// Opens anything through the shell, on another thread: a question of Windows would hold the dock.
pub fn open(what: &str, arguments: &str, admin: bool) {
    let (what, arguments) = (HSTRING::from(what), HSTRING::from(arguments));
    std::thread::spawn(move || {
        // SAFETY: the texts live through the call; what opens may come to the front.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let mut e = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                lpVerb: if admin { w!("runas") } else { PCWSTR::null() },
                lpFile: PCWSTR(what.as_ptr()),
                lpParameters: PCWSTR(arguments.as_ptr()),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            if let Err(err) = ShellExecuteExW(&mut e) {
                eprintln!("{what}: {err}");
            }
            if com.is_ok() {
                CoUninitialize();
            }
        }
    });
}

/// Brings a window to the front, also when the dock did not get the last input.
pub fn bring_forward(window: HWND) {
    // SAFETY: plain calls; the threads are always separated again.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
            // a program running as administrator does not listen to the dock
            if IsIconic(window).as_bool() {
                SwitchToThisWindow(window, true);
            }
        }
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let (me, front) = (
            GetCurrentThreadId(),
            GetWindowThreadProcessId(GetForegroundWindow(), None),
        );
        let attached = front != 0 && front != me && AttachThreadInput(me, front, true).as_bool();
        let _ = BringWindowToTop(window);
        let _ = SetForegroundWindow(window);
        if attached {
            let _ = AttachThreadInput(me, front, false);
        }
        if GetForegroundWindow() != window {
            // a short Alt lets the foreground change; with a key that means nothing, Alt alone would open a menu bar
            let key = |k: u8, flags: KEYBD_EVENT_FLAGS| keybd_event(k, 0, flags, 0);
            key(VK_MENU.0 as u8, KEYBD_EVENT_FLAGS(0));
            key(0xE8, KEYBD_EVENT_FLAGS(0));
            key(0xE8, KEYEVENTF_KEYUP);
            let _ = SetForegroundWindow(window);
            key(VK_MENU.0 as u8, KEYEVENTF_KEYUP);
        }
    }
}

/// The program registered under `name` (with its extension, "winword.exe") for Win + R: the default value of its key
/// in App Paths, of the user first, variables put in, quotes taken away.
pub fn app_path(name: &str) -> Option<String> {
    use windows::Win32::System::Registry::*;
    let key = HSTRING::from(format!(
        r"Software\Microsoft\Windows\CurrentVersion\App Paths\{name}"
    ));
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut buffer = vec![0u16; 1024];
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: the buffer passes its size in bytes; REG_EXPAND_SZ is expanded by the call.
        let read = unsafe {
            RegGetValueW(
                root,
                &key,
                PCWSTR::null(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if read.is_err() {
            continue;
        }
        let len = (size as usize / 2).saturating_sub(1).min(buffer.len());
        let path = String::from_utf16_lossy(&buffer[..len]);
        let path = path.trim().trim_matches('"').to_string();
        if !path.is_empty() {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_of_windows() {
        let me = program(std::process::id()).unwrap();
        assert!(me.ends_with(".exe"));
        assert!(parent(std::process::id()).is_some());
        assert!(runs(&me) && !runs(r"C:\nothing.exe"));
        assert_eq!(package_app(std::process::id()), None);
        // SAFETY: the apartment of the test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let explorer = r"C:\Windows\explorer.exe";
        assert!(name(explorer).is_some_and(|n| n.contains("Windows")));
        assert!(has_icon(explorer));
        assert_eq!(link("nothing.lnk"), Link::default());
    }

    #[test]
    fn pins_that_lead_nowhere() {
        // SAFETY: the apartment of the test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        assert!(!gone(r"shell:AppsFolder\Microsoft.Windows.Explorer"));
        assert!(gone(r"shell:AppsFolder\Nobody.NoApp_0000000000000!App"));
        assert!(!gone(r"C:\Windows\explorer.exe"));
        assert!(gone(r"C:\Windows\no-such-program.exe"));
        // not to be told: no drive, a network path, not a full path, a shell key
        assert!(!gone(r"Q:\Missing\app.exe") || Path::new(r"Q:\").exists());
        assert!(!gone(r"\\nobody\share\app.exe"));
        assert!(!gone("notepad.exe"));
        assert!(!gone("shell:::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"));
        let dir = std::env::temp_dir().join(format!(
            "{}-gone-{}",
            logic::brand::NAME,
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |n: &str| dir.join(n).to_string_lossy().into_owned();
        let program = path("Tool.exe");
        std::fs::write(&program, "").unwrap();
        write_link(&path("Tool.lnk"), &program, "").unwrap();
        let kept = gone(&path("Tool.lnk"));
        std::fs::remove_file(&program).unwrap();
        let lost = gone(&path("Tool.lnk"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!kept && lost);
    }

    #[test]
    fn newest_version_of_squirrel_apps() {
        let dir =
            std::env::temp_dir().join(format!("{}-{}", logic::brand::NAME, std::process::id()));
        let app = dir.join("app-1.0.2");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("Discord.exe"), "").unwrap();
        let update = dir.join("Update.exe").to_string_lossy().into_owned();
        let found = squirrel(&update, "--processStart Discord.exe");
        let other = squirrel(&update, "--uninstall");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            found,
            Some(app.join("Discord.exe").to_string_lossy().into())
        );
        assert_eq!(other, None);
        assert_eq!(squirrel(r"C:\a.exe", "--processStart b.exe"), None);
    }
}
