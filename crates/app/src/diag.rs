//! Debug mode (Settings → About, off by default), as `Diag` and `Log` of the original: what the dock does goes with
//! exact times into `Logs\debug-log-<day>.txt`, errors also into `Logs\log-<day>.txt`, every 5 minutes its memory and
//! handles. Without debug mode nothing is written at all. A day with more than 1 MB goes on in `…-2.txt`; days older
//! than a week go, and the oldest files when all are over the limit. Here the logs go only into the test copy (its
//! `Logs` folder); without one nothing is written.
//!
//! The diagnostic ZIP of the original (`Diag.Export`) is not called anywhere there, so it is not here either.
//!
//! More than the original (the user, 2026-12-07: to find problems, slowness, crashes and slow functions faster):
//! every message that held the interface over `ui::SLOW_MS` ms (`[Slow]`), the interface not answering at all for a
//! second or more (`[Freeze]`, measured from another thread), steps of the dock slower than expected (`timed`), a panic
//! with its place also into `log-<day>.txt`, and in the heartbeat how many slow messages and freezes there were. No
//! personal data: paths in the profile of the user are written as `%USERPROFILE%\…`, window titles never.

use logic::date::Date;
use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static ON: AtomicBool = AtomicBool::new(false);
/// Since the last heartbeat: slow messages, the longest of them in ms, freezes of the interface.
static SLOW_COUNT: AtomicU64 = AtomicU64::new(0);
static SLOW_MAX: AtomicU64 = AtomicU64::new(0);
static FREEZES: AtomicU64 = AtomicU64::new(0);
/// The dock window, asked by the watch of the interface whether it answers.
static UI_WINDOW: AtomicIsize = AtomicIsize::new(0);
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
                    write(
                        "Heartbeat",
                        &format!("{}, {}", resources(), take_slowness()),
                    );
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

