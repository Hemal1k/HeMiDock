//! The notifications of Windows, the ones in its notification center. Windows asks the user once for access.

use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::{PCWSTR, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    /// The name of the app and its id for its icon (may be empty).
    pub app: String,
    pub aumid: String,
    pub title: String,
    /// The other lines.
    pub text: Vec<String>,
    /// The logo Windows gives for the app (the bytes of an image), for an app whose id has no icon.
    pub logo: Vec<u8>,
    /// A shortcut of the Start menu with the name of the app (`shell::catalog` key), the last way to an icon; filled by
    /// the caller.
    pub key: String,
    /// 100 ns since 1601 (UTC).
    pub time: i64,
}

fn read(n: &UserNotification) -> Result<Option<Note>> {
    let visual = n.Notification()?.Visual()?;
    let binding = visual.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let mut texts: Vec<String> = vec![];
    for t in binding.GetTextElements()? {
        let text = t.Text()?.to_string();
        if !text.trim().is_empty() {
            texts.push(text);
        }
    }
    if texts.is_empty() {
        return Ok(None);
    }
    let info = n.AppInfo().ok();
    let app = info
        .as_ref()
        .and_then(|i| i.DisplayInfo().ok())
        .and_then(|d| d.DisplayName().ok())
        .map(|n| n.to_string())
        .unwrap_or_default();
    let aumid = info
        .as_ref()
        .and_then(|i| i.AppUserModelId().ok())
        .map(|a| a.to_string())
        .unwrap_or_default();
    let logo = info.as_ref().and_then(logo).unwrap_or_default();
    Ok(Some(Note {
        id: n.Id()?,
        app,
        aumid,
        title: texts.remove(0),
        text: texts,
        logo,
        key: String::new(),
        time: n.CreationTime()?.UniversalTime,
    }))
}

/// `DisplayInfo.GetLogo` of the app, 64 × 64.
fn logo(info: &windows::ApplicationModel::AppInfo) -> Option<Vec<u8>> {
    let size = windows::Foundation::Size {
        Width: 64.0,
        Height: 64.0,
    };
    let reference = info.DisplayInfo().ok()?.GetLogo(size).ok()?;
    let stream = reference.OpenReadAsync().ok()?.join().ok()?;
    let length = stream.Size().ok()?;
    if length == 0 || length > 4 * 1024 * 1024 {
        return None;
    }
    let reader = windows::Storage::Streams::DataReader::CreateDataReader(&stream).ok()?;
    reader.LoadAsync(length as u32).ok()?.join().ok()?;
    let mut bytes = vec![0u8; length as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

/// Newest first; None when Windows does not allow it. Waits for Windows: not on the thread of the windows.
pub fn load() -> Option<Vec<Note>> {
    let listener = UserNotificationListener::Current().ok()?;
    let access = listener.RequestAccessAsync().ok()?.join().ok()?;
    if access != UserNotificationListenerAccessStatus::Allowed {
        return None;
    }
    let all = listener
        .GetNotificationsAsync(NotificationKinds::Toast)
        .ok()?
        .join()
        .ok()?;
    let mut notes: Vec<Note> = all
        .into_iter()
        .filter_map(|n| read(&n).ok().flatten())
        .collect();
    notes.sort_by_key(|n| std::cmp::Reverse(n.time));
    Some(notes)
}

/// The ids and times of the notifications, only when Windows already allowed it: the dock never asks for it.
pub fn list_if_allowed() -> Option<Vec<(u32, i64)>> {
    let listener = UserNotificationListener::Current().ok()?;
    if listener.GetAccessStatus().ok()? != UserNotificationListenerAccessStatus::Allowed {
        return None;
    }
    let all = listener
        .GetNotificationsAsync(NotificationKinds::Toast)
        .ok()?
        .join()
        .ok()?;
    let read = |n: UserNotification| Some((n.Id().ok()?, n.CreationTime().ok()?.UniversalTime));
    Some(all.into_iter().filter_map(read).collect())
}

/// The notifications, only when Windows already allowed it (the dock never asks for it here). Waits for Windows.
pub fn list_full_if_allowed() -> Option<Vec<Note>> {
    let listener = UserNotificationListener::Current().ok()?;
    if listener.GetAccessStatus().ok()? != UserNotificationListenerAccessStatus::Allowed {
        return None;
    }
    let all = listener
        .GetNotificationsAsync(NotificationKinds::Toast)
        .ok()?
        .join()
        .ok()?;
    Some(
        all.into_iter()
            .filter_map(|n| read(&n).ok().flatten())
            .collect(),
    )
}

/// Now in 100 ns since 1601 (UTC), as the times of the notifications.
pub fn now() -> i64 {
    // SAFETY: a plain call.
    let f = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    (i64::from(f.dwHighDateTime) << 32) | i64::from(f.dwLowDateTime)
}

/// Windows does not always let an app without a package remove them: the caller remembers them too.
pub fn remove(id: u32) {
    if let Ok(l) = UserNotificationListener::Current() {
        let _ = l.RemoveNotification(id);
    }
}

pub fn clear() {
    if let Ok(l) = UserNotificationListener::Current() {
        let _ = l.ClearNotifications();
    }
}

/// "14:05" in the format of the user.
pub fn time_text(time: i64) -> String {
    let file = FILETIME {
        dwLowDateTime: time as u32,
        dwHighDateTime: (time >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let mut b = [0u16; 64];
    // SAFETY: local structs and a buffer with its length.
    unsafe {
        if FileTimeToSystemTime(&file, &mut utc).is_err()
            || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err()
        {
            return String::new();
        }
        let len = GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(&local),
            PCWSTR::null(),
            Some(&mut b),
        );
        String::from_utf16_lossy(&b[..(len - 1).max(0) as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_in_the_format_of_the_user() {
        // 2026-12-05 12:00 UTC
        let unix = 1_796_472_000i64;
        let time = time_text((unix + 11_644_473_600) * 10_000_000);
        assert!(time.contains(':') || time.contains('.'), "{time}");
        assert!(time.len() <= 12, "{time}");
    }
}
