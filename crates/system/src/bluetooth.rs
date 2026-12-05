//! The paired Bluetooth devices: connected or not, their battery, connecting. Waits for Windows: not on the thread of the
//! windows.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use windows::Devices::Bluetooth::{
    BluetoothCacheMode, BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice,
};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher,
};
use windows::Foundation::TypedEventHandler;
use windows::Foundation::{IPropertyValue, PropertyType};
use windows::core::{HSTRING, Interface, Ref};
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

const SIGNAL: &str = "System.Devices.Aep.SignalStrength";

/// A device nearby that is ready to pair.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub le: bool,
    /// In dBm, when known.
    pub signal: Option<i32>,
    pub class: Class,
}

fn found(info: &DeviceInformation, le: bool) -> Found {
    Found {
        id: info.Id().map(|i| i.to_string()).unwrap_or_default(),
        name: info.Name().map(|n| n.to_string()).unwrap_or_default(),
        le,
        signal: number(info, SIGNAL),
        class: Class {
            major: number(info, COD_MAJOR),
            minor: number(info, COD_MINOR),
            le_category: number(info, LE_CATEGORY),
            le_sub: number(info, LE_SUB),
        },
    }
}

type Seen = Arc<Mutex<HashMap<String, (DeviceInformation, bool)>>>;

/// Looks for devices nearby, classic and LE, as long as it lives. `changed` is called from other threads when a device
/// came, went or got its name.
pub struct Search {
    watchers: Vec<DeviceWatcher>,
    seen: Seen,
}

