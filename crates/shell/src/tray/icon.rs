//! The icons of the notification area and what apps say about them. No windows of the dock here.

use std::sync::Arc;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::GUID;

/// What an app sends with `Shell_NotifyIcon`. Handles have 32 bits in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub action: u32,
    window: usize,
    id: u32,
    flags: u32,
    callback: u32,
    icon: usize,
    tip: String,
    state: u32,
    state_mask: u32,
    version: u32,
    guid: GUID,
    /// The text and title of a balloon (`NIF_INFO`).
    info: String,
    info_title: String,
}

/// The numbers of a message one after another.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (now, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*now)
    }
    fn number(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn text(&mut self, units: usize) -> Option<String> {
        let (now, rest) = self.0.split_at_checked(units * 2)?;
        self.0 = rest;
        let units = now.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b));
        let units: Vec<u16> = units.take_while(|&u| u != 0).collect();
        Some(String::from_utf16_lossy(&units))
    }
}

/// A window or an icon: Windows sends only 32 bits, the rest repeats the sign.
fn handle(n: u32) -> usize {
    n as i32 as isize as usize
}

impl Message {
    pub fn read(data: &[u8]) -> Option<Message> {
        let mut r = Reader(data);
        r.number()?;
        let action = r.number()?;
        r.number()?;
        let (window, id, flags, callback, icon) = (
            r.number()?,
            r.number()?,
            r.number()?,
            r.number()?,
            r.number()?,
        );
        let tip = r.text(128)?;
        let (state, state_mask) = (r.number()?, r.number()?);
        let info = r.text(256)?;
        let version = r.number()?;
        let info_title = r.text(64)?;
        r.number()?;
        let (a, b, c, d) = (
            r.number()?,
            u16::from_le_bytes(r.take()?),
            u16::from_le_bytes(r.take()?),
            r.take()?,
        );
        Some(Message {
            action,
            window: handle(window),
            id,
            flags,
            callback,
            icon: handle(icon),
            tip,
            state,
            state_mask,
            version,
            guid: GUID::from_values(a, b, c, d),
            info,
            info_title,
        })
    }

    /// A balloon the app wants to show: its title (may be empty) and text.
    pub fn balloon(&self) -> Option<(&str, &str)> {
        let action = NOTIFY_ICON_MESSAGE(self.action);
        let shown = (action == NIM_ADD || action == NIM_MODIFY) && self.has(NIF_INFO);
        (shown && !self.info.trim().is_empty())
            .then_some((self.info_title.trim(), self.info.trim()))
    }

    fn has(&self, flag: NOTIFY_ICON_DATA_FLAGS) -> bool {
        self.flags & flag.0 != 0
    }
}

/// An own copy of an icon, the app may destroy its own.
#[derive(Debug, PartialEq)]
pub struct IconHandle(usize);

impl IconHandle {
    pub(crate) fn copy(icon: usize) -> Option<Arc<IconHandle>> {
        // SAFETY: a plain call, it fails for an icon that is gone.
        let copy = unsafe { CopyIcon(HICON(icon as *mut _)) }.ok()?;
        Some(Arc::new(IconHandle(copy.0 as usize)))
    }

    pub fn get(&self) -> HICON {
        HICON(self.0 as *mut _)
    }
}

