//! Game mode (idea from WinRust): while an app runs in full screen, programs in the background that keep the processor
//! busy (over half a core) get the efficiency mode of Windows: EcoQoS and the lowest priority, so Windows runs them slowly
//! on the efficient cores and leaves the fast ones to the game. The game, its helpers (programs in its folder), sound,
//! the screen, voice chat and recording are never touched. Half a minute after full screen ends (not on a quick
//! Alt+Tab), or when such a program comes to the front, it gets its speed and priority back. What was changed is kept in
//! a file too: after a crash of the dock the next start gives those programs their speed back.

use crate::fullscreen::FullScreen;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetPriorityClass, GetProcessInformation, GetProcessTimes, IDLE_PRIORITY_CLASS, OpenProcess,
    PROCESS_CREATION_FLAGS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, ProcessPowerThrottling,
    REALTIME_PRIORITY_CLASS, SetPriorityClass, SetProcessInformation,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const TICK: Duration = Duration::from_secs(5);
const GRACE: Duration = Duration::from_secs(30);

/// Never slowed down: names without .exe, in lower case.
const KEEP: [&str; 36] = [
    "system",
    "registry",
    "idle",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "dwm",
    "audiodg",
    "fontdrvhost",
    "svchost",
    "msmpeng",
    "explorer",
    "hemidock",
    "hemidockrs",
    "taskmgr",
    "textinputhost",
    "ctfmon",
    "discord",
    "obs64",
    "obs32",
    "streamlabs obs",
    "teamspeak",
    "ts3client_win64",
    "mumble",
    "nvcontainer",
    "nvdisplay.container",
    "amdrsserv",
    "radeonsoftware",
    "gamebar",
    "gamebarftserver",
    "gamebarpresencewriter",
    "broadcastdlg",
    "",
];

/// The name of a program as the list of kept ones has it: "Code.exe" → "code".
fn plain(exe: &str) -> String {
    let lower = exe.to_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

fn kept(exe: &str) -> bool {
    KEEP.contains(&plain(exe).as_str())
}

/// Over half a core on average during the last tick (times in 100 ns).
fn hog(cpu: u64) -> bool {
    cpu > TICK.as_nanos() as u64 / 100 / 2
}

/// A program slowed down: its start (a reused process id is left alone), its old priority and throttling.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Changed {
    pid: u32,
    born: u64,
    priority: u32,
    control: u32,
    state: u32,
}

impl Changed {
    fn line(&self) -> String {
        let c = self;
        format!(
            "{} {} {} {} {}",
            c.pid, c.born, c.priority, c.control, c.state
        )
    }

    fn parse(line: &str) -> Option<Changed> {
        let v: Vec<&str> = line.split(' ').collect();
        let [pid, born, priority, control, state] = v.as_slice() else {
            return None;
        };
        Some(Changed {
            pid: pid.parse().ok()?,
            born: born.parse().ok()?,
            priority: priority.parse().ok()?,
            control: control.parse().ok()?,
            state: state.parse().ok()?,
        })
    }
}

/// Closes the handle in the end.
struct Handle(HANDLE);

impl Handle {
    fn open(pid: u32) -> Option<Handle> {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION;
        // SAFETY: a plain call.
        unsafe { OpenProcess(access, false, pid) }.ok().map(Handle)
    }

    /// When it started, and its time on the processor (100 ns).
    fn times(&self) -> Option<(u64, u64)> {
        let [mut born, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: local structs.
        unsafe { GetProcessTimes(self.0, &mut born, &mut ended, &mut kernel, &mut user) }.ok()?;
        let n = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        Some((n(born), n(kernel) + n(user)))
    }

    fn throttling(&self) -> PROCESS_POWER_THROTTLING_STATE {
        let mut s = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ..Default::default()
        };
        // SAFETY: a local struct with its size.
        let _ = unsafe {
            GetProcessInformation(
                self.0,
                ProcessPowerThrottling,
                (&raw mut s).cast(),
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        };
        s
    }

    fn set_throttling(&self, control: u32, state: u32) -> bool {
        let s = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: control,
            StateMask: state,
        };
        // SAFETY: a local struct with its size.
        unsafe {
            SetProcessInformation(
                self.0,
                ProcessPowerThrottling,
                (&raw const s).cast(),
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        }
        .is_ok()
    }

    fn priority(&self) -> u32 {
        // SAFETY: a plain call.
        unsafe { GetPriorityClass(self.0) }
    }

    fn set_priority(&self, priority: u32) {
        // SAFETY: a plain call.
        let _ = unsafe { SetPriorityClass(self.0, PROCESS_CREATION_FLAGS(priority)) };
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the own handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Every process: its id and the name of its program.
fn processes() -> Vec<(u32, String)> {
    let mut list = vec![];
    let mut e = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: a local struct with its size; the snapshot is closed by its owner.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return list;
        };
        let all = Handle(all);
        let mut next = Process32FirstW(all.0, &mut e);
        while next.is_ok() {
            let len = e
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(e.szExeFile.len());
            list.push((
                e.th32ProcessID,
                String::from_utf16_lossy(&e.szExeFile[..len]),
            ));
            next = Process32NextW(all.0, &mut e);
        }
    }
    list
}

fn restore(c: &Changed) {
    let Some(h) = Handle::open(c.pid) else { return };
    // another program got the id
    if h.times().is_none_or(|(born, _)| born != c.born) {
        return;
    }
    h.set_throttling(c.control, c.state);
    h.set_priority(c.priority);
}

struct State {
    file: PathBuf,
    slowed: HashMap<u32, Changed>,
    /// The time on the processor of every process at the last tick.
    cpu: HashMap<u32, u64>,
    full: FullScreen,
    full_at: Option<Instant>,
}

impl State {
    fn save(&self) {
        if self.slowed.is_empty() {
            let _ = std::fs::remove_file(&self.file);
            return;
        }
        let lines: Vec<String> = self.slowed.values().map(Changed::line).collect();
        if let Err(e) = std::fs::write(&self.file, lines.join("\n")) {
            eprintln!("game mode: {e}");
        }
    }

