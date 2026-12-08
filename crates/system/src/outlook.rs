//! The classic Outlook through its automation interface (`OutlookCalendar` of the original): appointments for the
//! calendar of the clock, the unread mail of the inbox and the subjects of read mail. No sign-in, no internet; the new
//! Outlook has no such interface. Outlook is a single-threaded COM server: every call here makes its own STA thread
//! and waits for it, so call these off the thread of the windows.

use std::collections::HashSet;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
use windows::Win32::System::Variant::*;
use windows::core::{BSTR, GUID, HRESULT, PCWSTR, Result, w};

const INBOX: i32 = 6;
const CALENDAR: i32 = 9;
/// Days between 30. 12. 1899 (day 0 of an OLE date) and 1. 1. 1970.
const OLE_TO_1970: f64 = 25_569.0;

/// An appointment, its times in seconds since 1970 on the clock of the user.
#[derive(Clone, Debug, PartialEq)]
pub struct Appointment {
    pub subject: String,
    pub location: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub id: String,
    pub store: String,
    /// The calendar in the order of Outlook (hidden ones counted too): its colour in the calendar of the clock.
    pub calendar: usize,
}

/// The classic Outlook is installed (its automation interface is registered).
pub fn available() -> bool {
    // SAFETY: a plain lookup in the registry.
    unsafe { CLSIDFromProgID(w!("Outlook.Application")) }.is_ok()
}

/// Outlook runs now (it is never started only to count the mail).
pub fn running() -> bool {
    shell::programs::running_program("OUTLOOK.EXE").is_some()
}

/// A late-bound object of Outlook.
struct Object(IDispatch);

impl Object {
    fn id(&self, name: &str) -> Result<i32> {
        let name = windows::core::HSTRING::from(name);
        let names = [PCWSTR(name.as_ptr())];
        let mut id = 0;
        // SAFETY: one name in, one id out.
        unsafe {
            self.0
                .GetIDsOfNames(&GUID::zeroed(), names.as_ptr(), 1, 0, &mut id)
        }?;
        Ok(id)
    }

    fn invoke(&self, name: &str, flags: DISPATCH_FLAGS, args: &[VARIANT]) -> Result<VARIANT> {
        let id = self.id(name)?;
        // the arguments go last to first
        let mut args: Vec<VARIANT> = args.iter().rev().cloned().collect();
        let mut put = DISPID_PROPERTYPUT;
        let named = flags == DISPATCH_PROPERTYPUT;
        let params = DISPPARAMS {
            rgvarg: args.as_mut_ptr(),
            rgdispidNamedArgs: if named {
                &mut put
            } else {
                std::ptr::null_mut()
            },
            cArgs: args.len() as u32,
            cNamedArgs: u32::from(named),
        };
        let mut result = VARIANT::default();
        // SAFETY: the arguments live until the call returns.
        unsafe {
            self.0.Invoke(
                id,
                &GUID::zeroed(),
                0,
                flags,
                &params,
                Some(&mut result),
                None,
                None,
            )
        }?;
        Ok(result)
    }

    fn get(&self, name: &str) -> Result<VARIANT> {
        self.invoke(name, DISPATCH_PROPERTYGET | DISPATCH_METHOD, &[])
    }

    fn call(&self, name: &str, args: &[VARIANT]) -> Result<VARIANT> {
        self.invoke(name, DISPATCH_METHOD | DISPATCH_PROPERTYGET, args)
    }

    fn put(&self, name: &str, value: VARIANT) -> Result<()> {
        self.invoke(name, DISPATCH_PROPERTYPUT, &[value])
            .map(|_| ())
    }

    fn object(&self, name: &str) -> Result<Object> {
        object_of(&self.get(name)?)
    }

    fn call_object(&self, name: &str, args: &[VARIANT]) -> Result<Object> {
        object_of(&self.call(name, args)?)
    }

    fn text(&self, name: &str) -> String {
        self.get(name)
            .ok()
            .and_then(|v| BSTR::try_from(&v).ok())
            .map(|b| b.to_string())
            .unwrap_or_default()
    }

    fn number(&self, name: &str) -> Result<i32> {
        i32::try_from(&self.get(name)?)
    }
}

fn object_of(v: &VARIANT) -> Result<Object> {
    // SAFETY: the union is read by its type.
    unsafe {
        let inner = &v.Anonymous.Anonymous;
        if inner.vt == VT_DISPATCH
            && let Some(d) = inner.Anonymous.pdispVal.as_ref()
        {
            return Ok(Object(d.clone()));
        }
    }
    Err(HRESULT(0x8002_0005u32 as i32).into()) // DISP_E_TYPEMISMATCH
}