impl Drop for IconHandle {
    fn drop(&mut self) {
        // SAFETY: the own copy.
        let _ = unsafe { DestroyIcon(self.get()) };
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayIcon {
    window: usize,
    id: u32,
    guid: GUID,
    callback: u32,
    version: u32,
    pub hidden: bool,
    pub title: String,
    pub icon: Option<Arc<IconHandle>>,
    /// The program of the icon.
    pub path: String,
    /// Where it is drawn, for apps that ask.
    pub place: Option<RECT>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseEvent {
    Enter,
    Leave,
    Down(MouseButton),
    DoubleClick(MouseButton),
    Up(MouseButton),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// The messages Explorer sends for it.
fn mouse_messages(event: MouseEvent, version: u32) -> Vec<u32> {
    use MouseButton::*;
    let mut all = vec![match event {
        MouseEvent::Enter => 0x02A1, // WM_MOUSEHOVER
        MouseEvent::Leave => 0x02A3, // WM_MOUSELEAVE
        MouseEvent::Down(Left) => WM_LBUTTONDOWN,
        MouseEvent::Down(Right) => WM_RBUTTONDOWN,
        MouseEvent::Down(Middle) => WM_MBUTTONDOWN,
        MouseEvent::DoubleClick(Left) => WM_LBUTTONDBLCLK,
        MouseEvent::DoubleClick(Right) => WM_RBUTTONDBLCLK,
        MouseEvent::DoubleClick(Middle) => WM_MBUTTONDBLCLK,
        MouseEvent::Up(Left) => WM_LBUTTONUP,
        MouseEvent::Up(Right) => WM_RBUTTONUP,
        MouseEvent::Up(Middle) => WM_MBUTTONUP,
    }];
    all.extend(match event {
        MouseEvent::Enter if version > 3 => Some(NIN_POPUPOPEN),
        MouseEvent::Leave if version > 3 => Some(NIN_POPUPCLOSE),
        // documented for version 4, but Explorer does it for 3 as well
        MouseEvent::Up(Left) if version >= 3 => Some(NIN_SELECT),
        MouseEvent::Up(Right) if version >= 3 => Some(WM_CONTEXTMENU),
        _ => None,
    });
    all
}

impl TrayIcon {
    fn is(&self, window: usize, id: u32, guid: &GUID) -> bool {
        (self.window == window && self.id == id) || (*guid != GUID::zeroed() && self.guid == *guid)
    }

    pub fn window(&self) -> HWND {
        HWND(self.window as *mut _)
    }

    /// The GUID of the icon as text (zeros when the app gave none).
    pub fn guid_text(&self) -> String {
        format!("{:?}", self.guid).to_lowercase()
    }

    /// How the icon is kept in `tray.json`.
    pub fn identifier(&self) -> String {
        if self.guid != GUID::zeroed() {
            return self.guid_text();
        }
        format!("{}:{}:{}", self.path, self.id, self.title)
    }

    /// Is this the icon kept under the identifier? Its number or its title may have changed.
    pub fn matches(&self, identifier: &str) -> bool {
        let other = identifier.to_lowercase();
        if self.guid != GUID::zeroed() || self.path.is_empty() {
            return other == self.guid_text();
        }
        let path = self.path.to_lowercase();
        let Some(rest) = other.strip_prefix(&path).and_then(|r| r.strip_prefix(':')) else {
            return false;
        };
        rest.starts_with(&self.id.to_string())
            || rest
                .split_once(':')
                .is_some_and(|(_, title)| title == self.title.to_lowercase())
    }

    /// Not hidden by its app and not shown by the dock in another way. `signs` = the status signs of the dock are on,
    /// `security` = the dock shows the state of Windows Security.
    pub fn shown(&self, signs: bool, security: bool) -> bool {
        // network, power, volume, removable drives, Bluetooth: the dock draws them itself
        const OWN: [GUID; 5] = [
            GUID::from_u128(0x7820ae74_23e3_4229_82c1_e41cb67d5b9c),
            GUID::from_u128(0x7820ae75_23e3_4229_82c1_e41cb67d5b9c),
            GUID::from_u128(0x7820ae73_23e3_4229_82c1_e41cb67d5b9c),
            GUID::from_u128(0x7820ae78_23e3_4229_82c1_e41cb67d5b9c),
            GUID::from_u128(0x6da68f06_00f1_4e6e_8158_7f1ffd4f9db9),
        ];
        let program = self.path.rsplit('\\').next().unwrap_or_default();
        let program = program.to_lowercase();
        let updates = [
            "monotificationux.exe",
            "musnotifyicon.exe",
            "musnotification.exe",
            "hemilauncher.exe",
        ];
        !self.hidden
            && !OWN.contains(&self.guid)
            && !(signs && updates.contains(&program.as_str()))
            && !(security && self.is_security())
    }

    /// The icon of Windows Security: by its program, or by its GUID when the program could not be read.
    pub fn is_security(&self) -> bool {
        const SECURITY: GUID = GUID::from_u128(0xba82e2dc_f405_47ad_b032_cf0faa0e3933);
        let program = self.path.rsplit('\\').next().unwrap_or_default();
        program.eq_ignore_ascii_case("securityhealthsystray.exe") || self.guid == SECURITY
    }

    /// Tells the app about the mouse, as Explorer does. `at` = the place on the screen.
    pub fn mouse(&self, event: MouseEvent, at: POINT) {
        if matches!(event, MouseEvent::Down(_) | MouseEvent::DoubleClick(_)) {
            // the app may come to the front: its menu closes after a click elsewhere only then
            let mut process = 0;
            // SAFETY: a local value.
            unsafe {
                GetWindowThreadProcessId(self.window(), Some(&mut process));
                let _ = AllowSetForegroundWindow(process);
            }
        }
        for message in mouse_messages(event, self.version) {
            let (w, l) = self.parameters(message, at);
            // SAFETY: numbers only; it does not wait for the app.
            let _ = unsafe { SendNotifyMessageW(self.window(), self.callback, w, l) };
        }
    }

    fn parameters(
        &self,
        message: u32,
        at: POINT,
    ) -> (
        windows::Win32::Foundation::WPARAM,
        windows::Win32::Foundation::LPARAM,
    ) {
        let (w, l) = if self.version > 3 {
            (pack(at.x, at.y), message | self.id << 16)
        } else {
            (self.id, message)
        };
        (
            windows::Win32::Foundation::WPARAM(w as usize),
            windows::Win32::Foundation::LPARAM(l as isize),
        )
    }
}

/// Two numbers of 16 bits in one.
pub fn pack(low: i32, high: i32) -> u32 {
    (low as u32 & 0xFFFF) | (high as u32) << 16
}

#[derive(Debug, Default)]
pub struct Icons {
    pub all: Vec<TrayIcon>,
}

impl Icons {
    /// The name of the icon a message is for: its tip, or else its program.
    pub fn name_of(&mut self, m: &Message) -> String {
        let Some(i) = self.find(m) else {
            return String::new();
        };
        let icon = &self.all[i];
        let program = std::path::Path::new(&icon.path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let tip = icon.title.lines().next().unwrap_or_default().trim();
        if tip.is_empty() {
            program
        } else {
            tip.to_string()
        }
    }

    /// The program of the icon a message is for (empty when unknown).
    pub fn path_of(&mut self, m: &Message) -> String {
        self.find(m)
            .map(|i| self.all[i].path.clone())
            .unwrap_or_default()
    }

    fn find(&mut self, m: &Message) -> Option<usize> {
        self.all
            .iter()
            .position(|i| i.is(m.window, m.id, &m.guid_if_any()))
    }

    /// True when the message was for an icon here (it does not go to Explorer then).
    pub fn apply(&mut self, m: &Message) -> bool {
        let action = NOTIFY_ICON_MESSAGE(m.action);
        // an icon without a window is known only by its GUID, and cannot be new
        if m.window == 0 && (m.guid_if_any() == GUID::zeroed() || action == NIM_ADD) {
            return false;
        }
        let found = self.find(m);
        match action {
            NIM_ADD | NIM_MODIFY => {
                let known = found.is_some();
                let at = found.unwrap_or_else(|| {
                    self.all.push(TrayIcon::default());
                    self.all.len() - 1
                });
                if !known && m.window == 0 {
                    self.all.pop();
                    return false;
                }
                self.all[at].update(m);
                // a change of an icon not seen before: the app learns that and adds it again
                known || action == NIM_ADD
            }
            NIM_DELETE => {
                if let Some(i) = found {
                    self.all.remove(i);
                }
                found.is_some()
            }
            NIM_SETVERSION if m.version > 4 => false,
            NIM_SETVERSION => {
                if let Some(i) = found {
                    self.all[i].version = m.version;
                }
                true
            }
            _ => true,
        }
    }

    /// Icons whose app ended without taking them away. True when there were some.
    pub fn forget_dead(&mut self) -> bool {
        let before = self.all.len();
        // SAFETY: a plain call, also for windows that are gone.
        self.all
            .retain(|i| unsafe { IsWindow(Some(i.window())) }.as_bool());
        // the program of an icon whose process could not be asked when it came: asked again (once a second)
        let mut found = false;
        for i in self.all.iter_mut().filter(|i| i.path.is_empty()) {
            if let Some(path) = program_of(i.window()) {
                i.path = path;
                found = true;
            }
        }
        self.all.len() != before || found
    }

    /// Where an icon is: `Shell_NotifyIconGetRect`. Part 1 asks for the place, 2 for the size.
    pub fn place(&self, data: &[u8]) -> Option<u32> {
        let mut r = Reader(data);
        r.number()?;
        let part = r.number()?;
        r.number()?;
        r.number()?;
        let (window, id) = (handle(r.number()?), r.number()?);
        let (a, b, c, d) = (
            r.number()?,
            u16::from_le_bytes(r.take()?),
            u16::from_le_bytes(r.take()?),
            r.take()?,
        );
        let guid = GUID::from_values(a, b, c, d);
        let icon = self.all.iter().find(|i| i.is(window, id, &guid))?;
        let p = icon.place?;
        match part {
            1 => Some(pack(p.left, p.top)),
            2 => Some(pack(p.right - p.left, p.bottom - p.top)),
            _ => None,
        }
    }
}

impl Message {
    /// Without its flag the GUID is only what was left in the memory of the app.
    fn guid_if_any(&self) -> GUID {
        if self.has(NIF_GUID) {
            self.guid
        } else {
            GUID::zeroed()
        }
    }
}

impl TrayIcon {
    fn update(&mut self, m: &Message) {
        // the state counts where its mask says so; some icons (VPN) stayed hidden otherwise
        if m.has(NIF_STATE) && m.state_mask & NIS_HIDDEN.0 != 0 {
            self.hidden = m.state & NIS_HIDDEN.0 != 0;
        }
        if m.has(NIF_TIP) && !m.tip.is_empty() {
            self.title.clone_from(&m.tip);
        }
        if m.has(NIF_ICON) {
            self.icon = if m.icon == 0 {
                None
            } else {
                // an icon that cannot be read: the old one stays
                IconHandle::copy(m.icon).or(self.icon.take())
            };
        }
        if m.window != 0 {
            // read again while unknown: the process could not be asked when the icon came (the user's laptop showed
            // Windows Security in the area instead of the shield)
            if self.window != m.window || self.path.is_empty() {
                self.path = program_of(HWND(m.window as *mut _)).unwrap_or_default();
            }
            (self.window, self.id) = (m.window, m.id);
        }
        if m.has(NIF_GUID) {
            self.guid = m.guid;
        }
        if (1..=4).contains(&m.version) {
            self.version = m.version;
        }
        if m.has(NIF_MESSAGE) {
            self.callback = m.callback;
        }
    }
}

/// The program file of a window.
pub fn program_of(window: HWND) -> Option<String> {
    crate::programs::program(crate::taskbar::process_of(window))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEAM: &str = r"C:\Steam\steam.exe";

    /// The bytes an app sends.
    fn bytes(action: u32, window: u32, id: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b: Vec<u8> = [0x3475_3423, action, 956, window, id, flags, 0x8001, 0]
            .iter()
            .flat_map(|n: &u32| n.to_le_bytes())
            .collect();
        b.extend(tip.encode_utf16().flat_map(u16::to_le_bytes));
        b.resize(964, 0);
        b
    }

    fn message(action: u32, id: u32, flags: u32, tip: &str) -> Message {
        Message::read(&bytes(action, 0x1_0002, id, flags, tip)).expect("message")
    }

    #[test]
    fn reads_what_apps_send() {
        let m = message(0, 7, 5, "Hlasitost: 50 %");
        assert_eq!((m.action, m.window, m.id), (0, 0x1_0002, 7));
        assert_eq!((m.callback, m.tip.as_str()), (0x8001, "Hlasitost: 50 %"));
        assert_eq!(Message::read(&[0; 100]), None);
        let mut b = bytes(1, 1, 1, 0x20, "");
        b[944..960].copy_from_slice(&[
            0x74, 0xae, 0x20, 0x78, 0xe3, 0x23, 0x29, 0x42, 0x82, 0xc1, 0xe4, 0x1c, 0xb6, 0x7d,
            0x5b, 0x9c,
        ]);
        b[808..812].copy_from_slice(&4u32.to_le_bytes());
        let m = Message::read(&b).unwrap();
        assert_eq!(
            m.guid,
            GUID::from_u128(0x7820ae74_23e3_4229_82c1_e41cb67d5b9c)
        );
        assert_eq!(m.version, 4);
    }

    #[test]
    fn icons_come_change_and_go() {
        let mut icons = Icons::default();
        assert!(icons.apply(&message(0, 1, 5, "A")));
        assert!(icons.apply(&message(1, 1, 4, "B")));
        assert_eq!((icons.all.len(), icons.all[0].title.as_str()), (1, "B"));
        // an unknown one is shown, but the app is told that it was not there
        assert!(!icons.apply(&message(1, 2, 4, "C")));
        assert_eq!(icons.all.len(), 2);
        assert!(icons.apply(&message(2, 1, 0, "")));
        assert!(!icons.apply(&message(2, 1, 0, "")));
        assert_eq!(icons.all[0].title, "C");
        let no_window = Message::read(&bytes(0, 0, 3, 4, "D")).unwrap();
        assert!(!icons.apply(&no_window));
        assert_eq!(icons.all.len(), 1);
    }

    #[test]
    fn hidden_only_with_the_mask() {
        let mut icons = Icons::default();
        let mut m = message(0, 1, NIF_STATE.0, "");
        m.state = 1;
        icons.apply(&m);
        assert!(!icons.all[0].hidden);
        m.state_mask = 1;
        icons.apply(&m);
        assert!(icons.all[0].hidden && !icons.all[0].shown(false, false));
    }

    #[test]
    fn kept_icons_are_found_again() {
        let icon = TrayIcon {
            path: STEAM.into(),
            id: 2,
            title: "Steam".into(),
            ..Default::default()
        };
        assert_eq!(icon.identifier(), r"C:\Steam\steam.exe:2:Steam");
        assert!(icon.matches(&icon.identifier()));
        assert!(icon.matches(r"C:\STEAM\steam.exe:2:another title"));
        assert!(icon.matches(r"C:\Steam\steam.exe:9:Steam"));
        assert!(!icon.matches(r"C:\Steam\steam.exe:9:Other"));
        assert!(!icon.matches(r"C:\Steam\steam.exe.old:2:Steam"));
        let network = TrayIcon {
            guid: GUID::from_u128(0x7820ae74_23e3_4229_82c1_e41cb67d5b9c),
            ..icon
        };
        assert_eq!(network.identifier(), "7820ae74-23e3-4229-82c1-e41cb67d5b9c");
        assert!(!network.shown(false, false));
    }

    #[test]
    fn messages_for_the_mouse() {
        use MouseButton::*;
        assert_eq!(mouse_messages(MouseEvent::Up(Left), 0), [WM_LBUTTONUP]);
        let version3 = mouse_messages(MouseEvent::Up(Right), 3);
        assert_eq!(version3, [WM_RBUTTONUP, WM_CONTEXTMENU]);
        let mut icon = TrayIcon {
            id: 5,
            ..Default::default()
        };
        let at = POINT { x: -10, y: 20 };
        let numbers = |i: &TrayIcon| {
            let (w, l) = i.parameters(WM_LBUTTONUP, at);
            (w.0, l.0)
        };
        assert_eq!(numbers(&icon), (5, 0x202));
        icon.version = 4;
        assert_eq!(numbers(&icon), (0x0014_FFF6, 0x0005_0202));
    }

    #[test]
    fn place_of_an_icon() {
        let mut icons = Icons::default();
        icons.apply(&message(0, 7, 4, "A"));
        let ask = |part: u32| -> Vec<u8> {
            let head = [0x3475_3423, part, 32, 0, 0x1_0002, 7, 0, 0, 0, 0];
            head.iter().flat_map(|n: &u32| n.to_le_bytes()).collect()
        };
        assert_eq!(icons.place(&ask(1)), None);
        icons.all[0].place = Some(RECT {
            left: 100,
            top: 200,
            right: 124,
            bottom: 230,
        });
        assert_eq!(icons.place(&ask(1)), Some(200 << 16 | 100));
        assert_eq!(icons.place(&ask(2)), Some(30 << 16 | 24));
    }
}
