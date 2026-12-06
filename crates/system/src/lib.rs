//! The state of the PC for the status icons.

pub mod access;
pub mod account;
pub mod bluetooth;
pub mod brightness;
pub mod display;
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

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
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

/// None on a PC without one.
fn battery() -> Option<Battery> {
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: a local struct.
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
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
}

/// What the thread of `Watch` is asked for.
pub(crate) enum Ask {
    Read,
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
}

impl Watch {
    /// `changed` is called on another thread.
    pub fn new(changed: impl Fn() + Send + 'static) -> Watch {
        let last = Arc::new(Mutex::default());
        let (again, asked) = channel();
        let (store, wake) = (last.clone(), again.clone());
        std::thread::spawn(move || read_again(&store, &asked, &wake, changed));
        Watch { last, again }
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
    asked: &Receiver<Ask>,
    wake: &Sender<Ask>,
    changed: impl Fn(),
) {
    // SAFETY: the apartment of this thread; it ends with the program.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut output = sound::Endpoint::new(sound::Kind::Output, wake.clone());
    let mut input = sound::Endpoint::new(sound::Kind::Input, wake.clone());
    loop {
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
        };
        let mut last = store.lock().unwrap_or_else(PoisonError::into_inner);
        let other = *last != new;
        *last = new;
        drop(last);
        if other {
            changed();
        }
        let mut wait = Duration::from_secs(5);
        while let Ok(ask) = asked.recv_timeout(wait) {
            match ask {
                Ask::Read => {}
                Ask::Volume(by) => output.change(by),
                Ask::SetVolume(level) => output.set(level),
                Ask::Mute => output.toggle_mute(),
                Ask::MuteMicrophone => input.toggle_mute(),
                Ask::SetMicrophone(level) => input.set(level),
                Ask::Radio(kind, on) => {
                    let _ = radios::set(kind, on);
                }
            }
            // a slider moves in many small steps
            wait = Duration::from_millis(20);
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
