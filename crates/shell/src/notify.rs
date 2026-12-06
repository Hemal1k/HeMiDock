//! A notification of Windows under the own app id of the test version (`HeMi.HeMiDockRs`, not the one of HeMiDock): the
//! balloons of the icons of the notification area become notifications, so their message is not lost (asked
//! 2026-12-06: HeMiDock takes them and shows nothing).

use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::HSTRING;

pub const APP_ID: &str = logic::brand::APP_ID;

/// The picture of the app for its notifications (a PNG, `IconUri`), set once at the start.
static ICON: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The notifications show this picture (a PNG file) as the icon of the app.
pub fn set_icon(png: &std::path::Path) {
    let png = png.to_string_lossy().into_owned();
    // only for the id the app already has (notifications sent before keep their icon too)
    let key = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
    write_user(&key, "IconUri", &png);
    let _ = ICON.set(png);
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

/// Shows a notification of Windows (on any thread).
pub fn toast(title: &str, text: &str, app: &str) -> bool {
    let key = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
    write_user(&key, "DisplayName", "HeMiDock (Rust)");
    if let Some(icon) = ICON.get() {
        write_user(&key, "IconUri", icon);
    }
    (|| -> windows::core::Result<()> {
        // SAFETY: WinRT for this thread; "already initialized" (also in another mode) is fine.
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml(title, text, app)))?;
        let note = ToastNotification::CreateToastNotification(&doc)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&note)
    })()
    .is_ok()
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
