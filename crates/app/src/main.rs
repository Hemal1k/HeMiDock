//! HeMiDock: a replacement of the Windows taskbar – the dock, the top bar, Start, the control center, the calendar and
//! the window manager.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod autostart;
mod calendar;
mod check;
mod clock;
mod color_picker;
mod control;
mod diag;
mod dialogs;
mod dock;
mod guide;
mod items;
mod language;
mod layout;
mod outside;
mod own_picture;
mod preview;
mod prompt;
mod quick_row;
mod settings;
mod settings_file;
mod spotlight;
mod start;
mod status;
mod theme_schedule;
mod tray;
mod updater;
mod weather;
mod zone_editor;

use config::{Pin, Settings};
use dock::Dock;
use shell::{HiddenTaskbar, TaskbarState, watchdog};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use ui::Ui;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, POINT};
use windows::Win32::System::Threading::*;
use windows::core::{HSTRING, Result};

/// The title of the main window, `--exit` finds it by this.
const TITLE: &str = logic::brand::NAME;
const USAGE: &str = "HeMiDock [--config FOLDER] [--monitor X,Y] [--seconds N] [--hide-taskbar] [--tray] [--exit]      [--open start|search|control|calendar|settings[:PAGE]] [--wait-pid PID] [--workspace NAME] [--pin-start FILE] [--startup] [--measure] | --check [FILE]";

#[derive(Default)]
struct Options {
    config: Option<PathBuf>,
    exit: bool,
    /// Something to open in the dock that runs: a number of `dock::OPEN`.
    open: Option<usize>,
    /// The dock started before, to wait for.
    wait_pid: Option<u32>,
    hide_taskbar: bool,
    /// Takes the icons of the notification area over from Explorer.
    tray: bool,
    /// Ends by itself.
    seconds: Option<u32>,
    /// A point on the monitor of the dock.
    monitor: Option<POINT>,
    /// A workspace to open (a shortcut of a workspace pinned to the dock).
    workspace: Option<String>,
    /// A file or folder to pin to Start (the "Pin to Start" of Explorer).
    pin_start: Option<String>,
    /// Started at sign-in: a second start at the same moment ends at once.
    startup: bool,
    /// Opens and closes the pop-ups in rounds, the memory goes into the log.
    cycle: bool,
    /// The installer: the start at sign-in and "Pin to Start" of Explorer point to this program (production build).
    repair: bool,
    /// The installer: the start at sign-in switched on or off, as ticked there (production build).
    autostart: Option<bool>,
    /// The uninstaller: the dock ends, the start at sign-in and the verb of Explorer go; the settings stay.
    uninstall: bool,
}

fn options() -> Option<Options> {
    let mut o = Options {
        config: std::env::var_os("HEMIDOCK_CONFIG").map(PathBuf::from),
        ..Default::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => o.config = Some(args.next()?.into()),
            "--exit" => o.exit = true,
            "--repair" => o.repair = true,
            "--autostart" => {
                o.autostart = Some(match args.next()?.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return None,
                })
            }
            "--uninstall" => o.uninstall = true,
            "--open" => o.open = Some(open_arg(args.next().as_deref().unwrap_or("settings"))?),
            // the older forms
            "--search" => o.open = Some(open_arg("search")?),
            // "--settings=keys" of the original: that page
            s if s.starts_with("--settings") => {
                let page = s.strip_prefix("--settings=").unwrap_or_default();
                o.open = Some(open_arg(&format!("settings:{page}"))?)
            }
            "--wait-pid" => o.wait_pid = Some(args.next()?.parse().ok()?),
            "--tray" => o.tray = true,
            "--hide-taskbar" => o.hide_taskbar = true,
            "--workspace" => o.workspace = Some(args.next()?),
            "--pin-start" => o.pin_start = Some(args.next()?),
            "--startup" => o.startup = true,
            // started by the installer after an update: like the start at sign-in, nothing when a dock runs already
            "--after-update" => o.startup = true,
            // tests only: never in a released build
            #[cfg(not(feature = "production"))]
            "--cycle" => o.cycle = true,
            #[cfg(not(feature = "production"))]
            "--simulate" => system::simulate(&args.next()?),
            "--measure" | "--timing" => {}
            // started again by the dock itself because its glass did not come (`Dock::check_glass`): not again
            "--glass-again" => {}
            "--seconds" => o.seconds = Some(args.next()?.parse().ok()?),
            "--monitor" => {
                let at = args.next()?;
                let (x, y) = at.split_once(',')?;
                o.monitor = Some(POINT {
                    x: x.parse().ok()?,
                    y: y.parse().ok()?,
                });
            }
            _ => return None,
        }
    }
    Some(o)
}