/// A panic: it and the events before it into `Logs\crash-context.txt`, the panic with its place and thread also into
/// `log-<day>.txt` (only in debug mode, like every log).
pub fn watch_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if on()
            && let Ok(mut s) = STATE.try_lock()
            && let Some(s) = s.as_mut()
        {
            let line = format!(
                "{} [PANIC] ({} {}, thread {}) {}\n",
                stamp(),
                logic::brand::NAME,
                env!("CARGO_PKG_VERSION"),
                thread(),
                private(&info.to_string())
            );
            let logs = s.logs.clone();
            s.errors.append(&logs, &line);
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

/// A crash outside Rust (an access violation in an icon handler of another program, an overflow of the stack): its
/// code, the module it came from and the thread into `log-<day>.txt` and `Logs\crash-context.txt`, before Windows ends
/// the process (only in debug mode, like every log). 2026-12-14: the dock ended on a laptop with nothing in the log.
pub fn watch_crashes() {
    use windows::Win32::System::Diagnostics::Debug::{
        EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
    };
    unsafe extern "system" fn crashed(info: *const EXCEPTION_POINTERS) -> i32 {
        // SAFETY: Windows passes a live record; only read.
        let (code, at) = unsafe {
            info.as_ref()
                .and_then(|i| i.ExceptionRecord.as_ref())
                .map_or((0, 0), |r| {
                    (r.ExceptionCode.0 as u32, r.ExceptionAddress as usize)
                })
        };
        let module = module_at(at);
        if on()
            && let Ok(mut s) = STATE.try_lock()
            && let Some(s) = s.as_mut()
        {
            let line = format!(
                "{} [CRASH] ({} {}, thread {}) exception 0x{code:08X} in {module}\n",
                stamp(),
                logic::brand::NAME,
                env!("CARGO_PKG_VERSION"),
                thread(),
            );
            let logs = s.logs.clone();
            s.errors.append(&logs, &line);
            let recent: Vec<&str> = s
                .ring
                .iter()
                .rev()
                .take(400)
                .rev()
                .map(String::as_str)
                .collect();
            let text = format!("{line}\nThe events before it:\n{}\n", recent.join("\n"));
            let _ = std::fs::create_dir_all(&s.logs);
            let _ = std::fs::write(s.logs.join("crash-context.txt"), text);
        }
        // EXCEPTION_CONTINUE_SEARCH: Windows ends the process as before (and reports it)
        0
    }
    // SAFETY: the filter lives as long as the process.
    unsafe {
        SetUnhandledExceptionFilter(Some(crashed));
    }
}

/// The file name of the module an address is in, and the offset in it ("icons.dll+0x1A2B"), or the bare address.
fn module_at(at: usize) -> String {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = HMODULE::default();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: the address is only looked up; the handle is not kept.
    let found =
        unsafe { GetModuleHandleExW(flags, windows::core::PCWSTR(at as *const u16), &mut module) };
    if found.is_err() {
        return format!("0x{at:X}");
    }
    let mut name = [0u16; 260];
    // SAFETY: the buffer has its length.
    let len = unsafe { GetModuleFileNameW(Some(module), &mut name) } as usize;
    let path = String::from_utf16_lossy(&name[..len.min(name.len())]);
    let file = path.rsplit('\\').next().unwrap_or(&path).to_string();
    format!("{file}+0x{:X}", at.wrapping_sub(module.0 as usize))
}

/// `f` measured: in debug mode a line when it took `limit` ms or more (`what` in `place`), else only run.
pub fn timed<T>(place: &str, what: &str, limit: u128, f: impl FnOnce() -> T) -> T {
    if !on() {
        return f();
    }
    let at = Instant::now();
    let r = f();
    let ms = at.elapsed().as_millis();
    step_done(what, ms);
    if ms >= limit {
        write(place, &format!("{what} took {ms} ms"));
    }
    r
}

/// `f` measured as a step only: a slow message then says which steps took its time (no line of its own).
pub fn step<T>(what: impl FnOnce() -> String, f: impl FnOnce() -> T) -> T {
    if !on() {
        return f();
    }
    let at = Instant::now();
    let r = f();
    step_done(&what(), at.elapsed().as_millis());
    r
}

/// The steps of this thread that took 10 ms or more, the newest last (at most 32), with when they ended.
const STEP_MS: u128 = 10;
thread_local! {
    static STEPS: std::cell::RefCell<VecDeque<(String, u128, Instant)>> = const {
        std::cell::RefCell::new(VecDeque::new())
    };
}

fn step_done(what: &str, ms: u128) {
    if ms < STEP_MS {
        return;
    }
    STEPS.with_borrow_mut(|s| {
        if s.len() == 32 {
            s.pop_front();
        }
        s.push_back((what.to_string(), ms, Instant::now()));
    });
}

/// The steps that ended within the last `ms` ms (the ones of the slow message just handled), then forgotten:
/// " (reading the tray 1100 ms, building the dock 1584 ms)" or "" (the log told what was slow, not inside what).
fn steps_within(ms: u128) -> String {
    let steps = STEPS.with_borrow_mut(std::mem::take);
    let window = Duration::from_millis(ms as u64 + 5);
    let inside: Vec<String> = steps
        .iter()
        .filter(|(_, _, at)| at.elapsed() <= window)
        .map(|(what, ms, _)| format!("{what} {ms} ms"))
        .collect();
    if inside.is_empty() {
        String::new()
    } else {
        format!(" ({})", inside.join(", "))
    }
}

/// A message of a window that held the interface (`ui::on_slow_message`).
pub fn slow_message(window: &str, message: u32, wp: usize, ms: u128) {
    if !on() {
        return;
    }
    SLOW_COUNT.fetch_add(1, Ordering::Relaxed);
    SLOW_MAX.fetch_max(ms as u64, Ordering::Relaxed);
    let what = message_name(message, wp);
    let window = if window.is_empty() { "?" } else { window };
    let steps = steps_within(ms);
    write("Slow", &format!("{window}: {what} took {ms} ms{steps}"));
}

/// A message by its name, for the log.
fn message_name(m: u32, wp: usize) -> String {
    let name = match m {
        0x0001 => "create",
        0x0002 => "destroy",
        0x0005 => "size",
        0x0006 => "activate",
        0x000F => "paint",
        0x0010 => "close",
        0x001A => "setting change",
        0x0046 | 0x0047 => "position change",
        0x007E => "display change",
        0x0100 | 0x0104 => "key down",
        0x0101 | 0x0105 => "key up",
        0x0113 => return format!("timer {wp}"),
        0x0200 => "mouse move",
        0x0201 => "left down",
        0x0202 => "left up",
        0x0203 => "double click",
        0x0204 => "right down",
        0x0205 => "right up",
        0x020A => "wheel",
        0x02A3 => "mouse leave",
        0x02E0 => "DPI change",
        0x031A => "theme change",
        m if m >= 0xC000 => return format!("registered message 0x{m:04X}"),
        m if m >= 0x0400 => return format!("own message 0x{m:04X}"),
        m => return format!("message 0x{m:04X}"),
    };
    name.to_string()
}

/// "slow messages N (longest M ms), freezes F" since the last heartbeat, counted again from 0.
fn take_slowness() -> String {
    let n = SLOW_COUNT.swap(0, Ordering::Relaxed);
    let max = SLOW_MAX.swap(0, Ordering::Relaxed);
    let f = FREEZES.swap(0, Ordering::Relaxed);
    format!("slow messages {n} (longest {max} ms), freezes {f}")
}

/// Watches whether the interface answers (from another thread, once a second while debug mode is on): when the dock
/// window does not answer within a second, `[Freeze]` is written once it answers again, with how long it took, and
/// as an error from 5 s on. The dock calls it once its window is there.
pub fn watch_ui(window: isize) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SMTO_NORMAL, SendMessageTimeoutW, WM_NULL};
    if UI_WINDOW.swap(window, Ordering::Relaxed) != 0 {
        return;
    }
    let ask = |timeout: u32| {
        let h = HWND(UI_WINDOW.load(Ordering::Relaxed) as *mut _);
        let mut result = 0usize;
        // SAFETY: a message that does nothing; a window that is gone only fails.
        let r = unsafe {
            SendMessageTimeoutW(
                h,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_NORMAL,
                timeout,
                Some(&mut result),
            )
        };
        r.0 != 0
    };
    std::thread::Builder::new()
        .name("Freeze watch".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(1));
                if !on() {
                    continue;
                }
                let at = Instant::now();
                if ask(1000) {
                    continue;
                }
                // not answering: wait for it, and tell how long it was
                while !ask(1000) {
                    if at.elapsed() > Duration::from_secs(120) {
                        error("Freeze", "the interface has not answered for 2 minutes");
                        break;
                    }
                }
                let ms = at.elapsed().as_millis();
                FREEZES.fetch_add(1, Ordering::Relaxed);
                let text = format!("the interface did not answer for {ms} ms");
                if ms >= 5000 {
                    error("Freeze", &text);
                } else {
                    write("Freeze", &text);
                }
            }
        })
        .ok();
}

