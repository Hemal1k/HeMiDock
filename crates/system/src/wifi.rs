//! The Wi-Fi networks around: scanning, connecting and disconnecting. Waits for Windows: not on the thread of the windows.

use std::sync::mpsc::channel;
use std::time::Duration;
use windows::Devices::WiFi::{
    WiFiAccessStatus, WiFiAdapter, WiFiAvailableNetwork, WiFiConnectionStatus, WiFiPhyKind,
    WiFiReconnectionKind,
};
use windows::Networking::Connectivity::{NetworkAuthenticationType, NetworkInformation};
use windows::Security::Credentials::PasswordCredential;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::{HSTRING, w};

/// A network around, the strongest one of its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    /// From 0 to 4.
    pub bars: u8,
    pub secured: bool,
    /// "Wi-Fi 6, WPA3-Personal".
    pub details: String,
}

/// Why there is no list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Windows does not let apps scan: the location is off for desktop apps.
    NoAccess,
    /// The same, by a policy of the PC (often set by a privacy tool): it cannot be switched on in Settings.
    NoAccessByPolicy,
    NoAdapter,
    /// The scan failed.
    Failed,
}

/// How connecting ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Connected,
    /// The key is wrong or missing.
    BadKey,
    NoAnswer,
    NotAvailable,
    /// Another reason, as Windows names it.
    Failed(String),
}

/// Waits for an answer of Windows at most this long: some drivers never answer.
fn wait<T: Send + 'static>(
    work: impl FnOnce() -> Option<T> + Send + 'static,
    most: Duration,
) -> Option<T> {
    let (tell, told) = channel();
    std::thread::spawn(move || {
        let _ = tell.send(work());
    });
    told.recv_timeout(most).ok().flatten()
}

fn off_by_policy() -> bool {
    let mut value = 0u32;
    let mut size = 4;
    let out = Some((&raw mut value).cast());
    // SAFETY: a local value with its size.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(r"SOFTWARE\Policies\Microsoft\Windows\LocationAndSensors"),
            w!("DisableLocation"),
            RRF_RT_REG_DWORD,
            None,
            out,
            Some(&mut size),
        )
    };
    r.is_ok() && value != 0
}

/// The adapter, asked for only when the page is opened: asking can bring up a message of Windows.
fn adapter() -> Result<WiFiAdapter, Problem> {
    let access = WiFiAdapter::RequestAccessAsync().and_then(|a| a.join());
    if access != Ok(WiFiAccessStatus::Allowed) {
        return Err(if off_by_policy() {
            Problem::NoAccessByPolicy
        } else {
            Problem::NoAccess
        });
    }
    let all = WiFiAdapter::FindAllAdaptersAsync()
        .and_then(|a| a.join())
        .map_err(|_| Problem::NoAdapter)?;
    all.GetAt(0).map_err(|_| Problem::NoAdapter)
}

fn secured(n: &WiFiAvailableNetwork) -> bool {
    let kind = n
        .SecuritySettings()
        .and_then(|s| s.NetworkAuthenticationType());
    !matches!(
        kind,
        Ok(NetworkAuthenticationType::Open80211 | NetworkAuthenticationType::None)
    )
}

/// The standard by the radio of the network and its security.
fn describe(n: &WiFiAvailableNetwork) -> String {
    let phy = match n.PhyKind() {
        Ok(k) if k.0 == 11 => Some("Wi-Fi 7"),
        Ok(WiFiPhyKind::HE) => Some(
            if n.ChannelCenterFrequencyInKilohertz().unwrap_or(0) > 5_925_000 {
                "Wi-Fi 6E"
            } else {
                "Wi-Fi 6"
            },
        ),
        Ok(WiFiPhyKind::Vht) => Some("Wi-Fi 5"),
        Ok(WiFiPhyKind::HT) => Some("Wi-Fi 4"),
        Ok(WiFiPhyKind::Erp) => Some("802.11g"),
        Ok(WiFiPhyKind::Hrdsss) => Some("802.11b"),
        Ok(WiFiPhyKind::Ofdm) => Some("802.11a"),
        _ => None,
    };
    let kind = n
        .SecuritySettings()
        .and_then(|s| s.NetworkAuthenticationType());
    let security = match kind.map(|k| k.0) {
        Ok(5) => "WPA2-Personal",
        Ok(4) => "WPA2-Enterprise",
        Ok(3) => "WPA-Personal",
        Ok(2) => "WPA-Enterprise",
        Ok(9) => "WPA3-Personal",
        Ok(8 | 10 | 11) => "WPA3-Enterprise",
        Ok(12) => "Enhanced Open",
        Ok(6) => "WEP",
        _ => "",
    };
    match (phy, security) {
        (Some(phy), "") => phy.to_string(),
        (Some(phy), s) => format!("{phy}, {s}"),
        (None, s) => s.to_string(),
    }
}

fn report(adapter: &WiFiAdapter) -> Vec<WiFiAvailableNetwork> {
    let found = adapter.NetworkReport().and_then(|r| r.AvailableNetworks());
    found
        .map(|list| list.into_iter().collect())
        .unwrap_or_default()
}