impl Search {
    pub fn start(changed: impl Fn() + Send + Sync + 'static) -> Search {
        let changed = Arc::new(changed);
        let seen: Seen = Arc::default();
        let mut properties = vec![SIGNAL, "System.Devices.Aep.IsPaired"];
        properties.extend([COD_MAJOR, COD_MINOR, LE_CATEGORY, LE_SUB]);
        let kind = DeviceInformationKind::AssociationEndpoint;
        let selectors = [
            (
                BluetoothDevice::GetDeviceSelectorFromPairingState(false),
                false,
            ),
            (
                BluetoothLEDevice::GetDeviceSelectorFromPairingState(false),
                true,
            ),
        ];
        let mut watchers = vec![];
        for (selector, le) in selectors {
            let Ok(selector) = selector else { continue };
            let made = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
                &selector,
                &keys(&properties),
                kind,
            );
            let Ok(w) = made else { continue };
            let (into, tell) = (seen.clone(), changed.clone());
            let _ = w.Added(&TypedEventHandler::new(
                move |_, info: Ref<DeviceInformation>| {
                    let info = info.ok()?;
                    let id = info.Id()?.to_string();
                    into.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(id, (info.clone(), le));
                    tell();
                    Ok(())
                },
            ));
            // updates come all the time (the signal of every device): told only when a name came or changed
            let (into, tell) = (seen.clone(), changed.clone());
            let _ = w.Updated(&TypedEventHandler::new(
                move |_, u: Ref<DeviceInformationUpdate>| {
                    let u = u.ok()?;
                    let id = u.Id()?.to_string();
                    let all = into.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some((info, _)) = all.get(&id) {
                        let before = info.Name().unwrap_or_default();
                        info.Update(u)?;
                        if info.Name().unwrap_or_default() != before {
                            drop(all);
                            tell();
                        }
                    }
                    Ok(())
                },
            ));
            let (into, tell) = (seen.clone(), changed.clone());
            let _ = w.Removed(&TypedEventHandler::new(
                move |_, u: Ref<DeviceInformationUpdate>| {
                    let id = u.ok()?.Id()?.to_string();
                    let gone = into
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&id);
                    if gone.is_some() {
                        tell();
                    }
                    Ok(())
                },
            ));
            if w.Start().is_ok() {
                watchers.push(w);
            }
        }
        Search { watchers, seen }
    }

    /// The devices with a name, each name once (the classic one pairs the way Windows does), the strongest signal first;
    /// at most 20.
    pub fn found(&self) -> Vec<Found> {
        let all: Vec<Found> = self
            .seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|(info, le)| found(info, *le))
            .filter(|f| !f.name.trim().is_empty())
            .collect();
        nearby(all)
    }

    /// Stops looking; the devices found stay.
    pub fn stop(&mut self) {
        for w in self.watchers.drain(..) {
            use windows::Devices::Enumeration::DeviceWatcherStatus as S;
            if matches!(w.Status(), Ok(S::Started | S::EnumerationCompleted)) {
                let _ = w.Stop();
            }
        }
    }

    pub fn running(&self) -> bool {
        !self.watchers.is_empty()
    }

    /// A paired one is no longer nearby.
    pub fn forget(&self, id: &str) {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Each name once (classic before LE), the strongest signal first, at most 20.
fn nearby(mut all: Vec<Found>) -> Vec<Found> {
    all.sort_by_key(|f| (f.name.trim().to_lowercase(), f.le));
    all.dedup_by(|b, a| a.name.trim().eq_ignore_ascii_case(b.name.trim()));
    all.sort_by_key(|f| std::cmp::Reverse(f.signal.unwrap_or(-200)));
    all.truncate(20);
    all
}

/// What pairing asks of the user.
pub enum Prompt {
    /// The device shows this PIN too: do they match? The answer goes back.
    Confirm(String, Sender<bool>),
    /// The PIN to type on the device (a keyboard).
    Show(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Paired {
    Done,
    Cancelled,
    /// A PIN to type here (old keyboards, car kits): Windows asks for it in its settings.
    InSettings,
    Failed(String),
}

/// Pairs a device found nearby; waits for it, not on the thread of the windows.
pub fn pair(id: &str, prompt: impl Fn(Prompt) + Send + Sync + 'static) -> Paired {
    use windows::Devices::Enumeration::{
        DevicePairingKinds as K, DevicePairingProtectionLevel, DevicePairingRequestedEventArgs,
        DevicePairingResultStatus as S,
    };
    let info = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id)).and_then(|a| a.join());
    let custom = info.and_then(|i| i.Pairing()).and_then(|p| p.Custom());
    let Ok(custom) = custom else {
        return Paired::Failed("Failed".into());
    };
    let prompt = Arc::new(prompt);
    let handler = TypedEventHandler::new(move |_, e: Ref<DevicePairingRequestedEventArgs>| {
        let e = e.ok()?;
        let kind = e.PairingKind()?;
        if kind == K::ConfirmOnly {
            e.Accept()?;
        } else if kind == K::DisplayPin {
            prompt(Prompt::Show(e.Pin()?.to_string()));
            e.Accept()?;
        } else if kind == K::ConfirmPinMatch {
            let deferral = e.GetDeferral()?;
            let (answer, asked) = std::sync::mpsc::channel();
            prompt(Prompt::Confirm(e.Pin()?.to_string(), answer));
            let e = e.clone();
            std::thread::spawn(move || {
                if asked.recv().unwrap_or(false) {
                    let _ = e.Accept();
                }
                let _ = deferral.Complete();
            });
        }
        Ok(())
    });
    let token = custom.PairingRequested(&handler);
    let kinds = K::ConfirmOnly | K::DisplayPin | K::ConfirmPinMatch;
    let result = custom
        .PairWithProtectionLevelAsync(kinds, DevicePairingProtectionLevel::Default)
        .and_then(|a| a.join())
        .and_then(|r| r.Status());
    if let Ok(token) = token {
        let _ = custom.RemovePairingRequested(token);
    }
    match result {
        Ok(S::Paired | S::AlreadyPaired) => Paired::Done,
        Ok(S::PairingCanceled | S::RejectedByHandler) => Paired::Cancelled,
        Ok(S::RequiredHandlerNotRegistered | S::AuthenticationNotAllowed) => Paired::InSettings,
        Ok(other) => Paired::Failed(format!("{other:?}")),
        Err(e) => Paired::Failed(e.message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_nearby_once_by_name() {
        let f = |name: &str, le: bool, signal: i32| Found {
            id: format!("{name}{le}"),
            name: name.into(),
            le,
            signal: Some(signal),
            class: Class::default(),
        };
        let list = nearby(vec![
            f("Pixel", true, -40),
            f("Pixel", false, -80),
            f("Mouse", true, -60),
        ]);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].name.as_str(), list[0].le), ("Mouse", true));
        assert_eq!((list[1].name.as_str(), list[1].le), ("Pixel", false));
    }

    #[test]
    fn the_paired_devices_can_be_read() {
        let devices = paired();
        eprintln!("bluetooth: {devices:?}");
        assert!(
            devices
                .windows(2)
                .all(|w| w[0].connected || !w[1].connected)
        );
    }
}