/// A text for the log without the name of the user: the profile folder (`C:\Users\<name>`) becomes `%USERPROFILE%`.
pub fn private(text: &str) -> String {
    let Some(profile) = std::env::var_os("USERPROFILE") else {
        return text.to_string();
    };
    let profile = profile.to_string_lossy().to_string();
    if profile.len() < 4 {
        return text.to_string();
    }
    let lower = text.to_lowercase();
    let find = profile.to_lowercase();
    // letters whose small form is longer would move the places: then only the exact spelling
    if lower.len() != text.len() || find.len() != profile.len() {
        return text.replace(&profile, "%USERPROFILE%");
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    while let Some(i) = lower[rest..].find(&find) {
        out += &text[rest..rest + i];
        out += "%USERPROFILE%";
        rest += i + find.len();
    }
    out += &text[rest..];
    out
}

/// `text` under `place` only when it differs from the last one written there (lists of windows and icons, read
/// every second, changing seldom).
pub fn changed(place: &str, text: &str) {
    static LAST: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    if !on() {
        return;
    }
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let map = last.get_or_insert_default();
    if map.get(place).is_some_and(|t| t == text) {
        return;
    }
    map.insert(place.to_string(), text.to_string());
    drop(last);
    write(place, text);
}

/// A list that changes (the tray icons, the apps): the whole list the first time, then only what came and went
/// ("+ vlc.exe; - qbittorrent.exe"), the same lines counted ("Taskmgr.exe hidden ×12"). `head` comes first.
pub fn changed_list(place: &str, head: &str, items: &[String]) {
    static LAST: Mutex<Option<HashMap<String, Vec<String>>>> = Mutex::new(None);
    if !on() {
        return;
    }
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let map = last.get_or_insert_default();
    let old = map.insert(place.to_string(), items.to_vec());
    drop(last);
    let text = match old {
        Some(old) if old == items => return,
        Some(old) => {
            let mut gone = old.clone();
            let mut came = vec![];
            for i in items {
                match gone.iter().position(|o| o == i) {
                    Some(at) => {
                        gone.remove(at);
                    }
                    None => came.push(i.clone()),
                }
            }
            let mut parts: Vec<String> = counted(&came)
                .into_iter()
                .map(|c| format!("+ {c}"))
                .collect();
            parts.extend(counted(&gone).into_iter().map(|g| format!("- {g}")));
            if parts.is_empty() {
                format!("{head} ({}): only the order changed", items.len())
            } else {
                format!("{head} ({}): {}", items.len(), parts.join("; "))
            }
        }
        None => format!(
            "{head} ({}):\n  {}",
            items.len(),
            counted(items).join("\n  ")
        ),
    };
    write(place, &text);
}

/// The same lines once, with how many there are ("Taskmgr.exe … ×12"), in the order they came.
fn counted(items: &[String]) -> Vec<String> {
    let mut out: Vec<(String, usize)> = vec![];
    for i in items {
        match out.iter_mut().find(|(o, _)| o == i) {
            Some((_, n)) => *n += 1,
            None => out.push((i.clone(), 1)),
        }
    }
    out.into_iter()
        .map(|(i, n)| if n > 1 { format!("{i} ×{n}") } else { i })
        .collect()
}

/// The file name of a path only (`C:\…\steam.exe` → `steam.exe`), for lists in the log.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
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
    format!(
        "memory {memory} MB, handles {handles}, GDI {gdi}, USER {user}, CPU {}",
        cpu_since_last()
    )
}

