//! The VPN connections of Windows: which one is up, connecting and disconnecting.

use std::path::PathBuf;

/// The VPN connections set up in Windows: the names in the phone books of the user and of all users.
pub fn profiles() -> Vec<String> {
    let roots = [std::env::var_os("APPDATA"), std::env::var_os("ProgramData")];
    let mut names: Vec<String> = vec![];
    for root in roots.into_iter().flatten() {
        let book = PathBuf::from(root).join(r"Microsoft\Network\Connections\Pbk\rasphone.pbk");
        let Ok(text) = std::fs::read(&book) else {
            continue;
        };
        for line in String::from_utf8_lossy(&text).lines() {
            let line = line.trim();
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']'))
                && !name.is_empty()
                && !names.iter().any(|n| n.eq_ignore_ascii_case(name))
            {
                names.push(name.to_string());
            }
        }
    }
    names
}

/// The name of the VPN connection that is up, None when none: a PPP link, a connection of Windows or an adapter of a
/// known VPN.
pub fn active(profiles: &[String]) -> Option<String> {
    const KNOWN: [&str; 5] = ["vpn", "wireguard", "openvpn", "wintun", "tap-windows"];
    crate::network::adapters()
        .into_iter()
        .find(|a| {
            let description = a.description.to_lowercase();
            a.up && (a.ppp
                || profiles.iter().any(|p| p.eq_ignore_ascii_case(&a.name))
                || KNOWN.iter().any(|k| description.contains(k)))
        })
        .map(|a| a.name)
}

fn run(program: &str, args: &[&str]) {
    use std::os::windows::process::CommandExt;
    // without a console window, as `Fg.Run` of the original
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let run = std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(err) = run {
        eprintln!("{program}: {err}");
    }
}

/// The quick button: a connected VPN of Windows is disconnected; otherwise the first one is connected through its own
/// dialog (it asks for the password when it is not saved). False when there is none: the caller opens the settings.
pub fn toggle() -> bool {
    let profiles = profiles();
    match active(&profiles) {
        Some(up) if profiles.iter().any(|p| p.eq_ignore_ascii_case(&up)) => {
            run("rasdial.exe", &[&up, "/disconnect"]);
            true
        }
        None if !profiles.is_empty() => {
            run("rasphone.exe", &["-d", &profiles[0]]);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_connections_can_be_read() {
        let profiles = super::profiles();
        eprintln!("vpn: {profiles:?}, up: {:?}", super::active(&profiles));
    }
}