/// The networks around, the strongest first; `fresh` scans again (at most 6 s), else the last scan of Windows.
pub fn networks(fresh: bool) -> Result<Vec<Network>, Problem> {
    let adapter = adapter()?;
    if fresh {
        let scanning = adapter.clone();
        let done = wait(
            move || scanning.ScanAsync().ok()?.join().ok(),
            Duration::from_secs(6),
        );
        if done.is_none() && report(&adapter).is_empty() {
            return Err(Problem::Failed);
        }
    }
    let mut list: Vec<Network> = vec![];
    for n in report(&adapter) {
        let ssid = n.Ssid().map(|s| s.to_string()).unwrap_or_default();
        if ssid.is_empty() {
            continue;
        }
        let bars = n.SignalBars().unwrap_or(0);
        if let Some(known) = list.iter_mut().find(|k| k.ssid == ssid) {
            if bars > known.bars {
                known.bars = bars;
            }
            continue;
        }
        list.push(Network {
            ssid,
            bars,
            secured: secured(&n),
            details: describe(&n),
        });
    }
    list.sort_by_key(|n| std::cmp::Reverse(n.bars));
    Ok(list)
}

/// The Wi-Fi network this PC is connected to. Not the profile of the adapter: with a cable plugged in too, Windows hands
/// the profile of the cable there.
pub fn connected() -> Option<String> {
    let profiles = NetworkInformation::GetConnectionProfiles().ok()?;
    profiles.into_iter().find_map(|p| {
        if !p.IsWlanConnectionProfile().ok()? {
            return None;
        }
        let ssid = p
            .WlanConnectionProfileDetails()
            .ok()?
            .GetConnectedSsid()
            .ok()?
            .to_string();
        (!ssid.is_empty()).then_some(ssid)
    })
}

/// Networks Windows has a saved profile of: they connect without asking for the key.
pub fn known() -> Vec<String> {
    let Ok(profiles) = NetworkInformation::GetConnectionProfiles() else {
        return vec![];
    };
    profiles
        .into_iter()
        .filter(|p| p.IsWlanConnectionProfile().unwrap_or(false))
        .filter_map(|p| p.ProfileName().ok().map(|n| n.to_string()))
        .collect()
}

/// Connects to the strongest network of this name; with the key when it is given.
pub fn connect(ssid: &str, key: Option<&str>, automatic: bool) -> Outcome {
    let Ok(adapter) = adapter() else {
        return Outcome::NotAvailable;
    };
    let find = |adapter: &WiFiAdapter| {
        report(adapter)
            .into_iter()
            .filter(|n| n.Ssid().is_ok_and(|s| s == ssid))
            .max_by_key(|n| {
                n.NetworkRssiInDecibelMilliwatts()
                    .map(|r| (r * 10.0) as i32)
                    .unwrap_or(i32::MIN)
            })
    };
    let kind = if automatic {
        WiFiReconnectionKind::Automatic
    } else {
        WiFiReconnectionKind::Manual
    };
    let key = key.filter(|k| !k.is_empty()).map(str::to_string);
    let attempt = |network: WiFiAvailableNetwork, most: Duration| {
        let (adapter, key) = (adapter.clone(), key.clone());
        wait(
            move || {
                let asked = match &key {
                    Some(key) => {
                        let credential = PasswordCredential::new().ok()?;
                        credential.SetPassword(&HSTRING::from(key.as_str())).ok()?;
                        adapter.ConnectWithPasswordCredentialAsync(&network, kind, &credential)
                    }
                    None => adapter.ConnectAsync(&network, kind),
                };
                asked.ok()?.join().ok()?.ConnectionStatus().ok()
            },
            most,
        )
    };
    let Some(network) = find(&adapter) else {
        return Outcome::NotAvailable;
    };
    let mut status = attempt(network, Duration::from_secs(25));
    // just disconnected: the adapter has to see the network once more
    if status == Some(WiFiConnectionStatus::NetworkNotAvailable) {
        let scanning = adapter.clone();
        wait(
            move || scanning.ScanAsync().ok()?.join().ok(),
            Duration::from_secs(6),
        );
        if let Some(network) = find(&adapter) {
            status = attempt(network, Duration::from_secs(20)).or(status);
        }
    }
    match status {
        None => Outcome::NoAnswer,
        Some(WiFiConnectionStatus::Success) => Outcome::Connected,
        Some(WiFiConnectionStatus::InvalidCredential) => Outcome::BadKey,
        Some(WiFiConnectionStatus::Timeout) => Outcome::NoAnswer,
        Some(WiFiConnectionStatus::NetworkNotAvailable) => Outcome::NotAvailable,
        Some(other) => Outcome::Failed(format!("{other:?}")),
    }
}

pub fn disconnect() {
    if let Ok(adapter) = adapter() {
        let _ = adapter.Disconnect();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "asking for the adapter can bring up a message of Windows"]
    fn asking_does_not_fail() {
        // this PC may have no Wi-Fi, or no access to it
        let networks = super::networks(false);
        eprintln!(
            "networks: {networks:?}, connected: {:?}",
            super::connected()
        );
        if let Ok(list) = networks {
            assert!(list.windows(2).all(|w| w[0].bars >= w[1].bars));
        }
    }
}
