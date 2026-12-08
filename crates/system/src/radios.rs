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

/// The names of the Bluetooth devices connected now (classic and Low Energy). Waits for Windows.
pub fn bluetooth_connected() -> Vec<String> {
    use windows::Devices::Bluetooth::{
        BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice,
    };
    use windows::Devices::Enumeration::DeviceInformation;
    let connected = BluetoothConnectionStatus::Connected;
    let selectors = [
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(connected),
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(connected),
    ];
    let mut names: Vec<String> = vec![];
    for selector in selectors.into_iter().flatten() {
        let Ok(found) = DeviceInformation::FindAllAsyncAqsFilter(&selector).and_then(|f| f.join())
        else {
            continue;
        };
        for device in found {
            if let Ok(name) = device.Name().map(|n| n.to_string())
                && !name.is_empty()
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
    }
    names
}

pub fn set(kind: Kind, on: bool) -> Result<()> {
    if let Some(radio) = find(kind)? {
        let state = if on { RadioState::On } else { RadioState::Off };
        radio.SetStateAsync(state)?.join()?;
    }
    Ok(())
}
