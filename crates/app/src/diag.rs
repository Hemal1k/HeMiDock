//! Debug mode (Settings → About, off by default), as `Diag` and `Log` of the original: what the dock does goes with
//! exact times into `Logs\debug-log-<day>.txt`, errors also into `Logs\log-<day>.txt`, every 5 minutes its memory and
//! handles. Without debug mode nothing is written at all. A day with more than 1 MB goes on in `…-2.txt`; days older
//! than a week go, and the oldest files when all are over the limit. Here the logs go only into the test copy (its
//! `Logs` folder); without one nothing is written.
//!
//! The diagnostic ZIP of the original (`Diag.Export`) is not called anywhere there, so it is not here either.

use logic::date::Date;
use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static ON: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<Option<State>> = Mutex::new(None);

const PART_SIZE: u64 = 1024 * 1024;
const KEEP_DAYS: i64 = 7;
const RING: usize = 3000;
const STORM: u32 = 20;

struct State {
    logs: PathBuf,
    debug: DailyLog,
    errors: DailyLog,
    ring: VecDeque<String>,
    last: Option<(String, Instant)>,
    repeats: u32,
    repeat_from: Option<Instant>,
    rates: HashMap<String, (Instant, u32, bool)>,
}

/// One file a day, small enough to open and read whole.
struct DailyLog {
    name: &'static str,
    keep: u64,
    day: String,
    part: u32,
}

impl DailyLog {
    fn new(name: &'static str, keep: u64) -> DailyLog {
        DailyLog {
            name,
            keep,
            day: String::new(),
            part: 1,
        }
    }

    fn part_file(&self, logs: &std::path::Path, n: u32) -> PathBuf {
        let tail = if n > 1 {
            format!("-{n}")
        } else {
            String::new()
        };
        logs.join(format!("{}-{}{tail}.txt", self.name, self.day))
    }

    /// The file the next line goes into: today's, a new part once the current one is full.
    fn file(&mut self, logs: &std::path::Path) -> PathBuf {
        let full = |f: &PathBuf| std::fs::metadata(f).is_ok_and(|m| m.len() > PART_SIZE);
        let today = day_text(local_now());
        if today != self.day {
            self.day = today;
            self.part = 1;
            // after a restart: on in today's last part
            while full(&self.part_file(logs, self.part)) {
                self.part += 1;
            }
            self.clean_up(logs);
        }
        let mut file = self.part_file(logs, self.part);
        if full(&file) {
            self.part += 1;
            file = self.part_file(logs, self.part);
        }
        file
    }

    fn append(&mut self, logs: &std::path::Path, text: &str) {
        let _ = std::fs::create_dir_all(logs);
        let file = self.file(logs);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
        {
            let _ = f.write_all(text.as_bytes());
        }
    }