/// An OLE date (local) as seconds since 1970 on the clock of the user.
fn seconds_of(v: &VARIANT) -> Option<i64> {
    // SAFETY: the union is read by its type.
    let days = unsafe {
        let inner = &v.Anonymous.Anonymous;
        if inner.vt != VT_DATE {
            return None;
        }
        inner.Anonymous.date
    };
    Some(((days - OLE_TO_1970) * 86_400.0).round() as i64)
}

/// "2026-12-06 14:05" of seconds since 1970.
fn minute_text(seconds: i64) -> String {
    // the civil date of a day number (Howard Hinnant's algorithm)
    let days = seconds.div_euclid(86_400);
    let minute = seconds.rem_euclid(86_400) / 60;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        minute / 60,
        minute % 60
    )
}

/// Seconds since 1970 (local) as an OLE date.
#[cfg(test)]
fn date_of(seconds: i64) -> VARIANT {
    let mut v = VARIANT::default();
    // SAFETY: a fresh VARIANT written with its type.
    unsafe {
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VT_DATE;
        inner.Anonymous.date = seconds as f64 / 86_400.0 + OLE_TO_1970;
    }
    v
}

/// Runs the work on an STA thread of its own with the namespace of Outlook (the running one, or one started in the
/// background) and waits for it.
fn with_outlook<T: Send + 'static>(
    work: impl FnOnce(&Object) -> Result<T> + Send + 'static,
) -> Result<T> {
    std::thread::Builder::new()
        .name("Outlook".into())
        .spawn(move || {
            // SAFETY: COM on this thread for its life.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
            let result = (|| {
                // SAFETY: plain COM calls.
                let clsid = unsafe { CLSIDFromProgID(w!("Outlook.Application")) }?;
                let app: IDispatch =
                    unsafe { CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER) }?;
                let ns = Object(app).call_object("GetNamespace", &[VARIANT::from("MAPI")])?;
                work(&ns)
            })();
            // SAFETY: paired with the call above (all objects are gone by now).
            unsafe { CoUninitialize() };
            result
        })
        .map_err(|_| windows::core::Error::from(HRESULT(0x8000_4005u32 as i32)))?
        .join()
        .unwrap_or_else(|_| Err(HRESULT(0x8000_4005u32 as i32).into()))
}

/// The items of a collection of Outlook, by index (they need not be enumerable).
fn items(collection: &Object) -> Vec<Object> {
    let count = collection.number("Count").unwrap_or(0);
    (1..=count)
        .filter_map(|i| collection.call_object("Item", &[VARIANT::from(i)]).ok())
        .collect()
}

/// Calendars of all accounts: each default calendar and the calendars in it.
fn calendars(ns: &Object) -> Vec<Object> {
    let mut all = vec![];
    let Ok(stores) = ns.object("Stores") else {
        return all;
    };
    for store in items(&stores) {
        let Ok(root) = store.call_object("GetDefaultFolder", &[VARIANT::from(CALENDAR)]) else {
            continue;
        };
        let subs: Vec<Object> = root
            .object("Folders")
            .map(|f| items(&f))
            .unwrap_or_default()
            .into_iter()
            .filter(|f| f.number("DefaultItemType").ok() == Some(1)) // olAppointmentItem
            .collect();
        all.push(root);
        all.extend(subs);
    }
    all
}

/// The names of the calendars ("Calendar (2)" for a repeated name); an error when Outlook cannot be asked.
pub fn calendar_names() -> Result<Vec<String>> {
    with_outlook(|ns| {
        let mut names: Vec<String> = vec![];
        for folder in calendars(ns) {
            let name = folder.text("Name");
            let name = if names.contains(&name) {
                format!("{name} ({})", names.len() + 1)
            } else {
                name
            };
            names.push(name);
        }
        Ok(names)
    })
}

/// The appointments from `from` until `to` (seconds since 1970 on the clock of the user) in the calendars not hidden;
/// at most 400. `local_to_utc` turns a time of the user into UTC for the filter of Outlook.
pub fn appointments(
    from: i64,
    to: i64,
    hidden: Vec<String>,
    local_to_utc: fn(i64) -> i64,
) -> Result<Vec<Appointment>> {
    with_outlook(move |ns| {
        let mut all = vec![];
        for (calendar, folder) in calendars(ns).into_iter().enumerate() {
            let name = folder.text("Name");
            if hidden.iter().any(|h| h.eq_ignore_ascii_case(&name)) || all.len() >= 400 {
                continue;
            }
            let store = folder.text("StoreID");
            let _ = read_folder(&folder, &store, calendar, from, to, local_to_utc, &mut all);
        }
        Ok(all)
    })
}

