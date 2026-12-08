//! The arrangement of the monitors (Win+P) and the wireless displays to cast to.

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_TOPOLOGY_ID,
    GetDisplayConfigBufferSizes, QDC_DATABASE_CURRENT, QueryDisplayConfig,
};
use windows::Win32::Foundation::ERROR_SUCCESS;

/// How the monitors show the desktop, as the arguments of DisplaySwitch.exe name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topology {
    Internal,
    Clone,
    Extend,
    External,
}

impl Topology {
    pub const ALL: [Topology; 4] = [
        Topology::Internal,
        Topology::Clone,
        Topology::Extend,
        Topology::External,
    ];

    /// The argument of DisplaySwitch.exe.
    pub fn argument(self) -> &'static str {
        match self {
            Topology::Internal => "/internal",
            Topology::Clone => "/clone",
            Topology::Extend => "/extend",
            Topology::External => "/external",
        }
    }
}

/// The current arrangement; None when Windows does not say.
pub fn topology() -> Option<Topology> {
    let (mut paths, mut modes) = (0u32, 0u32);
    // SAFETY: the buffers have the sizes Windows asked for.
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_DATABASE_CURRENT, &mut paths, &mut modes)
            != ERROR_SUCCESS
        {
            return None;
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        let mut id = DISPLAYCONFIG_TOPOLOGY_ID::default();
        let r = QueryDisplayConfig(
            QDC_DATABASE_CURRENT,
            &mut paths,
            path.as_mut_ptr(),
            &mut modes,
            mode.as_mut_ptr(),
            Some(&mut id),
        );
        if r != ERROR_SUCCESS {
            return None;
        }
        match id.0 {
            1 => Some(Topology::Internal),
            2 => Some(Topology::Clone),
            4 => Some(Topology::Extend),
            8 => Some(Topology::External),
            _ => None,
        }
    }
}

/// Switches the arrangement as Win+P does.
pub fn set_topology(t: Topology) {
    let run = std::process::Command::new("DisplaySwitch.exe")
        .arg(t.argument())
        .spawn();
    if let Err(err) = run {
        eprintln!("DisplaySwitch.exe: {err}");
    }
}

/// The wireless displays around, by name (the connected monitors, which the selector returns too, left out). Takes a few
/// seconds: not on the thread of the windows.
pub fn wireless_displays() -> Vec<String> {
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::UI::ViewManagement::ProjectionManager;
    let Ok(selector) = ProjectionManager::GetDeviceSelector() else {
        return vec![];
    };
    let Ok(found) = DeviceInformation::FindAllAsyncAqsFilter(&selector).and_then(|f| f.join())
    else {
        return vec![];
    };
    found
        .into_iter()
        .filter_map(|d| d.Name().ok().map(|n| n.to_string()))
        .filter(|n| !n.to_lowercase().starts_with("generic monitor"))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_topology_can_be_read() {
        eprintln!("topology: {:?}", super::topology());
    }
}
