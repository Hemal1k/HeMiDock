//! Is the PC connected, and how.

use windows::Networking::Connectivity::NetworkInformation;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::AF_UNSPEC;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    /// The signal from 0 to 4 when connected.
    pub wifi: Option<u8>,
    pub cable: bool,
    /// The PC has Wi-Fi, connected or not.
    pub has_wifi: bool,
    pub name: String,
}

impl Network {
    pub(crate) fn now() -> Network {
        let mut n = Network::default();
        let mut names = vec![];
        for a in adapters().into_iter().filter(|a| a.physical) {
            n.has_wifi |= a.wifi;
            if a.connected && a.wifi && n.wifi.is_none() {
                let (bars, name) = signal().unwrap_or((4, a.name));
                n.wifi = Some(bars);
                names.insert(0, format!("Wi-Fi: {name}"));
            } else if a.connected && !a.wifi && !n.cable {
                n.cable = true;
                names.push(a.name);
            }
        }
        n.name = names.join(" · ");
        n
    }

    pub fn connected(&self) -> bool {
        self.cable || self.wifi.is_some()
    }
}

/// The bars and the name of the Wi-Fi in use.
fn signal() -> Option<(u8, String)> {
    let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
    if !profile.IsWlanConnectionProfile().ok()? {
        return None;
    }
    let bars = profile.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4);
    Some((bars, profile.ProfileName().ok()?.to_string()))
}

pub(crate) struct Adapter {
    pub name: String,
    pub description: String,
    pub wifi: bool,
    /// Wi-Fi or a cable.
    pub physical: bool,
    /// A dial-up or VPN link (PPP).
    pub ppp: bool,
    pub up: bool,
    pub connected: bool,
}

/// All the network adapters.
pub(crate) fn adapters() -> Vec<Adapter> {
    let mut list = vec![];
    let mut size = 32 * 1024;
    // u64: the structs in it need to be aligned
    let mut buffer: Vec<u64> = vec![];
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    for _ in 0..3 {
        buffer.resize(size as usize / 8 + 1, 0);
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: the buffer is at least as big as `size`.
        let r = unsafe {
            GetAdaptersAddresses(AF_UNSPEC.0.into(), flags, None, Some(first), &mut size)
        };
        match r {
            0 => {
                let mut next = first.cast_const();
                // SAFETY: Windows linked the structs inside of the buffer; the last one leads nowhere.
                while let Some(a) = unsafe { next.as_ref() } {
                    const IF_TYPE_PPP: u32 = 23;
                    list.push(Adapter {
                        // SAFETY: texts in the buffer.
                        name: unsafe { a.FriendlyName.to_string() }.unwrap_or_default(),
                        description: unsafe { a.Description.to_string() }.unwrap_or_default(),
                        wifi: a.IfType == IF_TYPE_IEEE80211,
                        physical: matches!(a.IfType, IF_TYPE_IEEE80211 | IF_TYPE_ETHERNET_CSMACD),
                        ppp: a.IfType == IF_TYPE_PPP,
                        up: a.OperStatus == IfOperStatusUp,
                        connected: a.OperStatus == IfOperStatusUp
                            && !a.FirstGatewayAddress.is_null(),
                    });
                    next = a.Next;
                }
                break;
            }
            // it grew meanwhile: `size` says how much is needed
            111 => continue,
            _ => break,
        }
    }
    list
}
