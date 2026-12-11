//! A notification of Windows under the own app id of the test version (`HeMi.HeMiDock`): the
//! balloons of the icons of the notification area become notifications, so their message is not lost (asked
//! 2026-12-06: HeMiDock takes them and shows nothing).

use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::HSTRING;

pub const APP_ID: &str = logic::brand::APP_ID;

/// The notifications take the icon of the shortcut in Start with the same app id (the icon of the exe): the picture
/// file older versions named (`IconUri`) is forgotten.
pub fn forget_icon() {
    let key = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
    // SAFETY: plain calls with their strings.
    let _ = unsafe {
        RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from("IconUri"),
        )
    };
}

fn read_user(key: &str, name: &str) -> Option<String> {
    use windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    let mut buffer = [0u16; 256];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: the buffer passes its size in bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    read.is_ok().then(|| {
        let units = (size as usize / 2).saturating_sub(1);
        String::from_utf16_lossy(&buffer[..units.min(buffer.len())])
    })
}

fn write_user(key: &str, name: &str, value: &str) {
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    // SAFETY: the value passes its size in bytes with the closing 0.
    let _ = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            (wide.len() * 2) as u32,
        )
    };
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The XML of a notification with its title, text and the name of the app it comes for.
pub fn xml(title: &str, text: &str, app: &str) -> String {
    let attribution = if app.is_empty() {
        String::new()
    } else {
        format!("<text placement=\"attribution\">{}</text>", escape(app))
    };
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text>{attribution}</binding></visual></toast>",
        escape(title),
        escape(text)
    )
}

/// The programs the balloons shown as notifications came from, by their title (the newest last): their icon in the
/// list of the notifications instead of the icon of the dock (the user, 2026-12-10).
static SOURCES: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

pub fn remember(title: &str, program: &str) {
    if program.is_empty() {
        return;
    }
    if let Ok(mut all) = SOURCES.lock() {
        all.retain(|(t, _)| t != title);
        if all.len() >= 100 {
            all.remove(0);
        }
        all.push((title.to_string(), program.to_string()));
    }
}

/// The program a notification of the dock with this title came from.
pub fn source(title: &str) -> Option<String> {
    let all = SOURCES.lock().ok()?;
    all.iter()
        .rev()
        .find(|(t, _)| t == title)
        .map(|(_, p)| p.clone())
}

/// Shows a notification of Windows (on any thread). The balloon of a program Start knows comes under its app id, so with
/// its name and icon; else under the dock with the name of the app (`app`) below.
pub fn toast(title: &str, text: &str, app: &str, program: &str) -> bool {
    let own = (|| {
        // SAFETY: COM for the look into Start; "already initialized" (also in another mode) is fine.
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        let id = crate::catalog::app_id_of(program).filter(|_| !program.is_empty())?;
        show(&id, &xml(title, text, "")).ok()
    })();
    own.is_some() || toast_of_dock(title, text, app)
}

fn show(id: &str, xml: &str) -> windows::core::Result<()> {
    // SAFETY: WinRT for this thread; "already initialized" (also in another mode) is fine.
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let note = ToastNotification::CreateToastNotification(&doc)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id))?.Show(&note)
}

/// A notification under the dock.
fn toast_of_dock(title: &str, text: &str, app: &str) -> bool {
    let key = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
    // written once, not with every notification
    if read_user(&key, "DisplayName").as_deref() != Some("HeMiDock") {
        write_user(&key, "DisplayName", "HeMiDock");
    }
    show(APP_ID, &xml(title, text, app)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_xml_is_escaped() {
        let x = xml("A & B", "<done>", "app \"x\"");
        assert!(x.contains("<text>A &amp; B</text><text>&lt;done&gt;</text>"));
        assert!(x.contains("placement=\"attribution\">app &quot;x&quot;<"));
        assert!(!xml("a", "b", "").contains("attribution"));
    }
}