    /// Days older than a week, and the oldest files when all are over the limit.
    fn clean_up(&self, logs: &std::path::Path) {
        let Ok(dir) = std::fs::read_dir(logs) else {
            return;
        };
        let prefix = format!("{}-", self.name);
        let mut files: Vec<(String, u64, PathBuf)> = dir
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let ok = name.starts_with(&prefix) && name.ends_with(".txt");
                ok.then(|| (name, e.metadata().map_or(0, |m| m.len()), e.path()))
            })
            .collect();
        // newest first
        files.sort_by(|a, b| b.0.cmp(&a.0));
        let oldest_kept = day_text(local_now() - KEEP_DAYS * 86_400);
        let mut total = 0;
        for (name, len, path) in files {
            total += len;
            let day = name
                .get(prefix.len()..prefix.len() + 10)
                .unwrap_or_default();
            if day < oldest_kept.as_str() || total > self.keep {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

fn local_now() -> i64 {
    let utc = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    system::web::utc_to_local(utc)
}

fn day_text(local: i64) -> String {
    let d = Date::from_days(local.div_euclid(86_400));
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// "2026-12-06 14:05:09.123" now.
fn stamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let local = system::web::utc_to_local(now.as_secs() as i64);
    let s = local.rem_euclid(86_400);
    format!(
        "{} {:02}:{:02}:{:02}.{:03}",
        day_text(local),
        s / 3600,
        s / 60 % 60,
        s % 60,
        now.subsec_millis()
    )
}

fn thread() -> String {
    let t = std::thread::current();
    t.name()
        .map_or_else(|| format!("{:?}", t.id()), String::from)
}

fn with_state(work: impl FnOnce(&mut State)) {
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(s) = s.as_mut() {
        work(s);
    }
}

/// At the start and after every change of the settings: debug mode on or off, the logs in the `Logs` folder of the
/// test copy (None: nothing is written); the production build: `Logs` beside `Config`, as the original.
pub fn apply(on: bool, folder: Option<&std::path::Path>) {
    let logs = folder.map(|f| match f.parent() {
        Some(data) if logic::brand::PRODUCTION => data.join("Logs"),
        _ => f.join("Logs"),
    });
    {
        let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        match (&logs, s.as_mut()) {
            (None, _) => *s = None,
            (Some(l), Some(state)) => state.logs = l.clone(),
            (Some(l), None) => {
                *s = Some(State {
                    logs: l.clone(),
                    debug: DailyLog::new("debug-log", 20 * 1024 * 1024),
                    errors: DailyLog::new("log", 5 * 1024 * 1024),
                    ring: VecDeque::new(),
                    last: None,
                    repeats: 0,
                    repeat_from: None,
                    rates: HashMap::new(),
                })
            }
        }
    }
    let on = on && logs.is_some();
    let was = ON.load(Ordering::Relaxed);
    if on == was {
        return;
    }
    if was {
        write("Debug", "debug mode off");
    }
    ON.store(on, Ordering::Relaxed);
    if on {
        write("Debug", "debug mode on");
        std::thread::Builder::new()
            .name("Debug".into())
            .spawn(|| {
                // once the dock has started, a moment later
                std::thread::sleep(Duration::from_secs(3));
                write("System", &format!("\n{}", system_info()));
                // the heartbeat: a leak shows as numbers that keep growing
                while ON.load(Ordering::Relaxed) {
                    for _ in 0..300 {
                        std::thread::sleep(Duration::from_secs(1));
                        if !ON.load(Ordering::Relaxed) {
                            return;
                        }
                    }
                    write("Heartbeat", &resources());
                }
            })
            .ok();
    }
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// One event: in debug mode into the log of the day and the memory of the last ones. The same line again within 2 s is
/// written once with how many times it came; many lines of one kind in a second are marked as a storm.
pub fn write(place: &str, message: &str) {
    if !on() {
        return;
    }
    let now = Instant::now();
    with_state(|s| {
        let key = format!("{place}|{message}");
        if let Some((last, at)) = &s.last
            && *last == key
            && at.elapsed() < Duration::from_secs(2)
        {
            if s.repeats == 0 {
                s.repeat_from = Some(*at);
            }
            s.repeats += 1;
            s.last = Some((key, now));
            storm(s, place, message, now);
            return;
        }
        flush_repeats(s);
        s.last = Some((key, now));
        let line = format!("{} [{}] [{place}] {message}", stamp(), thread());
        store(s, line);
        storm(s, place, message, now);
    });
}

fn flush_repeats(s: &mut State) {
    if s.repeats == 0 {
        return;
    }
    let ms = match (&s.last, s.repeat_from) {
        (Some((_, last)), Some(from)) => last.duration_since(from).as_millis(),
        _ => 0,
    };
    let line = format!("{}   ↑ the same ×{} more in {ms} ms", stamp(), s.repeats);
    s.repeats = 0;
    store(s, line);
}

/// Many events of one kind (numbers left out) within a second: one warning line.
fn storm(s: &mut State, place: &str, message: &str, now: Instant) {
    let short: String = message
        .chars()
        .take(80)
        .map(|c| if c.is_ascii_digit() { '#' } else { c })
        .collect();
    let kind = format!("{place}|{short}");
    let mut r = s.rates.get(&kind).copied().unwrap_or((now, 0, false));
    if now.duration_since(r.0) > Duration::from_secs(1) {
        r = (now, 0, false);
    }
    r.1 += 1;
    if r.1 >= STORM && !r.2 {
        r.2 = true;
        let ms = now.duration_since(r.0).as_millis();
        let line = format!(
            "{} [{}] [STORM] {}× \"{place}: {message}\" within {ms} ms",
            stamp(),
            thread(),
            r.1
        );
        store(s, line);
    }
    s.rates.insert(kind, r);
    if s.rates.len() > 400 {
        s.rates
            .retain(|_, v| now.duration_since(v.0) < Duration::from_secs(5));
    }
}

fn store(s: &mut State, line: String) {
    if s.ring.len() >= RING {
        s.ring.pop_front();
    }
    let logs = s.logs.clone();
    s.debug.append(&logs, &format!("{line}\n"));
    s.ring.push_back(line);
}

/// `--measure` (the older `--timing` too): the times of the steps of the start, written into `log-<day>.txt` once
/// the dock is there.
static MEASURING: AtomicBool = AtomicBool::new(false);
static MARKS: Mutex<Vec<String>> = Mutex::new(vec![]);
static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// At the very start of the program: from here the steps are measured.
pub fn start_clock(measure: bool) {
    STARTED.get_or_init(Instant::now);
    MEASURING.store(measure, Ordering::Relaxed);
}

/// A step of the start; "dock drawn" writes them all.
pub fn mark(step: &str) {
    if !MEASURING.load(Ordering::Relaxed) {
        return;
    }
    let ms = STARTED.get().map_or(0, |s| s.elapsed().as_millis());
    let mut marks = MARKS.lock().unwrap_or_else(PoisonError::into_inner);
    marks.push(format!("{ms:6} ms  {step}"));
    if step == "dock drawn" {
        let text = format!("{} [Start] \n{}\n", stamp(), marks.join("\n"));
        with_state(|s| {
            let logs = s.logs.clone();
            s.errors.append(&logs, &text);
        });
    }
}

/// An error: in debug mode into `log-<day>.txt` with the version and the thread, and among the other events.
pub fn error(place: &str, message: &str) {
    eprintln!("{place}: {message}");
    if !on() {
        return;
    }
    let line = format!(
        "{} [{place}] ({} {}, thread {}) {message}\n",
        stamp(),
        logic::brand::NAME,
        env!("CARGO_PKG_VERSION"),
        thread()
    );
    with_state(|s| {
        let logs = s.logs.clone();
        s.errors.append(&logs, &line);
    });
    write(&format!("ERROR {place}"), message);
}

/// A changed setting with its new value (long texts shortened; the address of the internet calendar hidden, it often
/// has a private key in it).
pub fn settings_changed(old: &config::Settings, new: &config::Settings) {
    if !on() {
        return;
    }
    let read = |s: &config::Settings| {
        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&s.to_json())
    };
    let (Ok(old), Ok(new)) = (read(old), read(new)) else {
        return;
    };
    for (name, value) in &new {
        if old.get(name) == Some(value) {
            continue;
        }
        let text = if name == "CalendarIcs" {
            "<hidden>".to_string()
        } else {
            value.to_string()
        };
        let text = if text.chars().count() > 120 {
            format!("{}…", text.chars().take(120).collect::<String>())
        } else {
            text
        };
        write("Setting", &format!("{name} = {text}"));
    }
}

/// A panic: it and the events before it into `Logs\crash-context.txt` (only in debug mode, like every log).
pub fn watch_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if on()
            && let Ok(s) = STATE.try_lock()
            && let Some(s) = s.as_ref()
        {
            let recent: Vec<&str> = s
                .ring
                .iter()
                .rev()
                .take(400)
                .rev()
                .map(String::as_str)
                .collect();
            let text = format!(
                "{}  {info}\n\nThe events before it:\n{}\n",
                stamp(),
                recent.join("\n")
            );
            let _ = std::fs::create_dir_all(&s.logs);
            let _ = std::fs::write(s.logs.join("crash-context.txt"), text);
        }
        before(info);
    }));
}