fn read_folder(
    folder: &Object,
    store: &str,
    calendar: usize,
    from: i64,
    to: i64,
    local_to_utc: fn(i64) -> i64,
    into: &mut Vec<Appointment>,
) -> Result<()> {
    let list = folder.object("Items")?;
    // Outlook wants this order: first sorted, then with repeated meetings as their single occurrences
    list.call("Sort", &[VARIANT::from("[Start]")])?;
    list.put("IncludeRecurrences", VARIANT::from(true))?;
    // the filter without any region format (in UTC), as the original does when the format of the region fails
    let filter = format!(
        "@SQL=\"urn:schemas:calendar:dtstart\" < '{}' AND \"urn:schemas:calendar:dtend\" > '{}'",
        minute_text(local_to_utc(to)),
        minute_text(local_to_utc(from)),
    );
    let found = list.call_object("Restrict", &[VARIANT::from(filter.as_str())])?;
    let mut next = found.call_object("GetFirst", &[]);
    while let Ok(a) = next {
        let start = a.get("Start").ok().as_ref().and_then(seconds_of);
        let end = a.get("End").ok().as_ref().and_then(seconds_of);
        if let (Some(start), Some(end)) = (start, end) {
            // sorted by start: the rest is later
            if start >= to {
                break;
            }
            into.push(Appointment {
                subject: a.text("Subject"),
                location: a.text("Location"),
                start,
                end,
                all_day: a
                    .get("AllDayEvent")
                    .ok()
                    .is_some_and(|v| bool::try_from(&v).unwrap_or(false)),
                id: a.text("EntryID"),
                store: store.to_string(),
                calendar,
            });
        }
        if into.len() >= 400 {
            break;
        }
        next = found.call_object("GetNext", &[]);
    }
    Ok(())
}

/// Opens an appointment in Outlook; at least its calendar when that fails.
pub fn open(id: String, store: String) {
    std::thread::spawn(move || {
        let shown = with_outlook(move |ns| {
            let item = ns.call_object(
                "GetItemFromID",
                &[VARIANT::from(id.as_str()), VARIANT::from(store.as_str())],
            )?;
            item.call("Display", &[]).map(|_| ())
        });
        if shown.is_err() {
            shell::programs::open("outlook.exe", "/select outlook:calendar", false);
        }
    });
}

/// Unread messages in the inbox (0 when Outlook does not answer).
pub fn unread() -> u32 {
    with_outlook(|ns| {
        ns.call_object("GetDefaultFolder", &[VARIANT::from(INBOX)])?
            .number("UnReadItemCount")
    })
    .map_or(0, |n| n.max(0) as u32)
}

/// The subjects of the messages of the inbox from the last two days that are read now (`now` in seconds since 1970 on
/// the clock of the user); at most the newest 300 messages are looked at.
pub fn read_subjects(now: i64) -> HashSet<String> {
    with_outlook(move |ns| {
        let inbox = ns.call_object("GetDefaultFolder", &[VARIANT::from(INBOX)])?;
        let items = inbox.object("Items")?;
        items.call(
            "Sort",
            &[VARIANT::from("[ReceivedTime]"), VARIANT::from(true)],
        )?;
        let since = now - 2 * 86_400;
        let mut subjects = HashSet::new();
        let mut next = items.call_object("GetFirst", &[]);
        let mut n = 0;
        while let Ok(mail) = next {
            let received = mail.get("ReceivedTime").ok().as_ref().and_then(seconds_of);
            if received.is_some_and(|r| r < since) {
                break;
            }
            let unread = mail
                .get("UnRead")
                .ok()
                .map(|v| bool::try_from(&v).unwrap_or(true));
            let subject = mail.text("Subject");
            if unread == Some(false) && !subject.trim().is_empty() {
                subjects.insert(subject.trim().to_lowercase());
            }
            n += 1;
            if n >= 300 {
                break;
            }
            next = items.call_object("GetNext", &[]);
        }
        Ok(subjects)
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn ole_dates() {
        let v = super::date_of(86_400 + 3_600);
        assert_eq!(super::seconds_of(&v), Some(90_000));
        assert_eq!(super::minute_text(1_796_565_900), "2026-12-06 14:05");
        assert_eq!(super::minute_text(0), "1970-01-01 00:00");
    }
}

/// What the mail watch found once: the count of Windows (all mail apps), whether the classic Outlook runs, whether it
/// is in front, and the unread mail of its inbox.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MailNow {
    pub windows: u32,
    pub running: bool,
    pub front: bool,
    pub outlook: u32,
}

/// The envelope on Outlook (`UnreadMail` of the original): new mail is what came after Outlook was last in front; unread
/// mail that was there before (seen, not read) does not count, like the overlay of Outlook on the taskbar of Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MailWatch {
    windows: u32,
    outlook: u32,
    count: u32,
    seen: u32,
    running: bool,
    started: bool,
}