/// The number of what `--open` asks for; a page of the settings after ':' (`settings:keys`, an unknown one: the
/// settings as they were).
fn open_arg(what: &str) -> Option<usize> {
    let (part, page) = what.split_once(':').unwrap_or((what, ""));
    let part = part.to_lowercase();
    if part == "settings"
        && let Some(i) = dock::SETTINGS_PAGES
            .iter()
            .position(|p| p.eq_ignore_ascii_case(page.trim()))
    {
        return Some(dock::SETTINGS_PAGE + i);
    }
    let part = if part == "spotlight" {
        "search".into()
    } else {
        part
    };
    dock::OPEN
        .iter()
        .position(|p| *p == part)
        .or(Some(dock::OPEN.len() - 1))
}

/// Waits at most 10 s for the end of a process (the dock started again by itself).
fn wait_for(pid: u32) {
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: the handle is closed.
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, 10_000);
            let _ = CloseHandle(h);
        }
    }
}

/// At sign-in the desktop must settle first: a dock made in the first seconds after Explorer started got a glass that
/// stayed a plain colour (the user, 2026-12-09/10; a dock started a little later always has it). Waits until Explorer
/// has run 15 s (at most 30 s in all).
fn wait_for_desktop() {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    const SETTLED: u64 = 15;
    let began = std::time::Instant::now();
    let limit = std::time::Duration::from_secs(30);
    let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    while began.elapsed() < limit {
        // SAFETY: plain calls; the handle is closed.
        let age = unsafe {
            let bar = FindWindowW(windows::core::w!("Shell_TrayWnd"), None).ok();
            bar.and_then(|bar| {
                let mut pid = 0;
                GetWindowThreadProcessId(bar, Some(&mut pid));
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
                let (mut born, mut a, mut b, mut c) = Default::default();
                let read = GetProcessTimes(h, &mut born, &mut a, &mut b, &mut c);
                let _ = CloseHandle(h);
                read.ok()?;
                let now = GetSystemTimeAsFileTime();
                Some(ticks(now).saturating_sub(ticks(born)) / 10_000_000)
            })
        };
        match age {
            Some(age) if age >= SETTLED => return,
            Some(age) => {
                let rest = std::time::Duration::from_secs(SETTLED - age);
                std::thread::sleep(rest.min(limit.saturating_sub(began.elapsed())));
            }
            // no taskbar of Explorer yet
            None => std::thread::sleep(std::time::Duration::from_millis(500)),
        }
    }
}

/// Does a program with this mutex run?
fn runs(mutex: &HSTRING) -> bool {
    // SAFETY: the handle is closed at once.
    unsafe {
        let found = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, mutex);
        found.is_ok_and(|h| CloseHandle(h).is_ok())
    }
}

pub(crate) fn load(folder: &Path) -> (Settings, Vec<Pin>) {
    let read = |name| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
    let settings = Settings::from_json(&read("settings.json")).unwrap_or_default();
    let pins = Pin::read_all(&read("pinned.json")).unwrap_or_default();
    (settings, pins)
}

