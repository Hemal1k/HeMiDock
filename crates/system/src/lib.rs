//! The state of the PC for the status icons.

pub mod keyboard;
pub mod locale;
mod network;
pub mod power;
mod privacy;
pub mod quiet;
pub mod sound;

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
}

/// What the thread of `Watch` is asked for.
pub(crate) enum Ask {
    Read,
    Volume(f32),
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
            if let Ask::Volume(by) = ask {
                output.change(by);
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