impl MailWatch {
    /// Takes what was found: (changed, fewer unread – some were read).
    pub fn take(&mut self, now: MailNow) -> (bool, bool) {
        // with the classic Outlook running its inbox; the count of Windows has the counts of all mail apps ever set up
        let count = if now.running {
            now.outlook
        } else {
            now.windows
        };
        let fewer = now.windows < self.windows || now.outlook < self.outlook;
        // at the start, and when Outlook starts or ends (the count changes its source): what is there counts as seen
        let seen = if now.front || !self.started || now.running != self.running {
            count
        } else {
            self.seen.min(count)
        };
        self.started = true;
        self.running = now.running;
        if now.windows == self.windows && now.outlook == self.outlook && seen == self.seen {
            return (false, false);
        }
        self.windows = now.windows;
        self.outlook = now.outlook;
        self.count = count;
        self.seen = seen;
        (true, fewer)
    }

    /// There is new mail: more unread than when it was last seen.
    pub fn has_mail(&self) -> bool {
        self.count > self.seen
    }
}

/// The unread mail now (every few seconds, off the thread of the windows); Outlook is asked only while it runs.
pub fn mail_now() -> MailNow {
    let mut windows = 0u32;
    // SAFETY: a local out value.
    if unsafe {
        windows::Win32::UI::Shell::SHGetUnreadMailCountW(
            None,
            PCWSTR::null(),
            Some(&mut windows),
            None,
            None,
        )
    }
    .is_err()
    {
        windows = 0;
    }
    let running = available() && running();
    MailNow {
        windows,
        running,
        front: outlook_in_front(),
        outlook: if running { unread() } else { 0 },
    }
}

/// The window in front is the one of Outlook (the mail is being looked at).
fn outlook_in_front() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0;
    // SAFETY: a local out value.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    shell::programs::program(pid).is_some_and(|p| {
        let p = p.to_lowercase();
        p.ends_with(r"\outlook.exe") || p.ends_with(r"\olk.exe")
    })
}

/// The notifications of Outlook whose message was read go from the notification center of Windows (matched by the
/// subject among the messages of the last two days that are read now). Only when Windows already allows the dock to
/// read the notifications. `now` in seconds since 1970 on the clock of the user.
pub fn remove_read_notifications(now: i64) {
    let Some(notes) = crate::notifications::list_full_if_allowed() else {
        return;
    };
    let outlook: Vec<_> = notes
        .into_iter()
        .filter(|n| n.app.to_lowercase().contains("outlook"))
        .collect();
    if outlook.is_empty() {
        return;
    }
    let read = read_subjects(now);
    if read.is_empty() {
        return;
    }
    for n in outlook {
        let texts = std::iter::once(&n.title).chain(&n.text);
        if texts
            .map(|t| t.trim().to_lowercase())
            .any(|t| read.contains(&t))
        {
            crate::notifications::remove(n.id);
        }
    }
}

#[cfg(test)]
mod mail_tests {
    use super::{MailNow, MailWatch};

    #[test]
    fn new_mail_is_what_came_after_outlook_was_seen() {
        let mut w = MailWatch::default();
        let now = |outlook, front| MailNow {
            windows: 0,
            running: true,
            front,
            outlook,
        };
        // at the start what is there counts as seen
        assert_eq!(w.take(now(3, false)), (true, false));
        assert!(!w.has_mail());
        // a new message
        assert_eq!(w.take(now(4, false)), (true, false));
        assert!(w.has_mail());
        // Outlook in front: seen
        w.take(now(4, true));
        assert!(!w.has_mail());
        // one read: fewer
        assert_eq!(w.take(now(3, false)), (true, true));
        assert!(!w.has_mail());
        assert_eq!(w.take(now(3, false)), (false, false));
    }
}