fn start(o: Options) -> Result<ExitCode> {
    // only the copy for tests is written to (the production build: the folder of HeMiDock); a folder given is only read
    let save = o.config.is_none().then(config::data_folder);
    if let Some(f) = &save {
        let _ = std::fs::create_dir_all(f);
        // the backups of the settings are gone (the user's wish, 2026-12-08: only import and export): the folder of
        // the versions before goes
        let _ = std::fs::remove_dir_all(f.parent().unwrap_or(f).join("Backup"));
        let _ = std::fs::remove_file(f.join("last-version.txt"));
    }
    let folder = o.config.unwrap_or_else(config::data_folder);
    let (mut settings, pins) = load(&folder);
    // the choice of the updates in the installer, once (production build)
    if save.is_some()
        && autostart::take_setup_choice(&mut settings.check_updates, &mut settings.install_updates)
    {
        let _ = std::fs::write(folder.join("settings.json"), settings.to_json());
    }
    // the classic Outlook on this PC and no source of appointments yet: its calendar is shown, once (written only into
    // the test copy)
    if let Some(save) = &save
        && !settings.outlook_offered
    {
        settings.outlook_offered = true;
        if settings.calendar_source == 0 && system::outlook::available() {
            settings.calendar_source = 1;
        }
        let _ = std::fs::write(save.join("settings.json"), settings.to_json());
    }
    // the shared language of the HeMi apps first, also on the page of the settings
    settings.language = language::start(settings.language);
    diag::watch_panics();
    ui::on_slow_message(diag::slow_message);
    diag::apply(settings.debug_mode, save.as_deref());
    // a profile with a Wi-Fi key left in %TEMP% by a crash
    std::thread::spawn(system::wifi::wipe_leftovers);
    // SAFETY: plain calls; the mutex stays until the program ends.
    let second = unsafe {
        CreateMutexW(None, true, &HSTRING::from(logic::brand::MUTEX))?;
        GetLastError() == ERROR_ALREADY_EXISTS
    };
    if second {
        eprintln!("{TITLE} is already running.");
        return Ok(ExitCode::from(3));
    }
    diag::mark("settings read");
    let ui = Ui::new()?;
    // the icon of the notifications comes from the shortcut in Start (it carries the app id), so from the exe: the PNG
    // written beside the settings up to 2.0.7 goes (the user's wish, 2026-12-08)
    for folder in [save.clone(), Some(std::env::temp_dir())]
        .into_iter()
        .flatten()
    {
        let _ = std::fs::remove_file(folder.join(format!("{TITLE}.png")));
    }
    shell::notify::forget_icon();
    diag::mark("drawing ready");
    // HeMiDock has 1.45, 1 and 0.7; here a little slower, as the user wants it
    ui.set_speed(match settings.animation_speed {
        0 => 1.75,
        1 => 1.2,
        2 => 0.85,
        _ => 0.0,
    });
    let before = TaskbarState::now();
    if o.hide_taskbar || o.tray {
        // without its guard nothing is taken from Explorer
        watchdog::start(before)?;
    }
    let taskbar = o.hide_taskbar.then(|| HiddenTaskbar::new(before));
    // what game mode slowed down is written beside the test copy, else into the temporary folder: never among the
    // files of the original
    let game_file = match &save {
        Some(folder) => folder.join("gamemode.txt"),
        None => std::env::temp_dir().join(format!("{TITLE}-gamemode.txt")),
    };
    let verb = settings.replace_start_menu;
    let dock = Dock::new(&ui, settings, pins, &folder, save, o.monitor, taskbar)?;
    diag::mark("dock made");
    // the production build: the start at sign-in of the version before and "Pin to Start" of Explorer point to this
    // program (in the background: the task is read by schtasks)
    if logic::brand::PRODUCTION {
        std::thread::spawn(move || {
            autostart::take_over();
            autostart::explorer_verb(verb);
        });
    }
    // busy background programs slowed down during full screen; they get their speed back at the end
    let _game = shell::game_mode::GameMode::start(game_file);
    if o.tray {
        let pins = std::fs::read_to_string(folder.join("tray.json"));
        let pins = pins.ok().and_then(|t| config::tray::read(&t));
        dock.start_tray(pins.unwrap_or_default())?;
    }
    // the first start: the guide over the dock, so a look chosen in it shows at once
    if let Err(e) = dock.guide_if_first() {
        diag::error("setup guide", &e.to_string());
    }
    // asked at the start: once the dock is there (the message comes after its first frame)
    let request = if o.workspace.is_some() {
        Some(dock::OPEN_WORKSPACE)
    } else if o.pin_start.is_some() {
        Some(dock::PIN)
    } else {
        o.open
    };
    if let Some(what) = request {
        ui::ask_window(TITLE, what);
    }
    if o.cycle {
        dock.start_cycle();
    }
    if let Some(s) = o.seconds {
        ui::quit_after(s * 1000);
    }
    diag::mark("dock drawn");
    ui::run();
    // the notifications of Windows back into their corner
    shell::toasts::stop();
    // the outlines of the windows as before
    shell::window_places::stop();
    Ok(ExitCode::SUCCESS)
}

