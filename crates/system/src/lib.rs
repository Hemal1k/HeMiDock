//! The state of the PC for the status icons.

pub mod access;
pub mod account;
pub mod bluetooth;
pub mod brightness;
pub mod display;
pub mod drives;
pub mod keyboard;
pub mod locale;
pub mod media;
pub mod monitor;
mod network;
pub mod notifications;
pub mod outlook;
pub mod power;
mod privacy;
pub mod quick;
pub mod quiet;
pub mod radios;
pub mod security;
pub mod sound;
pub mod theme;
pub mod updates;
pub mod vpn;
pub mod web;
pub mod wifi;

pub use network::Network;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub plugged: bool,
    /// The time left on battery, when Windows knows it.
    pub seconds_left: Option<u32>,
}

/// The PC has a battery.
pub fn has_battery() -> bool {
    battery().is_some()
}

/// Runs on battery now.
pub(crate) fn on_battery() -> bool {
    battery().is_some_and(|b| !b.plugged)
}

/// `--simulate` (test builds only): hardware this PC does not have, for a test –
/// `battery=34,charging,saver` (a battery at 34 %, on the charger, battery saver on) and `oldgpu` (an old graphics
/// driver). Set once at the start; without it nothing changes.
static SIMULATED: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

pub fn simulate(parts: &str) {
    let list = parts
        .to_lowercase()
        .split(',')
        .map(|p| p.trim().to_string())
        .collect();
    let _ = SIMULATED.set(list);
}

fn simulated(part: &str) -> bool {
    SIMULATED.get().is_some_and(|all| {
        all.iter()
            .any(|p| p == part || p.starts_with(&format!("{part}=")))
    })
}

/// The power state of Windows, or the simulated battery.
pub(crate) fn power_status() -> Option<SYSTEM_POWER_STATUS> {
    if simulated("battery") {
        let percent = SIMULATED
            .get()
            .and_then(|all| {
                all.iter()
                    .find_map(|p| p.strip_prefix("battery=")?.parse::<u8>().ok())
            })
            .unwrap_or(50)
            .min(100);
        let charging = simulated("charging");
        return Some(SYSTEM_POWER_STATUS {
            ACLineStatus: u8::from(charging),
            BatteryFlag: if charging {
                8
            } else if percent <= 20 {
                2
            } else {
                1
            },
            BatteryLifePercent: percent,
            SystemStatusFlag: u8::from(simulated("saver")),
            BatteryLifeTime: if charging {
                u32::MAX
            } else {
                u32::from(percent) * 216
            },
            BatteryFullLifeTime: u32::MAX,
        });
    }
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: a local struct.
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    Some(s)
}

/// An old graphics driver is simulated.
pub(crate) fn simulated_old_gpu() -> bool {
    simulated("oldgpu")
}

