//! Wi-Fi, Bluetooth and mobile data switched on or off, as the quick settings of Windows do it.

use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::core::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wifi,
    Bluetooth,
    Mobile,
}

impl Kind {
    fn windows(self) -> RadioKind {
        match self {
            Kind::Wifi => RadioKind::WiFi,
            Kind::Bluetooth => RadioKind::Bluetooth,
            Kind::Mobile => RadioKind::MobileBroadband,
        }
    }
}

fn find(kind: Kind) -> Result<Option<Radio>> {
    let all = Radio::GetRadiosAsync()?.join()?;
    for radio in all {
        if radio.Kind()? == kind.windows() {
            return Ok(Some(radio));
        }
    }
    Ok(None)
}

/// None when the PC has no such radio. Waits for Windows: not on the thread of the windows.
pub fn state(kind: Kind) -> Option<bool> {
    let radio = find(kind).ok()??;
    Some(radio.State().ok()? == RadioState::On)
}

pub fn set(kind: Kind, on: bool) -> Result<()> {
    if let Some(radio) = find(kind)? {
        let state = if on { RadioState::On } else { RadioState::Off };
        radio.SetStateAsync(state)?.join()?;
    }
    Ok(())
}