/// `--watchdog PROCESS STATE`: the second process, started by the dock itself.
fn watchdog_options() -> Option<(u32, TaskbarState)> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [option, dock, state] = args.as_slice() else {
        return None;
    };
    let parsed = (dock.parse().ok()?, TaskbarState(state.parse().ok()?));
    (option == watchdog::OPTION).then_some(parsed)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    diag::start_clock(args.iter().any(|a| a == "--measure" || a == "--timing"));
    // started from a terminal of VS Code (or another Electron app) the dock inherits its variables, and every app it
    // starts gets them: with ELECTRON_RUN_AS_NODE, VS Code started from Start ran as Node.js without a window
    let inherited = std::env::vars_os().filter_map(|(name, _)| {
        let upper = name.to_string_lossy().to_uppercase();
        (upper.starts_with("VSCODE_") || upper.starts_with("ELECTRON_")).then_some(name)
    });
    for name in inherited.collect::<Vec<_>>() {
        // SAFETY: at the very start, before any other thread runs.
        unsafe { std::env::remove_var(name) };
    }
    if args.first().is_some_and(|a| a == "--check") {
        return ExitCode::from(check::run(args.get(1).map(PathBuf::from)));
    }
    if let Some((dock, before)) = watchdog_options() {
        watchdog::run(dock, before);
        return ExitCode::SUCCESS;
    }
    let Some(mut o) = options() else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    // the production build always takes the place of the taskbar and its notification area (no test switches)
    if logic::brand::PRODUCTION {
        o.hide_taskbar = true;
        o.tray = true;
    }
    if let Some(on) = o.autostart {
        autostart::set(on);
        return ExitCode::SUCCESS;
    }
    if o.repair {
        let (settings, _) = load(&config::data_folder());
        logic::text::set_czech(language::czech(
            language::shared().unwrap_or(settings.language),
        ));
        if autostart::is_on() {
            autostart::set(true);
        }
        autostart::explorer_verb(settings.replace_start_menu);
        return ExitCode::SUCCESS;
    }
    if o.exit || o.uninstall {
        ui::close_window(TITLE);
        if o.uninstall {
            autostart::set(false);
            autostart::explorer_verb(false);
            // the dock gives the taskbar back before the uninstaller removes its files (at most 5 s)
            for _ in 0..50 {
                if !runs(&HSTRING::from(logic::brand::MUTEX)) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        return ExitCode::SUCCESS;
    }
    if let Some(pid) = o.wait_pid {
        wait_for(pid);
    }
    let running = runs(&HSTRING::from(logic::brand::MUTEX));
    // the start at sign-in came twice, or the dock runs already
    if o.startup && running {
        return ExitCode::SUCCESS;
    }
    if o.startup {
        wait_for_desktop();
    }
    // handed over in a file of the test copy, the dock takes it when asked (or when it starts)
    let request = if let Some(name) = &o.workspace {
        dock::request(dock::WORKSPACE_REQUEST, name, false);
        Some(dock::OPEN_WORKSPACE)
    } else if let Some(path) = &o.pin_start {
        dock::request(dock::PIN_REQUEST, path, true);
        Some(dock::PIN)
    } else {
        None
    };
    // the dock runs: it opens what is asked for, without a switch its settings (as HeMiDock)
    let settings = dock::OPEN.len() - 1;
    let what = request.or(o.open).unwrap_or(settings);
    if running && ui::ask_window(TITLE, what) {
        return ExitCode::SUCCESS;
    }
    start(o).unwrap_or_else(|e| {
        eprintln!("{e}");
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dock::{Look, Part};
    use ui::{Color, Menu, MenuItem, Palette};

    #[test]
    fn open_understands_the_parts() {
        assert_eq!(open_arg("Control"), Some(2));
        assert_eq!(open_arg("spotlight"), Some(1));
        assert_eq!(open_arg("settings:keys"), Some(dock::SETTINGS_PAGE + 9));
        assert_eq!(open_arg("settings:nothing"), Some(4));
        assert_eq!(open_arg("nonsense"), Some(4));
    }

    /// The interface in pictures: to look at it and to compare it without opening any window.
    fn render(
        ui: &std::rc::Rc<Ui>,
        folder: &Path,
        settings: &Settings,
        pins: &[Pin],
    ) -> Result<()> {
        let gfx = ui.gfx();
        let window = |app: &str, flashing: bool, progress: Option<f32>| shell::tasks::TaskWindow {
            app: app.into(),
            program: app.into(),
            active: !flashing && progress.is_none(),
            flashing,
            progress,
            ..Default::default()
        };
        let windows = vec![
            window(&apps::explorer(), false, None),
            window(r"C:\Windows\notepad.exe", true, None),
            window(r"C:\Windows\regedit.exe", false, Some(0.4)),
            window(r"C:\nothing.exe", false, None),
        ];
        let entries = apps::entries(pins, windows, &apps::Known::default());
        let now = system::Status {
            network: system::Network {
                wifi: Some(3),
                ..Default::default()
            },
            sound: Some(system::sound::Level {
                volume: 0.5,
                muted: false,
            }),
            battery: Some(system::Battery {
                percent: 64,
                plugged: true,
                seconds_left: None,
            }),
            listening: vec!["Teams".into()],
            bluetooth_radio: Some(true),
            bluetooth_devices: vec!["Sluchátka".into()],
            bluetooth_battery: vec![("Sluchátka".into(), 70)],
            update_restart: true,
            shield: Some(1),
            app_updates: vec!["HeMiPix 1.1.0".into()],
            quiet: true,
            ..Default::default()
        };
        let shown = Settings {
            show_status_signs: true,
            show_security: true,
            ..settings.clone()
        };
        let signs = status::Signs::new(&shown, &now);
        for (light, name, back) in [(false, "dark", 0xFF20_2020), (true, "light", 0xFFF3_F3F3)] {
            let colors = Palette::new(light, ui.palette().accent);
            let back = Color(back);
            for scale in [1.0, 1.5] {
                let look = Look::new(settings.clone(), entries.clone(), scale, None);
                look.set_badge(Some(3));
                look.set_moon(true);
                let places = look.places(gfx, 0, false, &signs, [0.0; 6], 0, 0.0);
                let (w, h) = places.size();
                let hot = Some(Part::App(0));
                let draw = |p: &ui::Painter| look.paint(p, &places, hot, &signs, gfx, &colors);
                let dock = gfx.off_screen(w, h, scale, back, draw)?;
                dock.save_png(&folder.join(format!("dock-{name}-{scale}.png")))?;
            }
            let mut buttons = settings.clone();
            buttons.show_search_buttons = true;
            buttons.show_task_view_button = true;
            buttons.show_recycle_bin = true;
            buttons.show_downloads = true;
            buttons.show_separators = true;
            buttons.show_desktop_button = true;
            let look = Look::new(buttons, entries.clone(), 1.0, None);
            let places = look.places(gfx, 0, false, &signs, [0.0; 6], 0, 0.0);
            let (w, h) = places.size();
            let hot = Some(Part::Extra(layout::Extra::Bin));
            let draw = |p: &ui::Painter| look.paint(p, &places, hot, &signs, gfx, &colors);
            let dock = gfx.off_screen(w, h, 1.0, back, draw)?;
            dock.save_png(&folder.join(format!("dock-buttons-{name}.png")))?;
            let full = config::Settings {
                dock_full: 1,
                ..settings.clone()
            };
            let look = Look::new(full, entries.clone(), 1.0, None);
            let places = look.places(gfx, 0, false, &signs, [0.0; 6], 0, 1100.0);
            let (w, h) = places.size();
            let draw = |p: &ui::Painter| look.paint(p, &places, None, &signs, gfx, &colors);
            let dock = gfx.off_screen(w, h, 1.0, back, draw)?;
            dock.save_png(&folder.join(format!("dock-full-{name}.png")))?;
            let side = config::Settings {
                dock_position: 1,
                ..settings.clone()
            };
            let look = Look::new(side, entries.clone(), 1.0, None);
            let places = look.places(gfx, 0, false, &signs, [0.0; 6], 0, 1100.0);
            let (w, h) = places.size();
            let hot = Some(Part::App(1));
            let draw = |p: &ui::Painter| look.paint(p, &places, hot, &signs, gfx, &colors);
            let dock = gfx.off_screen(w, h, 1.0, back, draw)?;
            dock.save_png(&folder.join(format!("dock-side-{name}.png")))?;
            let bar = config::Settings {
                top_bar: true,
                top_bar_clock_pos: 2,
                show_desktops: true,
                top_bar_app_name: true,
                top_bar_system_menu: true,
                show_search_buttons: true,
                show_task_view_button: true,
                show_caps_lock: true,
                top_bar_widgets: "night|awake".into(),
                ..settings.clone()
            };
            let view = dock::top_bar::View {
                settings: bar,
                tray_icon: 16.0,
                items: std::rc::Rc::new(tray::Items {
                    pinned: vec![],
                    hidden: vec![],
                }),
                arrow: false,
                signs: signs.clone(),
                language: Some(status::Language {
                    short: "CES".into(),
                    name: "Čeština".into(),
                }),
                badge: Some(3),
                badge_width: 30.0,
                quiet: true,
                app: "Visual Studio Code".into(),
                keys: "CAPS".into(),
                monitor: "CPU 12 %   RAM 48 %   GPU 3 %   ↓ 350 kB/s   ↑ 12 kB/s".into(),
                desks: shell::virtual_desktops::Desktops {
                    names: vec![None, Some("Práce".into()), None],
                    current: 1,
                },
                media: Some((
                    "Daft Punk – Get Lucky (feat. Pharrell Williams and Nile Rodgers)".into(),
                    true,
                )),
                lighter: false,
            };
            let hot = Some(dock::top_bar::Hit::Clock);
            let shot = dock::top_bar::picture(&view, 1920.0, hot, gfx, &colors, back)?;
            shot.save_png(&folder.join(format!("top-bar-{name}.png")))?;
            let one = entries.iter().find(|e| e.flashing()).unwrap();
            let mut many = one.clone();
            many.windows.extend(one.windows.clone());
            many.windows[0].title = "Poznámky k velmi dlouhému a důležitému projektu".into();
            let cards = preview::Cards::new(&[Some(1.6), None], 1000.0);
            let icon = ui::shell_icon(&one.icon, 72).ok();
            let draw = |p: &ui::Painter| {
                let hot = Some((1, true));
                preview::paint(
                    p,
                    &cards,
                    &many,
                    icon.as_ref(),
                    hot,
                    ui::Hover::at(hot.map(|h| h.0)),
                    &colors,
                )
            };
            let (w, h) = (cards.width, cards.height);
            let picture = gfx.off_screen(w, h, 1.5, back, draw)?;
            picture.save_png(&folder.join(format!("preview-{name}.png")))?;
            let items = [
                MenuItem::new('\u{E8A7}', "Průzkumník souborů", || {}),
                MenuItem::line(),
                MenuItem::new('\u{E7E8}', "Ukončit prototyp", || {}),
            ];
            let (w, h) = Menu::size(gfx, &items);
            let draw = |p: &ui::Painter| Menu::paint(p, &items, Some(0), w, &colors);
            let menu = gfx.off_screen(w, h, 1.5, back, draw)?;
            menu.save_png(&folder.join(format!("menu-{name}.png")))?;
            let info = ui::Info::picture(gfx, "Zóny: Čtyři čtvrtiny", &colors, back)?;
            info.save_png(&folder.join(format!("info-{name}.png")))?;
            let start = start::Start::new(ui, &config::test_folder(), None)?;
            let spotlight = spotlight::Spotlight::new(ui, start.clone())?;
            for (page, all, query) in [
                ("pinned", false, ""),
                ("all", true, ""),
                ("letters", true, "\u{1}"),
                ("search", false, "po"),
            ] {
                let settings = &config::Settings {
                    start_show_recent: true,
                    ..settings.clone()
                };
                let picture = start.picture(settings, all, query, &colors, back)?;
                picture.save_png(&folder.join(format!("start-{page}-{name}.png")))?;
            }
            // the system controls in the results: a slider, switches, choices, an action
            start.set_dock_settings(start::DockSettings {
                find: Box::new(|_| vec![]),
                open: Box::new(|_| {}),
                controls: Box::new(|_| {
                    use quick_row::{Found, Widget};
                    let found = |name: &str, sign, widget, sub: &str| Found {
                        name: name.into(),
                        sign,
                        id: name.into(),
                        sub: sub.into(),
                        widget,
                    };
                    let modes = ["Úsporný", "Vyvážený", "Výkon"].map(String::from).to_vec();
                    let signs = vec!['\u{EC0A}', '\u{E945}', '\u{EC4A}'];
                    let outputs = ["Reproduktory", "Sluchátka (Bluetooth)"].map(String::from);
                    vec![
                        found("Hlasitost", '\u{E767}', Widget::Slider(0.42), ""),
                        found("Ztlumit zvuk", '\u{E74F}', Widget::Toggle(true), ""),
                        found("Bluetooth", '\u{E702}', Widget::Toggle(false), ""),
                        found(
                            "Režim napájení",
                            '\u{EC4A}',
                            Widget::Choice(modes, signs, Some(1)),
                            "",
                        ),
                        found(
                            "Zvukový výstup",
                            '\u{E7F5}',
                            Widget::Choice(outputs.to_vec(), vec![], Some(0)),
                            "",
                        ),
                        found("Zamknout", '\u{E72E}', Widget::Text, "Enter"),
                    ]
                }),
                run: Box::new(|_| true),
                set: Box::new(|_, _| {}),
            });
            let picture = start.picture(settings, false, "zvuk", &colors, back)?;
            picture.save_png(&folder.join(format!("start-controls-{name}.png")))?;
            // the setup guide, every step (the second with a look chosen)
            let guide = guide::Guide::new(ui)?;
            for step in 0..4 {
                let preset = (step == 1).then_some(3);
                let picture = guide.picture(settings, step, preset, &colors, back)?;
                picture.save_png(&folder.join(format!("guide-{step}-{name}.png")))?;
            }
            // the other looks of Start
            for (look, layout, grid) in [
                ("modern", 0, false),
                ("modern-grid", 0, true),
                ("full", 2, false),
            ] {
                let settings = &config::Settings {
                    start_show_recent: true,
                    start_layout: layout,
                    start_apps_grid: grid,
                    ..settings.clone()
                };
                let picture = start.picture(settings, false, "", &colors, back)?;
                picture.save_png(&folder.join(format!("start-{look}-{name}.png")))?;
            }
            let picture = spotlight.picture("no", &colors, back)?;
            picture.save_png(&folder.join(format!("spotlight-{name}.png")))?;
            let watch = std::rc::Rc::new(system::Watch::new(|| {}));
            let control = control::Control::new(ui, watch)?;
            let mut status = now.clone();
            status.output_name = "Reproduktory (Realtek(R) Audio)".into();
            status.microphone = status.sound;
            status.wifi_radio = Some(true);
            status.bluetooth_radio = Some(false);
            status.network.name = "Wi-Fi: Domov".into();
            let mut everything = settings.clone();
            everything.quick_hidden = "keyboard|sticky|filter|brightness|media|sound".into();
            let combined = control.picture(&everything, status.clone(), &colors, back)?;
            combined.save_png(&folder.join(format!("control-combined-{name}.png")))?;
            control.set_editing(true);
            let edit = control.picture(settings, status.clone(), &colors, back)?;
            control.set_editing(false);
            edit.save_png(&folder.join(format!("control-edit-{name}.png")))?;
            let window = settings::window::SettingsWindow::new(ui)?;
            for (page, query) in [
                ("general", ""),
                ("dock", ""),
                ("status", ""),
                ("keys", ""),
                ("quick", ""),
                ("menu", ""),
                ("side", ""),
                ("icons", ""),
                ("about", ""),
                ("", "icon"),
            ] {
                let shot = window.picture(settings, page, query, &colors)?;
                let page = if page.is_empty() { "search" } else { page };
                shot.save_png(&folder.join(format!("settings-{page}-{name}.png")))?;
            }
            let gfx = ui.gfx();
            let looks = gfx.off_screen(4.0 * 48.0, 48.0, 2.0, back, |p| {
                for look in 0..4 {
                    let mono = own_picture::mono(look % 2, &colors);
                    p.at(look as f32 * 48.0, 0.0, |p| {
                        own_picture::start_icon(p, look, None, 48.0, 28.0, mono)
                    });
                }
            })?;
            looks.save_png(&folder.join(format!("start-looks-{name}.png")))?;
            let prompt = prompt::Prompt::new(ui)?;
            let question = logic::text::t("Name in the dock (empty = the app's name)");
            let shot = prompt.picture(
                logic::text::t("Rename"),
                question,
                "Visual Studio Code",
                &colors,
            )?;
            shot.save_png(&folder.join(format!("prompt-{name}.png")))?;
            let picker = color_picker::ColorPicker::new(ui)?;
            let shot = picker.picture("#C239B3", &colors)?;
            shot.save_png(&folder.join(format!("color-picker-{name}.png")))?;
            let mut own = settings.clone();
            (own.accent_mode, own.accent_color) = (1, "#C239B3".into());
            let shot = window.picture(&own, "general", "#Color", &colors)?;
            shot.save_png(&folder.join(format!("settings-accent-{name}.png")))?;
            let mut rules = settings.clone();
            (rules.zones_on, rules.app_rules) = (true, "chrome.exe=1|Code.exe=max".into());
            let shot = window.picture(&rules, "windows", "#List of workspaces", &colors)?;
            shot.save_png(&folder.join(format!("settings-rules-{name}.png")))?;
            rules.zone_custom = "Práce	0,0,40,100;40,0,60,100".into();
            rules.zone_layout = 10;
            let shot = window.picture(&rules, "windows", "#Zones", &colors)?;
            shot.save_png(&folder.join(format!("settings-zones-{name}.png")))?;
            let editor = zone_editor::ZoneEditor::new(ui)?;
            let zones = "0,0,40,100;40,0,60,50;40,50,30,50;70,50,30,50";
            let shot =
                editor.picture(logic::text::t("Edit zone layout"), "Práce", zones, &colors)?;
            shot.save_png(&folder.join(format!("zone-editor-{name}.png")))?;
            let picture = control.picture(settings, status, &colors, back)?;
            picture.save_png(&folder.join(format!("control-{name}.png")))?;
            let page = control.page_picture(&colors, back)?;
            page.save_png(&folder.join(format!("control-sound-{name}.png")))?;
            let wifi = control.wifi_picture(&colors, back)?;
            wifi.save_png(&folder.join(format!("control-wifi-{name}.png")))?;
            let bt = control.bluetooth_picture(&colors, back)?;
            bt.save_png(&folder.join(format!("control-bluetooth-{name}.png")))?;
            let pair = control.pairing_picture(&colors, back)?;
            pair.save_png(&folder.join(format!("control-pairing-{name}.png")))?;
            let monitors = control.list_picture(false, &colors, back)?;
            monitors.save_png(&folder.join(format!("control-monitors-{name}.png")))?;
            let awake = control.list_picture(true, &colors, back)?;
            awake.save_png(&folder.join(format!("control-awake-{name}.png")))?;
            let calendar = calendar::Calendar::new(ui, &config::test_folder(), None)?;
            let today = logic::date::Date::new(2026, 12, 5).days();
            let mut view = calendar::View::new(today, 0);
            view.selected = Some(today + 10);
            let mut weeks = settings.clone();
            weeks.calendar_week_numbers = true;
            weeks.calendar_source = 2;
            weeks.calendar_ics = "calendar.ics".into();
            for (page, view, settings) in [("days", view, settings), ("weeks", view, &weeks)] {
                let picture = calendar.picture(settings, view, &colors, back)?;
                picture.save_png(&folder.join(format!("calendar-{page}-{name}.png")))?;
            }
            view.pick = calendar::Pick::Months;
            let picture = calendar.picture(settings, view, &colors, back)?;
            picture.save_png(&folder.join(format!("calendar-months-{name}.png")))?;
        }
        Ok(())
    }

    #[test]
    fn pictures() {
        let folder = std::env::current_exe().unwrap().with_file_name("pictures");
        std::fs::create_dir_all(&folder).unwrap();
        let (settings, pins) = load(&config::test_folder());
        render(&Ui::new().unwrap(), &folder, &settings, &pins).unwrap();
    }
}