    fn restore_all(&mut self) {
        self.slowed.values().for_each(restore);
        self.slowed.clear();
        self.cpu.clear();
        self.save();
    }

    /// Is an app full screen on its monitor, and which process is in front.
    fn front(&mut self) -> (bool, u32) {
        // SAFETY: plain calls; the struct passes its size.
        unsafe {
            let fg = GetForegroundWindow();
            let mut front = 0;
            GetWindowThreadProcessId(fg, Some(&mut front));
            let monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let full = GetMonitorInfoW(monitor, &mut info).as_bool()
                && self.full.check(monitor, info.rcMonitor);
            (full, front)
        }
    }

    fn check(&mut self) {
        let (full, front) = self.front();
        let now = Instant::now();
        if full {
            self.full_at = Some(now);
        }
        if self.full_at.is_none_or(|at| now - at > GRACE) {
            if !self.slowed.is_empty() {
                self.restore_all();
            }
            self.cpu.clear();
            return;
        }
        let mut changed = false;
        // brought to the front: full speed again
        if let Some(back) = self.slowed.remove(&front) {
            restore(&back);
            changed = true;
        }
        let front_path = crate::programs::program(front).unwrap_or_default();
        let front_name = plain(
            Path::new(&front_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default(),
        );
        let front_dir = Path::new(&front_path)
            .parent()
            .map(|d| format!("{}\\", d.display()).to_lowercase());
        let me = std::process::id();
        let mut seen = HashMap::new();
        for (pid, exe) in processes() {
            if pid <= 4 || pid == me || pid == front || kept(&exe) || plain(&exe) == front_name {
                continue;
            }
            // protected, or of another user
            let Some(h) = Handle::open(pid) else { continue };
            let Some((born, total)) = h.times() else {
                continue;
            };
            seen.insert(pid, total);
            let was = self.cpu.get(&pid).copied();
            if self.slowed.contains_key(&pid)
                || !was.is_some_and(|was| hog(total.saturating_sub(was)))
            {
                continue;
            }
            // a helper of the game (a shader compiler, a crash reporter in its folder) works for the game
            let helper = front_dir.as_ref().is_some_and(|dir| {
                crate::programs::program(pid).is_some_and(|p| p.to_lowercase().starts_with(dir))
            });
            let priority = h.priority();
            if helper || priority == 0 || priority == REALTIME_PRIORITY_CLASS.0 {
                continue;
            }
            let old = h.throttling();
            let speed = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
            // slowed down already
            if old.StateMask & speed != 0 && priority == IDLE_PRIORITY_CLASS.0 {
                continue;
            }
            if !h.set_throttling(speed, speed) {
                continue;
            }
            h.set_priority(IDLE_PRIORITY_CLASS.0);
            let c = Changed {
                pid,
                born,
                priority,
                control: old.ControlMask,
                state: old.StateMask,
            };
            self.slowed.insert(pid, c);
            changed = true;
        }
        let before = self.slowed.len();
        self.slowed.retain(|pid, _| seen.contains_key(pid));
        changed |= self.slowed.len() != before;
        self.cpu = seen;
        if changed {
            self.save();
        }
    }
}

/// Gives back what a crash left slowed down.
fn restore_leftovers(file: &Path) {
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    text.lines()
        .filter_map(Changed::parse)
        .for_each(|c| restore(&c));
    let _ = std::fs::remove_file(file);
}

/// Runs on a thread of its own as long as it lives; at its end every program gets its speed back.
pub struct GameMode {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl GameMode {
    /// `file` keeps what was slowed down, for the next start after a crash.
    pub fn start(file: PathBuf) -> GameMode {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            restore_leftovers(&file);
            let mut s = State {
                file,
                slowed: HashMap::new(),
                cpu: HashMap::new(),
                full: FullScreen::default(),
                full_at: None,
            };
            let step = Duration::from_millis(100);
            'ticks: loop {
                for _ in 0..(TICK.as_millis() / step.as_millis()) {
                    if stopped.load(Ordering::Relaxed) {
                        break 'ticks;
                    }
                    std::thread::sleep(step);
                }
                s.check();
            }
            s.restore_all();
        });
        GameMode {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for GameMode {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules() {
        // 3 s of a 5 s tick is a hog, 2 s not
        assert!(hog(30_000_000) && !hog(20_000_000));
        assert!(kept("Discord.exe") && kept("svchost.exe") && kept("HeMiDockRs.exe"));
        assert!(!kept("Code.exe"));
        let c = Changed {
            pid: 1234,
            born: 133_000_000_000_000_000,
            priority: 32,
            control: 0,
            state: 0,
        };
        assert_eq!(Changed::parse(&c.line()), Some(c));
        assert_eq!(Changed::parse("1 2 3"), None);
    }
}