/// The CPU time of the dock since the last call ("1.25 s"): whether it works while nothing happens.
fn cpu_since_last() -> String {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let (mut a, mut b, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: local structures, the own process.
    if unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut kernel, &mut user) }
        .is_err()
    {
        return "?".into();
    }
    let t = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    let total = t(kernel) + t(user);
    let before = LAST.swap(total, Ordering::Relaxed);
    format!(
        "{:.2} s",
        total.saturating_sub(before) as f64 / 10_000_000.0
    )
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
        .map(|e| private(&e.display().to_string()))
        .unwrap_or_default();
    let mut s = format!(
        "{} {}\n  exe {exe}, args \"{}\"\n",
        logic::brand::NAME,
        env!("CARGO_PKG_VERSION"),
        args.join(" ")
    );
    // how long Windows runs: a start at sign-in (the Startup folder) or later
    // SAFETY: a plain call.
    let up = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000;
    s += &format!(
        "Windows: {}, running {} min {} s\n",
        windows_version(),
        up / 60,
        up % 60
    );
    for (n, (w, h)) in ui::monitor_sizes().into_iter().enumerate() {
        s += &format!("Monitor {}: {w}×{h}\n", n + 1);
    }
    s += &format!("Process: {}\n", resources());
    s
}

#[cfg(test)]
mod tests {

    #[test]
    fn same_lines_are_counted() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let got = super::counted(&l(&["a", "t", "b", "t", "t"]));
        assert_eq!(got, l(&["a", "t ×3", "b"]));
    }
    #[test]
    fn no_user_names() {
        let profile = std::env::var("USERPROFILE").unwrap();
        let text = format!(r"{profile}\AppData\x.exe and {}", profile.to_uppercase());
        assert_eq!(
            super::private(&text),
            r"%USERPROFILE%\AppData\x.exe and %USERPROFILE%"
        );
        assert_eq!(super::file_name(r"C:\A\steam.exe"), "steam.exe");
        assert_eq!(super::message_name(0x0113, 9), "timer 9");
    }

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
