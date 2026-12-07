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

/// A network to connect to, found on a thread; the connection begins on the thread of the windows (`begin`).
pub struct Prepared {
    adapter: WiFiAdapter,
    network: WiFiAvailableNetwork,
    auth: Option<NetworkAuthenticationType>,
    ssid: String,
    key: Option<String>,
    kind: WiFiReconnectionKind,
}

/// The connection begun, waited for by `finish`: what is left is to wait for the answer of Windows.
pub struct Begun(Box<dyn FnOnce() -> Option<WiFiConnectionStatus> + Send>);

fn strongest(adapter: &WiFiAdapter, ssid: &str) -> Option<WiFiAvailableNetwork> {
    report(adapter)
        .into_iter()
        .filter(|n| n.Ssid().is_ok_and(|s| s == ssid))
        .max_by_key(|n| {
            n.NetworkRssiInDecibelMilliwatts()
                .map(|r| (r * 10.0) as i32)
                .unwrap_or(i32::MIN)
        })
}

/// Finds the strongest network of this name (waits for Windows: a thread); with the key when it is given.
pub fn prepare(ssid: &str, key: Option<&str>, automatic: bool) -> Result<Prepared, Outcome> {
    let adapter = adapter().map_err(|_| Outcome::NotAvailable)?;
    let network = strongest(&adapter, ssid).ok_or(Outcome::NotAvailable)?;
    let auth = network
        .SecuritySettings()
        .and_then(|s| s.NetworkAuthenticationType())
        .ok();
    Ok(Prepared {
        adapter,
        network,
        auth,
        ssid: ssid.to_string(),
        key: key.filter(|k| !k.is_empty()).map(str::to_string),
        kind: if automatic {
            WiFiReconnectionKind::Automatic
        } else {
            WiFiReconnectionKind::Manual
        },
    })
}

fn start(adapter: &WiFiAdapter, network: &WiFiAvailableNetwork, p: &Prepared) -> Option<Begun> {
    let asked = match &p.key {
        Some(key) => {
            let credential = PasswordCredential::new().ok()?;
            credential.SetPassword(&HSTRING::from(key.as_str())).ok()?;
            adapter.ConnectWithPasswordCredentialAsync(network, p.kind, &credential)
        }
        None => adapter.ConnectAsync(network, p.kind),
    }
    .ok()?;
    Some(Begun(Box::new(move || {
        asked.join().ok()?.ConnectionStatus().ok()
    })))
}

/// Begins the connection on the thread of the windows, as HeMiDock does: only then Windows asks for what it still
/// needs (the sign-in of an enterprise network) in a window of its own; begun from a thread without windows it opened
/// the Wi-Fi page of Settings instead. Returns at once.
pub fn begin(p: &Prepared) -> Option<Begun> {
    start(&p.adapter, &p.network, p)
}

fn result(begun: Begun, most: Duration) -> Option<WiFiConnectionStatus> {
    wait(begun.0, most)
}

