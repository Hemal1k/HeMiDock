//! The paired Bluetooth devices: connected or not, their battery, connecting. Waits for Windows: not on the thread of the
//! windows.

use windows::Devices::Bluetooth::{
    BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice,
};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Foundation::{IPropertyValue, PropertyType};
use windows::core::{HSTRING, Interface};
use windows_collections::IIterable;

const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const COD_MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const COD_MINOR: &str = "System.Devices.Aep.Bluetooth.Cod.Minor";
const LE_CATEGORY: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Category";
const LE_SUB: &str = "System.Devices.Aep.Bluetooth.Le.Appearance.Subcategory";
/// The battery level Windows shows in its Bluetooth settings.
const BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";

/// What a device is, by its class (classic Bluetooth) or its appearance (LE).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Class {
    pub major: Option<i32>,
    pub minor: Option<i32>,
    pub le_category: Option<i32>,
    pub le_sub: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// The charge, when the device tells it.
    pub battery: Option<u8>,
    pub class: Class,
}

fn number(info: &DeviceInformation, key: &str) -> Option<i32> {
    let value = info.Properties().ok()?.Lookup(&HSTRING::from(key)).ok()?;
    let value: IPropertyValue = value.cast().ok()?;
    match value.Type().ok()? {
        PropertyType::UInt8 => value.GetUInt8().ok().map(i32::from),
        PropertyType::UInt16 => value.GetUInt16().ok().map(i32::from),
        PropertyType::UInt32 => value.GetUInt32().ok().map(|v| v as i32),
        PropertyType::Int16 => value.GetInt16().ok().map(i32::from),
        PropertyType::Int32 => value.GetInt32().ok(),
        _ => None,
    }
}

fn keys(list: &[&str]) -> IIterable<HSTRING> {
    list.iter()
        .map(|k| HSTRING::from(*k))
        .collect::<Vec<_>>()
        .into()
}

fn find(
    selector: &HSTRING,
    properties: &[&str],
    kind: DeviceInformationKind,
) -> Vec<DeviceInformation> {
    let asked = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        selector,
        &keys(properties),
        kind,
    );
    match asked.and_then(|a| a.join()) {
        Ok(found) => found.into_iter().collect(),
        Err(_) => vec![],
    }
}

/// The charge kept by the device nodes of the device (its container), not by its Bluetooth endpoint.
fn battery(endpoint: &DeviceInformation) -> Option<u8> {
    let props = endpoint.Properties().ok()?;
    let container: IPropertyValue = props.Lookup(&HSTRING::from(CONTAINER)).ok()?.cast().ok()?;
    let container = container.GetGuid().ok()?;
    if container == windows::core::GUID::zeroed() {
        return None;
    }
    let filter = HSTRING::from(format!("System.Devices.ContainerId:=\"{{{container:?}}}\""));
    find(&filter, &[BATTERY], DeviceInformationKind::Device)
        .iter()
        .find_map(|node| number(node, BATTERY).filter(|p| (0..=100).contains(p)))
        .map(|p| p as u8)
}

/// The paired devices, each name once (seen as classic and as LE): connected first, then by name.
pub fn paired() -> Vec<Device> {
    // the selectors of Bluetooth describe association endpoints: without that kind Windows finds nothing
    let kind = DeviceInformationKind::AssociationEndpoint;
    let properties = [CONTAINER, COD_MAJOR, COD_MINOR, LE_CATEGORY, LE_SUB];
    let paired = [
        BluetoothDevice::GetDeviceSelectorFromPairingState(true),
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(true),
    ];
    let all: Vec<DeviceInformation> = paired
        .into_iter()
        .flatten()
        .flat_map(|s| find(&s, &properties, kind))
        .collect();
    let linked = BluetoothConnectionStatus::Connected;
    let connected: Vec<String> = [
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(linked),
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(linked),
    ]
    .into_iter()
    .flatten()
    .flat_map(|s| find(&s, &[], kind))
    .filter_map(|d| d.Id().ok().map(|i| i.to_string()))
    .collect();
    let mut devices: Vec<Device> = vec![];
    for info in all {
        let name = info.Name().map(|n| n.to_string()).unwrap_or_default();
        let id = info.Id().map(|i| i.to_string()).unwrap_or_default();
        if name.trim().is_empty() {
            continue;
        }
        let on = connected.contains(&id);
        if let Some(known) = devices.iter_mut().find(|d| d.name == name) {
            if on && !known.connected {
                known.id = id;
                known.connected = true;
                known.battery = battery(&info);
            }
            continue;
        }
        devices.push(Device {
            battery: if on { battery(&info) } else { None },
            class: Class {
                major: number(&info, COD_MAJOR),
                minor: number(&info, COD_MINOR),
                le_category: number(&info, LE_CATEGORY),
                le_sub: number(&info, LE_SUB),
            },
            name,
            connected: on,
            id,
        });
    }
    devices.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    devices
}

/// The charge of the connected devices that tell it, by name.
pub fn batteries() -> Vec<(String, u8)> {
    let kind = DeviceInformationKind::AssociationEndpoint;
    let linked = BluetoothConnectionStatus::Connected;
    [
        BluetoothDevice::GetDeviceSelectorFromConnectionStatus(linked),
        BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(linked),
    ]
    .into_iter()
    .flatten()
    .flat_map(|s| find(&s, &[CONTAINER], kind))
    .filter_map(|d| Some((d.Name().ok()?.to_string(), battery(&d)?)))
    .collect()
}

/// Asks a paired device for its services, which makes Windows connect to it (Windows has no general call for it); true
/// when it is connected then.
pub fn connect(id: &str) -> bool {
    let Ok(device) = BluetoothDevice::FromIdAsync(&HSTRING::from(id)).and_then(|d| d.join()) else {
        return false;
    };
    let _ = device
        .GetRfcommServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
        .and_then(|a| a.join());
    device.ConnectionStatus() == Ok(BluetoothConnectionStatus::Connected)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_paired_devices_can_be_read() {
        let devices = super::paired();
        eprintln!("bluetooth: {devices:?}");
        assert!(
            devices
                .windows(2)
                .all(|w| w[0].connected || !w[1].connected)
        );
    }
}