/// None on a PC without one.
fn battery() -> Option<Battery> {
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    let s = power_status()?;
    let there = s.BatteryFlag != NO_BATTERY && s.BatteryLifePercent != UNKNOWN;
    there.then_some(Battery {
        percent: s.BatteryLifePercent.min(100),
        plugged: s.ACLineStatus == 1,
        seconds_left: (s.BatteryLifeTime != u32::MAX && s.ACLineStatus != 1)
            .then_some(s.BatteryLifeTime),
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub network: Network,
    pub sound: Option<sound::Level>,
    pub microphone: Option<sound::Level>,
    pub battery: Option<Battery>,
    /// Do not disturb.
    pub quiet: bool,
    /// Apps that use the microphone, the camera and the location now.
    pub listening: Vec<String>,
    pub watching: Vec<String>,
    pub locating: Vec<String>,
    /// What Windows calls the output and the input of the sound.
    pub output_name: String,
    pub input_name: String,
    /// The radios of the PC, None without one.
    pub wifi_radio: Option<bool>,
    pub bluetooth_radio: Option<bool>,
    /// The Bluetooth devices connected now.
    pub bluetooth_devices: Vec<String>,
    /// The charge of the connected Bluetooth devices that tell it, by name.
    pub bluetooth_battery: Vec<(String, u8)>,
    /// The battery saver, None while it cannot be used.
    pub battery_saver: Option<bool>,
    pub mobile_radio: Option<bool>,
    /// The ids and times of the notifications of Windows, when it allows reading them.
    pub notifications: Vec<(u32, i64)>,
    /// The weather among the status icons: its sign and "12 °C" (the dock fills it in).
    pub weather: Option<(char, String)>,
    /// Updates of Windows wait for a restart.
    pub update_restart: bool,
    /// The antivirus programs that are on, None when the Security Center cannot be asked.
    pub antivirus: Option<security::Antivirus>,
    /// The state of the shield of Windows Security (0 well … 3 no antivirus); the dock fills it in from the tray icon.
    pub shield: Option<u8>,
    /// New versions of HeMi apps that HeMi Launcher found ("HeMiPix 1.1.0"); the dock fills it in.
    pub app_updates: Vec<String>,
    /// The name of the VPN connection that is up.
    pub vpn: Option<String>,
    /// USB sticks, cards and outer disks connected now.
    pub removable: Vec<drives::Device>,
}

/// What the thread of `Watch` is asked for.
pub(crate) enum Ask {
    Read,
    /// The volume of a device changed: only the sound is read again.
    Sound,
    /// By a part of the whole range.
    Volume(f32),
    SetVolume(f32),
    Mute,
    MuteMicrophone,
    SetMicrophone(f32),
    Radio(radios::Kind, bool),
}

/// Reads the state on its own thread: some parts take tens of milliseconds.
pub struct Watch {
    last: Arc<Mutex<Status>>,
    again: Sender<Ask>,
    /// The state was read once: before it `last` is empty.
    read: Arc<AtomicBool>,
}

impl Watch {
    /// `changed` is called on another thread.
    pub fn new(changed: impl Fn() + Send + 'static) -> Watch {
        let last = Arc::new(Mutex::default());
        let (again, asked) = channel();
        let (store, wake) = (last.clone(), again.clone());
        let read = Arc::new(AtomicBool::new(false));
        let first = read.clone();
        std::thread::spawn(move || read_again(&store, &first, &asked, &wake, changed));
        // a new notification: the state is read at once, not with the next round of 5 s (the badge at the clock came
        // late; an app without a package gets no event of Windows for it, so only the list is asked, once a second)
        let notes = again.clone();
        std::thread::spawn(move || {
            // SAFETY: the apartment of this thread; it ends with the program.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut known = notifications::list_if_allowed();
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let now = notifications::list_if_allowed();
                if now != known {
                    known = now;
                    if notes.send(Ask::Read).is_err() {
                        return;
                    }
                }
            }
        });
        Watch { last, again, read }
    }

    /// True once the state was read the first time.
    pub fn ready(&self) -> bool {
        self.read.load(Ordering::Acquire)
    }

    pub fn last(&self) -> Status {
        let last = self.last.lock();
        last.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// By a part of the whole range.
    pub fn change_volume(&self, by: f32) {
        let _ = self.again.send(Ask::Volume(by));
    }

    /// From 0 to 1.
    pub fn set_volume(&self, level: f32) {
        let _ = self.again.send(Ask::SetVolume(level));
    }

    pub fn toggle_mute(&self) {
        let _ = self.again.send(Ask::Mute);
    }

    pub fn toggle_microphone(&self) {
        let _ = self.again.send(Ask::MuteMicrophone);
    }

    /// From 0 to 1.
    pub fn set_microphone(&self, level: f32) {
        let _ = self.again.send(Ask::SetMicrophone(level));
    }

    pub fn set_radio(&self, kind: radios::Kind, on: bool) {
        let _ = self.again.send(Ask::Radio(kind, on));
    }

    /// Something changed that Windows does not tell (Do not disturb switched here).
    pub fn read(&self) {
        let _ = self.again.send(Ask::Read);
    }
}

/// As long as the program runs.
fn read_again(
    store: &Mutex<Status>,
    read: &AtomicBool,
    asked: &Receiver<Ask>,
    wake: &Sender<Ask>,
    changed: impl Fn(),
) {
    // SAFETY: the apartment of this thread; it ends with the program.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut output = sound::Endpoint::new(sound::Kind::Output, wake.clone());
    let mut input = sound::Endpoint::new(sound::Kind::Input, wake.clone());
    let _devices = sound::watch_devices(wake.clone());
    // everything is read every 5 s and when asked; the volume alone when only it changed, so a slider moved by the
    // mouse is not slowed down by the network, Bluetooth and the rest (the user, 2026-12-14: it jumped and flickered)
    let mut full = true;
    let mut last_full = Instant::now();
    loop {
        if full {
            full = false;
            last_full = Instant::now();
            let new = Status {
                network: Network::now(),
                sound: output.level(),
                microphone: input.level(),
                battery: battery(),
                quiet: quiet::is_on(),
                listening: privacy::in_use("microphone"),
                watching: privacy::in_use("webcam"),
                locating: privacy::in_use("location"),
                output_name: output.name(),
                input_name: input.name(),
                wifi_radio: radios::state(radios::Kind::Wifi),
                bluetooth_radio: radios::state(radios::Kind::Bluetooth),
                bluetooth_devices: radios::bluetooth_connected(),
                bluetooth_battery: bluetooth::batteries(),
                battery_saver: battery().and(quick::battery_saver()),
                mobile_radio: radios::state(radios::Kind::Mobile),
                notifications: notifications::list_if_allowed().unwrap_or_default(),
                weather: None,
                update_restart: updates::update_pending(),
                antivirus: security::antivirus(),
                shield: None,
                app_updates: vec![],
                vpn: vpn::active(&vpn::profiles()),
                removable: drives::now(),
            };
            let mut last = store.lock().unwrap_or_else(PoisonError::into_inner);
            let other = *last != new;
            *last = new;
            drop(last);
            let first = !read.swap(true, Ordering::AcqRel);
            if other || first {
                changed();
            }
        } else {
            let (sound, microphone) = (output.level(), input.level());
            let mut last = store.lock().unwrap_or_else(PoisonError::into_inner);
            let other = last.sound != sound || last.microphone != microphone;
            last.sound = sound;
            last.microphone = microphone;
            drop(last);
            if other {
                changed();
            }
        }
        let wait = (last_full + Duration::from_secs(5)).saturating_duration_since(Instant::now());
        let first = match asked.recv_timeout(wait) {
            Ok(ask) => ask,
            Err(RecvTimeoutError::Timeout) => {
                full = true;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // all that came meanwhile; of the levels of a slider only the last one counts
        let (mut volume, mut microphone) = (None, None);
        for ask in std::iter::once(first).chain(asked.try_iter()) {
            match ask {
                Ask::Read => full = true,
                Ask::Sound => {}
                Ask::Volume(by) => output.change(by),
                Ask::SetVolume(level) => volume = Some(level),
                Ask::Mute => output.toggle_mute(),
                Ask::MuteMicrophone => input.toggle_mute(),
                Ask::SetMicrophone(level) => microphone = Some(level),
                Ask::Radio(kind, on) => {
                    let _ = radios::set(kind, on);
                    full = true;
                }
            }
        }
        if let Some(level) = volume {
            output.set(level);
        }
        if let Some(level) = microphone {
            input.set(level);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_comes() {
        let (tell, told) = channel();
        let watch = Watch::new(move || {
            let _ = tell.send(());
        });
        told.recv_timeout(Duration::from_secs(20)).unwrap();
        let s = watch.last();
        assert!(s.battery.is_none_or(|b| b.percent <= 100));
        assert!(s.sound.is_none_or(|v| (0.0..=1.0).contains(&v.volume)));
        assert_ne!(s, Status::default());
    }
}