/// Waits for the end of the connection begun (a thread): one more try after a scan when the network was just gone,
/// the tool of Windows when Windows refused without a clear reason.
pub fn finish(p: Prepared, begun: Option<Begun>) -> Outcome {
    let mut status = begun.and_then(|b| result(b, Duration::from_secs(25)));
    // just disconnected: the adapter has to see the network once more
    if status == Some(WiFiConnectionStatus::NetworkNotAvailable) {
        let scanning = p.adapter.clone();
        wait(
            move || scanning.ScanAsync().ok()?.join().ok(),
            Duration::from_secs(6),
        );
        if let Some(network) = strongest(&p.adapter, &p.ssid)
            && let Some(again) = start(&p.adapter, &network, &p)
        {
            status = result(again, Duration::from_secs(20)).or(status);
        }
    }
    // refused without a clear reason (some versions of Windows do so for apps): the same through the tool of Windows
    let unclear = [
        WiFiConnectionStatus::AccessRevoked,
        WiFiConnectionStatus::UnspecifiedFailure,
    ];
    let automatic = p.kind == WiFiReconnectionKind::Automatic;
    if status.is_some_and(|s| unclear.contains(&s))
        && fallback(&p.ssid, p.key.as_deref(), p.auth, automatic)
    {
        return Outcome::Connected;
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

/// The folders of the profiles with a key for netsh start so (in %TEMP%).
const TEMP_PREFIX: &str = "HeMiDock-wifi-";

/// Text for XML.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The profile of a network with its key, as netsh takes it.
fn profile(ssid: &str, key: &str, wpa3: bool, automatic: bool) -> String {
    let ssid = escape(ssid);
    let auth = if wpa3 { "WPA3SAE" } else { "WPA2PSK" };
    let mode = if automatic { "auto" } else { "manual" };
    let key = escape(key);
    format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{ssid}</name><SSIDConfig><SSID><name>{ssid}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>{mode}</connectionMode><MSM><security><authEncryption><authentication>{auth}</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{key}</keyMaterial></sharedKey></security></MSM></WLANProfile>"
    )
}

/// The profile with the key: overwritten with zeros and deleted with its folder.
fn wipe(file: &std::path::Path) {
    if let Ok(meta) = std::fs::metadata(file) {
        let _ = std::fs::write(file, vec![0u8; meta.len() as usize]);
        let _ = std::fs::remove_file(file);
    }
    if let Some(folder) = file.parent() {
        let _ = std::fs::remove_dir(folder);
    }
}

/// A profile file left by an end of the dock between writing and deleting it (a crash, the PC switched off): at the
/// start, before any connect.
pub fn wipe_leftovers() {
    let Ok(all) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for dir in all.flatten() {
        if dir.file_name().to_string_lossy().starts_with(TEMP_PREFIX) {
            wipe(&dir.path().join("profile.xml"));
        }
    }
}

fn netsh(args: &str) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(mut child) = std::process::Command::new("netsh.exe")
        .raw_arg(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(8) {
        if let Ok(Some(done)) = child.try_wait() {
            return done.success();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    false
}

/// Connects through netsh, as the original does when Windows refuses the app (`WifiFallback`): with a key, first a
/// profile of the network (in a folder of its own, only as long as netsh reads it).
fn fallback(
    ssid: &str,
    key: Option<&str>,
    auth: Option<NetworkAuthenticationType>,
    automatic: bool,
) -> bool {
    // the name comes from any network nearby: with a quotation mark it could add arguments to netsh – refused
    if ssid.is_empty() || ssid.contains(['"', '\r', '\n']) {
        return false;
    }
    let open = matches!(
        auth,
        Some(NetworkAuthenticationType::Open80211 | NetworkAuthenticationType::None)
    );
    if !open && let Some(key) = key {
        let wpa3 = auth.is_some_and(|a| matches!(a.0, 8..=11));
        let folder = std::env::temp_dir().join(format!(
            "{TEMP_PREFIX}{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        if std::fs::create_dir(&folder).is_err() {
            return false;
        }
        let file = folder.join("profile.xml");
        if std::fs::write(&file, profile(ssid, key, wpa3, automatic)).is_ok() {
            netsh(&format!(
                "wlan add profile filename=\"{}\" user=current",
                file.display()
            ));
        }
        wipe(&file);
    }
    if !netsh(&format!("wlan connect name=\"{ssid}\" ssid=\"{ssid}\"")) {
        return false;
    }
    std::thread::sleep(Duration::from_secs(4));
    true
}

pub fn disconnect() {
    if let Ok(adapter) = adapter() {
        let _ = adapter.Disconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_escapes_the_name_and_the_key() {
        let p = profile("A&B <x>", "k\"<&", true, false);
        assert!(p.contains("<name>A&amp;B &lt;x&gt;</name>"));
        assert!(p.contains("<keyMaterial>k&quot;&lt;&amp;</keyMaterial>"));
        assert!(p.contains("WPA3SAE") && p.contains("<connectionMode>manual<"));
    }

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
