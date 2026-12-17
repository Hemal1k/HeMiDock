//! The settings in `settings.json`, the same file as HeMiDock has: same keys, order, limits and conversions of older versions.

use crate::json;
use serde_json::{Map, Value};

/// The lowest height of the notifications of the calendar set with the mouse (points): their head and one line
/// (the user, 2026-12-09: the calendar could not be made shorter at 130).
pub const CALENDAR_NOTES_LEAST: f64 = 78.0;

/// How a value of the file becomes a value of a setting, and back.
trait Field: Sized {
    fn read(v: &Value) -> Option<Self>;
    fn write(&self, out: &mut String);
    fn value(&self) -> Value;
}

/// A number also from a switch or a text.
fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(*b as u8 as f64),
        Value::String(s) => s.trim().parse().ok(),
        _ => v.as_f64(),
    }
}

impl Field for bool {
    fn read(v: &Value) -> Option<bool> {
        match v {
            Value::String(s) => s.trim().to_ascii_lowercase().parse().ok(),
            _ => number(v).map(|n| n != 0.0),
        }
    }
    fn write(&self, out: &mut String) {
        out.push_str(if *self { "true" } else { "false" });
    }
    fn value(&self) -> Value {
        Value::Bool(*self)
    }
}

impl Field for i32 {
    fn read(v: &Value) -> Option<i32> {
        let n = number(v)?.round_ties_even();
        (n >= i32::MIN as f64 && n <= i32::MAX as f64).then_some(n as i32)
    }
    fn write(&self, out: &mut String) {
        out.push_str(&self.to_string());
    }
    fn value(&self) -> Value {
        Value::from(*self)
    }
}

impl Field for f64 {
    fn read(v: &Value) -> Option<f64> {
        number(v)
    }
    fn write(&self, out: &mut String) {
        out.push_str(&self.to_string());
    }
    fn value(&self) -> Value {
        Value::from(*self)
    }
}

impl Field for String {
    fn read(v: &Value) -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Bool(b) => Some(if *b { "True" } else { "False" }.into()),
            _ => v.as_f64().map(|n| n.to_string()),
        }
    }
    fn write(&self, out: &mut String) {
        json::text(out, self);
    }
    fn value(&self) -> Value {
        Value::String(self.clone())
    }
}