/// A line into `log-<day>.txt` whatever the debug mode says (the rounds of `--cycle`).
pub fn note(place: &str, text: &str) {
    let line = format!(
        "{} [{place}] {text}
",
        stamp()
    );
    with_state(|s| {
        let logs = s.logs.clone();
        s.errors.append(&logs, &line);
    });
}

/// Memory, handles and threads of the dock.
pub fn resources() -> String {
    use windows::Win32::System::Threading::{
        GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
    };
    let mut handles = 0;
    // SAFETY: plain calls on the own process.
    let (gdi, user) = unsafe {
        let me = GetCurrentProcess();
        let _ = GetProcessHandleCount(me, &mut handles);
        (
            GetGuiResources(me, GR_GDIOBJECTS),
            GetGuiResources(me, GR_USEROBJECTS),
        )
    };
    let memory = own_memory_mb().map_or("?".into(), |m| m.to_string());
    format!("memory {memory} MB, handles {handles}, GDI {gdi}, USER {user}")
}

/// The working set of the dock in MB.
fn own_memory_mb() -> Option<u64> {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: a local structure with its size.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    ok.as_bool().then_some(c.WorkingSetSize as u64 / 1_048_576)
}

/// "Windows 11 Pro 24H2, build 26100" from the registry (it still says Windows 10 on 11).
fn windows_version() -> String {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let read = |name: &str| {
        let mut buffer = [0u16; 256];
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: the buffer passes its size in bytes.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                windows::core::w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
                &windows::core::HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if r.is_err() {
            return "?".to_string();
        }
        let len = (size as usize / 2).saturating_sub(1).min(buffer.len());
        String::from_utf16_lossy(&buffer[..len])
    };
    let build = read("CurrentBuild");
    let mut product = read("ProductName");
    if build.parse::<u32>().is_ok_and(|b| b >= 22_000) {
        product = product.replace("Windows 10", "Windows 11");
    }
    format!("{product} {}, build {build}", read("DisplayVersion"))
}

/// The dock, Windows and the monitors: the start of every debug log.
pub fn system_info() -> String {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe = std::env::current_exe()
        .map(|e| e.display().to_string())
        .unwrap_or_default();
    let mut s = format!(
        "{} {}\n  exe {exe}, args \"{}\"\n",
        logic::brand::NAME,
        env!("CARGO_PKG_VERSION"),
        args.join(" ")
    );
    s += &format!("Windows: {}\n", windows_version());
    for (n, (w, h)) in ui::monitor_sizes().into_iter().enumerate() {
        s += &format!("Monitor {}: {w}×{h}\n", n + 1);
    }
    s += &format!("Process: {}\n", resources());
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn days_and_parts() {
        assert_eq!(super::day_text(0), "1970-01-01");
        assert_eq!(super::day_text(1_796_565_900), "2026-12-06");
        let mut log = super::DailyLog::new("debug-log", 1000);
        log.day = "2026-12-06".into();
        let logs = std::path::Path::new("Logs");
        assert_eq!(
            log.part_file(logs, 1),
            logs.join("debug-log-2026-12-06.txt")
        );
        assert_eq!(
            log.part_file(logs, 3),
            logs.join("debug-log-2026-12-06-3.txt")
        );
    }
}