// The defaults follow the layout of the user (2026-12-07): sizes, look, Start, calendar and top bar from the real
// settings; what depends on the PC (battery, hardware, light mode, shortcuts, zones) keeps its default.
macro_rules! settings {
    ($($(#[$doc:meta])* $name:ident $key:ident: $kind:ty = $default:literal $(in $low:literal ..= $high:literal)? ,)*) => {
        #[derive(Clone, Debug, PartialEq)]
        pub struct Settings {
            $($(#[$doc])* pub $name: $kind,)*
        }

        impl Default for Settings {
            fn default() -> Self {
                Settings { $($name: $default.into(),)* }
            }
        }

        impl Settings {
            pub const KEYS: &[&str] = &[$(stringify!($key)),*];

            /// In the order of the keys: some values change others (see `fix`).
            fn set_all(&mut self, values: &Map<String, Value>) {
                $(if let Some(v) = values.get(stringify!($key)).and_then(<$kind>::read) {
                    self.$name = v $(.clamp($low, $high))?;
                    self.fix(stringify!($key));
                })*
            }

            /// The value of a key of the file; None for a key that is not there.
            pub fn get(&self, key: &str) -> Option<Value> {
                match key {
                    $(stringify!($key) => Some(self.$name.value()),)*
                    _ => None,
                }
            }

            /// Sets a key of the file as reading the file would (limits and the values it changes); false for an unknown
            /// key or a value of another kind.
            pub fn set(&mut self, key: &str, v: &Value) -> bool {
                $(if key == stringify!($key) {
                    let Some(v) = <$kind>::read(v) else { return false };
                    self.$name = v $(.clamp($low, $high))?;
                    self.fix(stringify!($key));
                    return true;
                })*
                false
            }

            /// The text of the file, exactly as HeMiDock writes it.
            pub fn to_json(&self) -> String {
                let mut out = String::from("{");
                $(json::key(&mut out, stringify!($key), 1);
                self.$name.write(&mut out);)*
                json::close(&mut out, '}', 0);
                out
            }
        }
    };
}

settings! {
    /// Thin lines between the Start buttons, the apps and the tray (the gaps stay either way).
    show_separators ShowSeparators: bool = false,
    /// What shows the icon under the mouse: 0 = magnification, 1 = highlight (a background behind it), 2 = both.
    hover_effect HoverEffect: i32 = 2 in 0..=2,
    /// Windows settings and tools in the results.
    search_windows_settings SearchWindowsSettings: bool = true,
    /// Settings of HeMiDock itself in the results.
    search_dock_settings SearchDockSettings: bool = true,
    /// Files and folders (Windows Search index) in the results.
    search_files SearchFiles: bool = true,
    /// Apps in the results of the search.
    search_apps SearchApps: bool = true,
    /// Order of the day and the month in the date: 0 = by the region of Windows, 1 = day first, 2 = month first.
    date_order DateOrder: i32 = 0 in 0..=2,
    /// Numbers of the weeks in the calendar.
    calendar_week_numbers CalendarWeekNumbers: bool = false,
    /// Width of the calendar and notifications (px), changed with the mouse in edit mode.
    calendar_width CalendarWidth: f64 = 340.0 in 340.0..=760.0,
    /// Height of the notifications card (px; 0 = by its content), changed with the mouse in edit mode.
    calendar_notif_height CalendarNotifHeight: f64 = 0.0,
    /// First day of the week in the calendar: 0 = by the region of Windows, 1 = Monday, 2 = Sunday.
    calendar_first_day CalendarFirstDay: i32 = 0 in 0..=2,
    /// Clock: 0 = the date under the time, 1 = on one line.
    clock_line ClockLine: i32 = 0 in 0..=1,
    /// Where the calendar takes appointments from: 0 = nowhere, 1 = Outlook, 2 = an internet calendar (.ics).
    calendar_source CalendarSource: i32 = 0 in 0..=2,
    /// Units and currencies in the results ("10 km in mi", "100 EUR"); see Converter.
    search_conversions SearchConversions: bool = true,
    /// Where the windows of apps open (see AppRules).
    app_rules AppRules: String = "",
    /// A planned shutdown, so a restart of the dock keeps showing it ("set|at" in ticks, see KeepAwake).
    planned_shutdown PlannedShutdown: String = "",
    /// The weather among the status icons (the city goes to the service Open-Meteo, see Weather).
    weather_on WeatherOn: bool = false,
    weather_city WeatherCity: String = "",
    /// Texts copied since the start of the app in the results of the search (see ClipboardHistory).
    search_clipboard SearchClipboard: bool = false,
    /// Own shortcuts of the actions ("id=modifiers:key|…", see Hotkeys; empty = defaults).
    hotkeys Hotkeys: String = "",
    /// The Win key alone and Ctrl+Esc open the HeMiDock Start menu.
    key_start KeyStart: bool = true,
    /// Win+S opens the Start menu with the search.
    key_search KeySearch: bool = true,
    /// Win+X opens the menu of the Start button.
    key_power_menu KeyPowerMenu: bool = true,
    /// Win+A opens the control center of HeMiDock instead of the quick settings of Windows (off by default).
    key_control KeyControl: bool = false,
    /// With several monitors a dock on each of them (otherwise only on DockMonitor).
    dock_all_monitors DockAllMonitors: bool = true,
    /// The dock made longer by hand (points; 0 = as long as its content): the free room comes after the apps.
    dock_min_length DockMinLength: f64 = 0.0 in 0.0..=8000.0,
    /// Dragging the ends of the dock changes the spacing of the icons instead of adding free room after them.
    widen_spreads_icons WidenSpreadsIcons: bool = false,
    /// With a dock on each monitor, which of them have the clock, the status icons and the notification area: 0 the main dock, 1 all of them, 2 + n the dock of monitor n.
    status_monitor StatusMonitor: i32 = 0 in 0..=10,
    /// Monitor of the dock: 0 = the main monitor, 1, 2 … = the other monitors (in the order of Monitors.All).
    dock_monitor DockMonitor: i32 = 0 in 0..=8,
    /// Screen edge of the dock: 0 = bottom, 1 = left, 2 = right, 3 = top.
    dock_position DockPosition: i32 = 0 in 0..=3,
    /// Language of the app: 0 = follow Windows, 1 = English, 2 = Czech.
    language Language: i32 = 0 in 0..=2,
    /// 0 = follow Windows (light / dark mode), 1 = always light, 2 = always dark.
    theme_mode ThemeMode: i32 = 0 in 0..=2,
    /// Look of the Start button: 0 = logo, 1 = logo in one colour, 2 = app grid, 3 = app grid in one colour, 4 = own picture.
    start_icon_look StartIconLook: i32 = 0 in 0..=4,
    /// Own picture of the Start button (a copy in the settings folder, or an .exe / shortcut whose icon is used).
    start_button_image StartButtonImage: String = "",
    /// Size of app icons (px).
    icon_size IconSize: f64 = 34.0 in 24.0..=96.0,
    /// Gap between icons (px).
    icon_spacing IconSpacing: f64 = 13.0 in 0.0..=40.0,
    /// Size of the icons in the dock (% of IconSize, which sets the size of the dock itself).
    icon_scale IconScale: f64 = 100.0 in 50.0..=150.0,
    /// Colour of the parts of the app: 0 = the accent colour of Windows, 1 = AccentColor.
    accent_mode AccentMode: i32 = 0 in 0..=1,
    accent_color AccentColor: String = "#5B5FC7",
    /// The Downloads button among Search, Task view and Recycle Bin.
    show_downloads ShowDownloads: bool = false,
    /// With the top bar on: Search, Task view, Recycle Bin and Downloads are on it (otherwise in the dock).
    sys_icons_on_bar SysIconsOnBar: bool = true,
    /// Quick buttons of the control center moved to the top bar (ids separated by |).
    top_bar_widgets TopBarWidgets: String = "",
    /// Width of the side column of the two-column Start (edit mode: with the mouse).
    classic_side_width ClassicSideWidth: i32 = 191 in 160..=320,
    /// The key held while dragging a window into a zone: 0 = Shift, 1 = Ctrl, 2 = Alt.
    zone_key ZoneKey: i32 = 0 in 0..=2,
    /// A click on the system menu of the top bar opens Start (right click: its menu).
    top_bar_system_start TopBarSystemStart: bool = false,
    /// Own zone layouts, one per line: "name TAB zones", the zones x,y,width,height in percent separated by ;. Earlier versions had one own layout without a name (only the zones).
    zone_custom ZoneCustom: String = "",
    /// Address or file of an internet calendar (.ics).
    calendar_ics CalendarIcs: String = "",
    /// Window manager: a window dragged with Shift held falls into a zone of the screen.
    zones_on ZonesOn: bool = false,
    /// Programs whose tray icons are not shown at all (paths separated by |; Settings → Status icons).
    tray_hidden TrayHidden: String = "",
    /// 0 two columns, 1 three columns, 2 four quarters, 3 large left and two right, 5 large right and two left; 10 + n the own layout n (4 = the one own layout of earlier versions, the same as 10).
    zone_layout ZoneLayout: i32 = 3 in 0..=1009,
    /// The same for the icons that are not apps: Start, Search, Task view and Recycle Bin.
    sys_icon_scale SysIconScale: f64 = 100.0 in 50.0..=150.0,
    /// Magnification of the icon under the cursor (1 = none).
    magnification Magnification: f64 = 1.15 in 1.0..=2.0,
    /// Magnified icons stay inside the dock (they grow only into the room smaller icons leave, nothing is pushed aside).
    magnify_inside MagnifyInside: bool = false,
    /// Corner radius of the dock (px).
    rounding Rounding: f64 = 8.0 in 0.0..=40.0,
    /// Opacity of the dock tint (%).
    background_opacity BackgroundOpacity: f64 = 30.0 in 10.0..=100.0,
    /// Distance of the dock from the bottom screen edge (px).
    bottom_margin BottomMargin: f64 = 2.0 in 0.0..=60.0,
    show_start_button ShowStartButton: bool = true,
    /// Search and Task view buttons next to Start.
    show_search_buttons ShowSearchButtons: bool = false,
    /// Task view button next to Start (the search button is ShowSearchButtons).
    show_task_view_button ShowTaskViewButton: bool = false,
    show_running_indicator ShowRunningIndicator: bool = true,
    /// Icon bounces while an app starts and when a window asks for attention.
    launch_animation LaunchAnimation: bool = true,
    /// Speed of all animations (magnification, reordering, pop-ups): 0 = slow, 1 = normal, 2 = fast, 3 = off.
    animation_speed AnimationSpeed: i32 = 1 in 0..=3,
    show_desktop_button ShowDesktopButton: bool = true,
    /// The dock slides away and does not reserve screen space.
    auto_hide AutoHide: bool = false,
    /// Auto-hide only while a window covers the dock – otherwise it stays visible.
    auto_hide_dodge AutoHideDodge: bool = false,
    /// Virtual desktops of Windows in the dock: the current one, a click switches (off by default).
    show_desktops ShowDesktops: bool = false,
    /// Frosted glass: 0 = follow Windows ("Transparency effects"), 1 = always on, 2 = off.
    glass_mode GlassMode: i32 = 0 in 0..=2,
    /// Lighter drawing switched on by the user (off by default).
    low_graphics_on LowGraphicsOn: bool = false,
    /// Lighter drawing also in energy saver mode or while the battery is low (on by default): energy / battery saver, or on battery at 20 % or less.
    low_graphics_on_battery LowGraphicsOnBattery: bool = true,
    /// Icon among the status icons while a removable drive is connected (a click: open / eject).
    show_removable ShowRemovable: bool = true,
    /// Order of the parts of the control center (ids of QuickLayout.Sections, separated by |; empty = default).
    quick_sections QuickSections: String = "",
    /// Order of the quick buttons of the control center (ids of QuickLayout.Tiles).
    quick_tiles QuickTiles: String = "",
    /// Hidden parts and quick buttons of the control center ("*" until the default is chosen by what the PC has).
    quick_hidden QuickHidden: String = "*",
    /// Edit mode of the dock, which also shows all options of the settings: spaces between icons, own names and pictures of pinned apps in the menus; spaces are outlined so they can be found.
    dock_edit_mode DockEditMode: bool = false,
    /// Top bar (like macOS / GNOME, off by default): the notification area, status icons, keyboard language, clock and virtual desktops move from the dock to a bar along the top edge – the dock keeps Start and the apps.
    top_bar TopBar: bool = false,
    /// Clock in the top bar: 0 = left, 1 = in the middle (GNOME), 2 = right (macOS).
    top_bar_clock_pos TopBarClockPos: i32 = 1 in 0..=2,
    /// Parts of the top bar moved in edit mode: "left ids;middle ids;right ids" (ids separated by |; empty = default).
    top_bar_order TopBarOrder: String = "",
    /// Name of the active app on the left of the top bar (a click: its windows and actions).
    top_bar_app_name TopBarAppName: bool = false,
    /// Height of the top bar (px).
    top_bar_height TopBarHeight: f64 = 32.0 in 24.0..=44.0,
    /// System menu on the very left of the top bar (settings, Task Manager, lock, sleep, restart, shut down).
    top_bar_system_menu TopBarSystemMenu: bool = true,
    /// The top bar hides and shows when the mouse reaches the top screen edge (off by default).
    top_bar_auto_hide TopBarAutoHide: bool = false,
    /// What is playing (title, play / pause) in the top bar.
    top_bar_media TopBarMedia: bool = true,
    show_caps_lock ShowCapsLock: bool = false,
    /// Num Lock while it is on (in the dock or the top bar; off by default).
    show_num_lock ShowNumLock: bool = false,
    /// Video memory of the graphics card in the system monitor.
    monitor_vram MonitorVram: bool = true,
    /// What the system monitor shows: processor, memory, graphics card, network speed.
    monitor_cpu MonitorCpu: bool = true,
    monitor_ram MonitorRam: bool = true,
    monitor_gpu MonitorGpu: bool = true,
    monitor_net MonitorNet: bool = true,
    /// Calendars of Outlook that are not shown (names, separated by |).
    outlook_calendars_hidden OutlookCalendarsHidden: String = "",
    /// Width of a dock at the bottom / top: 0 = as long as its icons, 1 = full width with the icons on the left, 2 = full width with the icons in the middle.
    dock_full DockFull: i32 = 0 in 0..=2,
    /// The guide of the first start was shown (settings of earlier versions count as done).
    setup_done SetupDone: bool = false,
    /// The calendar was switched to the classic Outlook once because it was found (the user, 2026-11-24) – done only once, so that "Nowhere" chosen afterwards stays.
    outlook_offered OutlookOffered: bool = false,
    /// Processor, memory, graphics card and network: a small grid in the dock, one line in the top bar (off by default).
    show_system_monitor ShowSystemMonitor: bool = false,
    /// Do not disturb, VPN and muted microphone among the status icons (on by default – shown only while so).
    show_status_signs ShowStatusSigns: bool = true,
    /// Where the notifications of Windows appear (see ToastMover): 0 = automatic, 1 = at the clock, 2 = top right, 3 = top left, 4 = bottom right (where Windows has them), 5 = bottom left.
    toast_position ToastPosition: i32 = 0 in 0..=5,
    /// Debug mode: what the app does is written into Logs\debug-log-.txt (see Diag; off by default).
    debug_mode DebugMode: bool = false,
    /// Order of the parts of the dock, moved with the mouse in edit mode (ids of MainWindow; empty = default).
    dock_order DockOrder: String = "",
    /// Order of the side column of the two-column Start menu ("a|b;c|d" – groups by ';'; empty = default).
    classic_places_order ClassicPlacesOrder: String = "Documents|Pictures|Music|Videos|Downloads|User folder|This PC|Network|Recycle Bin;Settings|Control Panel|Devices and printers|Task Manager|Run",
    /// Orange microphone icon while an app uses it (the name stays from when it was also the camera).
    show_privacy ShowPrivacy: bool = true,
    /// Orange camera icon while an app uses it (on as the microphone one of earlier versions).
    show_camera_use ShowCameraUse: bool = true,
    /// Orange location pin while an app uses the location (on by default since 2.0.0).
    show_location_use ShowLocationUse: bool = true,
    /// New versions looked for on GitHub after the start and then regularly (on: the update is what the user asked for).
    check_updates CheckUpdates: bool = true,
    /// How often the automatic check looks: 0 every hour, 1 every 3 hours, 2 every 6 hours (default), 3 every 12 hours, 4 once a day.
    update_interval UpdateInterval: i32 = 2 in 0..=4,
    /// A new version found by the automatic check is installed at once (installed dock only; off by default).
    install_updates InstallUpdates: bool = false,
    /// A version the user chose to skip ("1.6.0"): not offered by the automatic check.
    skipped_update SkippedUpdate: String = "",
    /// The shield of Windows Security among the status icons instead of its icon in the notification area (on by default since 2.0.0).
    show_security ShowSecurity: bool = true,
    /// Recycle Bin at the end of the apps (empty / full, drop files on it to delete them).
    show_recycle_bin ShowRecycleBin: bool = false,
    /// Win+1 … Win+9, Win+0 start / switch to the apps of the dock in their order (like the Windows taskbar).
    app_shortcuts AppShortcuts: bool = false,
    /// Live window thumbnails when hovering a running app.
    show_previews ShowPreviews: bool = true,
    /// The shadow around the dock and its windows: 0 = none, more = the small soft shadow of Windows (the default).
    dock_shadow DockShadow: f64 = 35.0 in 0.0..=100.0,
    /// Thin outline around the dock. The line around the dock and around all windows of Windows (see WindowOutlines).
    dock_outline DockOutline: bool = true,
    /// Room between the ends of the dock and the first / last icon (px).
    end_padding EndPadding: f64 = 3.0 in 0.0..=32.0,
    /// How many icons around the cursor grow with the magnification (width of the wave, in icons).
    magnification_spread MagnificationSpread: f64 = 2.5 in 1.5..=6.0,
    /// Name of the app above its icon while the mouse is over it.
    show_app_names ShowAppNames: bool = true,
    /// How long the dock waits before it hides itself (s, auto-hide).
    auto_hide_delay AutoHideDelay: f64 = 0.8 in 0.2..=3.0,
    show_tray_area ShowTrayArea: bool = true,
    tray_icon_size TrayIconSize: f64 = 14.0 in 12.0..=32.0,
    show_wifi ShowWifi: bool = true,
    show_volume ShowVolume: bool = true,
    /// Exact volume (0–100) next to the volume icon.
    show_volume_percent ShowVolumePercent: bool = false,
    /// Bluetooth icon in the dock and the control center – only on devices that have Bluetooth.
    show_bluetooth ShowBluetooth: bool = true,
    /// The top bar shows the charge of the connected Bluetooth devices next to their icon.
    show_bluetooth_battery ShowBluetoothBattery: bool = false,
    show_battery ShowBattery: bool = true,
    show_battery_percent ShowBatteryPercent: bool = true,
    /// Language of the keyboard (CES, ENG …) – only with more than one keyboard; a click switches it.
    show_input_language ShowInputLanguage: bool = true,
    /// Number of new notifications next to the clock (since the calendar was last opened).
    show_notification_count ShowNotificationCount: bool = true,
    /// The light / dark mode of Windows by itself: 0 = by hand (Windows), 1 = sunrise and sunset, 2 = own times.
    os_theme_schedule OsThemeSchedule: i32 = 0 in 0..=2,
    /// Own times of the schedule ("HH:mm"): light from, dark from.
    os_theme_light_at OsThemeLightAt: String = "07:00",
    os_theme_dark_at OsThemeDarkAt: String = "19:00",
    /// A notification of Outlook goes from the notification center once its message is read (off by default).
    remove_read_mail RemoveReadMail: bool = false,
    status_icon_size StatusIconSize: f64 = 14.0 in 12.0..=28.0,
    show_clock ShowClock: bool = true,
    show_date ShowDate: bool = true,
    /// 0 = follow Windows, 1 = 24-hour, 2 = 12-hour.
    clock_mode ClockMode: i32 = 0 in 0..=2,
    show_seconds ShowSeconds: bool = false,
    /// 0 = weekday + date without year, 1 = long date, 2 = short date, 3 = custom format.
    date_mode DateMode: i32 = 0 in 0..=3,
    custom_date_format CustomDateFormat: String = "d MMM yyyy",
    clock_font_size ClockFontSize: f64 = 13.0 in 10.0..=28.0,
    date_font_size DateFontSize: f64 = 11.5 in 8.0..=20.0,
    /// Items hidden in the Start button right-click menu (ids from PowerMenu, separated by |).
    power_menu_hidden PowerMenuHidden: String = "Desktop",
    /// Order of the Start button menu, set in its settings ("a|b;c|d" – groups by ';'; empty = default).
    power_menu_order PowerMenuOrder: String = "",
    /// Order of the power items (Start and "Shut down or sign out"), same form; empty = default.
    start_power_order StartPowerOrder: String = "",
    /// Look of the Start menu: 0 = modern (grid of pinned apps), 1 = two columns (programs and places, the default), 2 = full screen (app overview).
    start_layout StartLayout: i32 = 1 in 0..=2,
    /// Classic Start menu: the column with the user, places and power on the left (otherwise on the right).
    classic_side_left ClassicSideLeft: bool = true,
    /// Two-column Start menu: the search above the apps (0, the default) or under them (1).
    start_search_position StartSearchPosition: i32 = 0 in 0..=1,
    /// Items hidden in the side column of the two-column Start menu (ids from StartSide, separated by |).
    classic_places_hidden ClassicPlacesHidden: String = "Videos|User folder|Network|Recycle Bin|Task Manager|Run",
    /// Items hidden in the power menu of the Start menu (ids from StartSide, separated by |).
    start_power_hidden StartPowerHidden: String = "Hibernate",
    /// Size of the Start menu (px).
    start_width StartWidth: f64 = 570.0 in 460.0..=960.0,
    start_height StartHeight: f64 = 580.0 in 440.0..=960.0,
    /// Icon size of pinned apps in the Start menu (px).
    start_icon_size StartIconSize: f64 = 36.0 in 24.0..=56.0,
    /// The user (picture and name) in the Start menu.
    start_show_user StartShowUser: bool = true,
    /// The power button in the Start menu (was one switch with the user before).
    start_show_power StartShowPower: bool = true,
    /// Own Start menu instead of Windows (Start button, Win key, Ctrl+Esc, Win+S).
    replace_start_menu ReplaceStartMenu: bool = true,
    start_show_recent StartShowRecent: bool = false,
    /// All apps in the Start menu as a grid of icons (like the pinned ones) instead of a list.
    start_apps_grid StartAppsGrid: bool = true,
}

impl Settings {
    /// What a setting changes besides itself.
    fn fix(&mut self, key: &str) {
        match key {
            "ClockFontSize" => self.date_font_size = (self.clock_font_size - 1.5).clamp(8.0, 20.0),
            // the top edge belongs to the top bar
            "TopBar" | "DockPosition" if self.top_bar && self.dock_position == 3 => {
                self.dock_position = 0;
            }
            "DockMinLength" => self.dock_min_length = self.dock_min_length.round_ties_even(),
            "CalendarNotifHeight" => {
                let h = self.calendar_notif_height;
                self.calendar_notif_height = if h <= 0.0 {
                    0.0
                } else {
                    h.clamp(CALENDAR_NOTES_LEAST, 700.0)
                };
            }
            _ => {}
        }
    }

    /// Takes over the keys of a file of settings (an export), the others stay; false when it is not one.
    pub fn apply_json(&mut self, text: &str) -> bool {
        let text = text.trim_start_matches('\u{feff}');
        let Ok(Value::Object(mut values)) = serde_json::from_str(text) else {
            return false;
        };
        values.retain(|_, v| v.is_boolean() || v.is_number() || v.is_string());
        if !convert(&mut values) {
            return false;
        }
        self.set_all(&values);
        true
    }

    /// None when the text is not a file of settings.
    pub fn from_json(text: &str) -> Option<Settings> {
        let text = text.trim_start_matches('\u{feff}');
        let Value::Object(mut values) = serde_json::from_str(text).ok()? else {
            return None;
        };
        values.retain(|_, v| v.is_boolean() || v.is_number() || v.is_string());
        if !convert(&mut values) {
            return None;
        }
        let mut s = Settings::default();
        s.set_all(&values);
        Some(s)
    }
}

/// Keys of earlier versions. False when no key is known (some other file).
fn convert(v: &mut Map<String, Value>) -> bool {
    let is_on = |v: &Map<String, Value>, k: &str| v.get(k) == Some(&Value::Bool(true));
    let num = |v: &Map<String, Value>, k: &str| v.get(k).and_then(Value::as_f64);
    let copy = |v: &mut Map<String, Value>, from: &str, to: &str| {
        if let (false, Some(old)) = (v.contains_key(to), v.get(from).cloned()) {
            v.insert(to.into(), old);
        }
    };
    let set = |v: &mut Map<String, Value>, k: &str, n: Value| {
        v.insert(k.into(), n);
    };

    if let (false, Some(Value::Bool(on))) = (v.contains_key("GlassMode"), v.get("Blur")) {
        let mode = if *on { 0 } else { 2 };
        set(v, "GlassMode", mode.into());
    }
    copy(v, "ShowSearchButtons", "ShowTaskViewButton");
    let no_keys = v.get("Hotkeys").is_none_or(|k| k == "");
    if let (true, Some(Value::Bool(on))) = (no_keys, v.get("Spotlight")) {
        let mods = match num(v, "SpotlightKey").map(|k| k as i32) {
            Some(1) => 8,
            Some(2) => 2,
            _ => 1,
        };
        let keys = if *on {
            format!("spotlight={mods}:32")
        } else {
            "spotlight=0:0".into()
        };
        set(v, "Hotkeys", keys.into());
    }
    if !Settings::KEYS.iter().any(|k| v.contains_key(*k)) {
        return false;
    }
    if !v.contains_key("SetupDone") {
        set(v, "SetupDone", true.into());
    }
    if !v.contains_key("StartIconLook") && v.contains_key("StartButtonStyle") {
        let look = match num(v, "StartButtonStyle").map(|k| k as i32) {
            Some(1) => 2,
            Some(2..=5) => 1,
            Some(6) => 4,
            _ => 0,
        };
        set(v, "StartIconLook", look.into());
    }
    if !v.contains_key("CalendarSource") && is_on(v, "CalendarEvents") {
        set(v, "CalendarSource", 1.into());
    }
    if is_on(v, "NoTransparency") {
        set(v, "GlassMode", 2.into());
    }
    copy(v, "ShowPrivacy", "ShowCameraUse");
    copy(v, "StartShowUser", "StartShowPower");
    if !v.contains_key("DateOrder") {
        if num(v, "DateMode") == Some(4.0) {
            set(v, "DateOrder", 2.into());
            set(v, "DateMode", 2.into());
        }
        if is_on(v, "DateUs") {
            set(v, "DateOrder", 2.into());
        }
    }
    if !v.contains_key("ClockLine") && num(v, "ClockLayout") == Some(2.0) {
        set(v, "ClockLine", 1.into());
    }
    copy(v, "IconScale", "SysIconScale");
    let low = is_on(v, "LowGraphics") || num(v, "LowGraphicsMode") == Some(1.0);
    if !v.contains_key("LowGraphicsOn") && low {
        set(v, "LowGraphicsOn", true.into());
    }
    if !v.contains_key("TopBarClockPos") {
        if is_on(v, "TopBarClockCenter") {
            set(v, "TopBarClockPos", 1.into());
        }
        if num(v, "Rounding") == Some(16.0) {
            set(v, "Rounding", 8.into());
        }
    }
    if let (false, Some(pad)) = (v.contains_key("EndPadding"), num(v, "DockPadding"))
        && pad != 8.0
    {
        set(v, "EndPadding", pad.into());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_and_set_by_key() {
        let mut s = Settings::default();
        for key in Settings::KEYS {
            let v = s.get(key).unwrap();
            assert!(s.set(key, &v), "{key}");
        }
        assert_eq!(s, Settings::default());
        assert!(s.set("HoverEffect", &Value::from(9)));
        assert_eq!(s.hover_effect, 2);
        assert!(!s.set("Nothing", &Value::from(1)));
        assert!(!s.set("ShowClock", &Value::Null));
        assert_eq!(s.get("ShowClock"), Some(Value::Bool(true)));
    }

    fn read(json: &str) -> Settings {
        Settings::from_json(json).expect("settings")
    }

    #[test]
    fn all_settings_there_and_back() {
        assert_eq!(Settings::KEYS.len(), 156);
        let s = Settings {
            weather_city: "Plzeň \"+\" \\ \t".into(),
            magnification: 1.15,
            ..Default::default()
        };
        assert_eq!(read(&s.to_json()), s);
    }

    /// A copy of the real file, when there is one (it is not in git).
    #[test]
    fn the_real_file_stays_the_same() {
        let file = crate::test_folder().join("settings.json");
        if let Ok(text) = std::fs::read_to_string(file) {
            assert_eq!(read(&text).to_json(), text);
        }
    }

    #[test]
    fn limits_and_dependent_values() {
        let s =
            read(r#"{"IconSize": 500, "ClockFontSize": 20, "TopBar": true, "DockPosition": 3}"#);
        assert_eq!(
            (s.icon_size, s.date_font_size, s.dock_position),
            (96.0, 18.5, 0)
        );
        assert_eq!(
            read(r#"{"CalendarNotifHeight": 5}"#).calendar_notif_height,
            CALENDAR_NOTES_LEAST
        );
        let wrong = read(r#"{"IconSize": "big", "ShowClock": null, "Unknown": 1}"#);
        assert_eq!(wrong.icon_size, Settings::default().icon_size);
        assert!(wrong.show_clock);
    }

    #[test]
    fn earlier_versions() {
        assert_eq!(read(r#"{"Blur": false, "ShowClock": true}"#).glass_mode, 2);
        let s = read(
            r#"{"Spotlight": true, "SpotlightKey": 2, "IconScale": 70, "Rounding": 16, "DateMode": 4}"#,
        );
        assert_eq!(s.hotkeys, "spotlight=2:32");
        assert_eq!((s.sys_icon_scale, s.rounding), (70.0, 8.0));
        assert_eq!((s.date_mode, s.date_order), (2, 2));
        assert!(s.setup_done);
        assert!(Settings::from_json(r#"{"name": "another file"}"#).is_none());
        assert!(Settings::from_json("[]").is_none());
    }
}
