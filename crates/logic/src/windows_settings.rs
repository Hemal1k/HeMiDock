//! The settings, Control Panel parts and tools of Windows the search of Start finds, as `SettingDefs` of the original.

use crate::search::{score, simple};

pub struct Def {
    /// In English; the translated name finds it too.
    pub name: &'static str,
    pub keywords: &'static str,
    /// What opens: a page of the settings, a console, a program, an applet or a folder of the shell.
    pub target: &'static str,
    /// A tool of Windows, not a page of the settings.
    pub tool: bool,
}

const fn setting(name: &'static str, keywords: &'static str, target: &'static str) -> Def {
    Def {
        name,
        keywords,
        target,
        tool: false,
    }
}

const fn tool(name: &'static str, keywords: &'static str, target: &'static str) -> Def {
    Def {
        name,
        keywords,
        target,
        tool: true,
    }
}

#[rustfmt::skip]
pub const DEFS: &[Def] = &[
    setting("Display", "monitor resolution brightness night light scale", r"ms-settings:display"),
    setting("Sound", "volume speakers microphone audio output input", r"ms-settings:sound"),
    setting("Notifications", "alerts toast", r"ms-settings:notifications"),
    setting("Focus", "do not disturb quiet hours", r"ms-settings:quiethours"),
    setting("Power & battery", "sleep battery saver power mode", r"ms-settings:powersleep"),
    setting("Storage", "disk space cleanup storage sense", r"ms-settings:storagesense"),
    setting("Multitasking", "snap windows desktops", r"ms-settings:multitasking"),
    setting("Clipboard", "history paste", r"ms-settings:clipboard"),
    setting("Remote Desktop", "rdp remote", r"ms-settings:remotedesktop"),
    setting("About", "device name specs windows version pc", r"ms-settings:about"),
    setting("Troubleshoot", "fix problems", r"ms-settings:troubleshoot"),
    setting("Recovery", "reset this pc", r"ms-settings:recovery"),
    setting("Activation", "license product key", r"ms-settings:activation"),
    setting("Bluetooth & devices", "bluetooth pair devices", r"ms-settings:bluetooth"),
    setting("Printers & scanners", "printer scanner", r"ms-settings:printers"),
    setting("Mouse", "pointer cursor buttons scroll", r"ms-settings:mousetouchpad"),
    setting("Touchpad", "gestures", r"ms-settings:devices-touchpad"),
    setting("Typing", "keyboard autocorrect", r"ms-settings:typing"),
    setting("AutoPlay", "removable drives", r"ms-settings:autoplay"),
    setting("USB", "usb devices", r"ms-settings:usb"),
    setting("Network & internet", "network status connection", r"ms-settings:network"),
    setting("Wi-Fi", "wireless networks", r"ms-settings:network-wifi"),
    setting("Ethernet", "wired network lan", r"ms-settings:network-ethernet"),
    setting("VPN", "virtual private network", r"ms-settings:network-vpn"),
    setting("Airplane mode", "flight wireless", r"ms-settings:network-airplanemode"),
    setting("Mobile hotspot", "tethering share internet", r"ms-settings:network-mobilehotspot"),
    setting("Proxy", "proxy server", r"ms-settings:network-proxy"),
    setting("Personalization", "theme appearance", r"ms-settings:personalization"),
    setting("Background", "wallpaper desktop picture", r"ms-settings:personalization-background"),
    setting("Colors", "accent dark mode light mode transparency", r"ms-settings:personalization-colors"),
    setting("Themes", "theme", r"ms-settings:themes"),
    setting("Lock screen", "lock screen picture", r"ms-settings:lockscreen"),
    setting("Taskbar", "taskbar settings", r"ms-settings:taskbar"),
    setting("Start settings", "start menu layout", r"ms-settings:personalization-start"),
    setting("Fonts", "typeface install fonts", r"ms-settings:fonts"),
    setting("Installed apps", "uninstall programs apps features", r"ms-settings:appsfeatures"),
    setting("Default apps", "default browser file types", r"ms-settings:defaultapps"),
    setting("Startup apps", "autostart run at login", r"ms-settings:startupapps"),
    setting("Optional features", "windows features", r"ms-settings:optionalfeatures"),
    setting("App execution aliases", "alias aliases aliasy advanced app settings rozšířené nastavení aplikací spouštění", r"ms-settings:advanced-apps"),
    setting("Accounts", "your info profile user", r"ms-settings:yourinfo"),
    setting("Sign-in options", "password pin windows hello fingerprint", r"ms-settings:signinoptions"),
    setting("Email & accounts", "mail accounts", r"ms-settings:emailandaccounts"),
    setting("Other users", "family users add account", r"ms-settings:otherusers"),
    setting("Date & time", "clock time zone", r"ms-settings:dateandtime"),
    setting("Language & region", "language keyboard region format", r"ms-settings:regionlanguage"),
    setting("Speech", "voice speech recognition", r"ms-settings:speech"),
    setting("Game Mode", "gaming performance", r"ms-settings:gaming-gamemode"),
    setting("Accessibility", "ease of access", r"ms-settings:easeofaccess"),
    setting("Narrator", "screen reader", r"ms-settings:easeofaccess-narrator"),
    setting("Magnifier", "zoom screen", r"ms-settings:easeofaccess-magnifier"),
    setting("Text size", "bigger text", r"ms-settings:easeofaccess-display"),
    setting("Privacy & security", "privacy permissions", r"ms-settings:privacy"),
    setting("Location", "location privacy gps", r"ms-settings:privacy-location"),
    setting("Camera privacy", "webcam permissions", r"ms-settings:privacy-webcam"),
    setting("Microphone privacy", "microphone permissions", r"ms-settings:privacy-microphone"),
    setting("Windows Update", "updates upgrade check for updates", r"ms-settings:windowsupdate"),
    setting("Windows Security", "antivirus defender firewall", r"windowsdefender:"),
    tool("Control Panel", "classic settings", r"control.exe"),
    tool("Device Manager", "drivers hardware devmgmt", r"devmgmt.msc"),
    tool("Disk Management", "partitions volumes diskmgmt", r"diskmgmt.msc"),
    tool("Computer Management", "compmgmt", r"compmgmt.msc"),
    tool("Services", "services.msc background services", r"services.msc"),
    tool("Event Viewer", "logs eventvwr", r"eventvwr.msc"),
    tool("Task Manager", "processes performance taskmgr", r"taskmgr.exe"),
    tool("Registry Editor", "regedit registry", r"regedit.exe"),
    tool("System Information", "msinfo32 hardware summary", r"msinfo32.exe"),
    tool("Resource Monitor", "resmon cpu memory disk network", r"resmon.exe"),
    tool("Network Connections", "ncpa adapters", r"ncpa.cpl"),
    tool("Programs and Features", "appwiz uninstall", r"appwiz.cpl"),
    tool("Power Options", "powercfg power plan", r"powercfg.cpl"),
    tool("Environment Variables", "path variables system properties", r"SystemPropertiesAdvanced.exe"),
    setting("Device encryption", "bitlocker encryption sifrovani zarizeni", r"ms-settings:deviceencryption"),
    tool("BitLocker Drive Encryption", "bitlocker encryption recovery key sifrovani obnovovaci klic", r"shell:::{D9EF8727-CAC2-4e60-809E-86F80A666C91}"),
    tool("Credential Manager", "passwords credentials hesla prihlasovaci udaje", r"shell:::{1206F5F1-0569-412C-8FEC-3204630DFB70}"),
    tool("User Accounts", "users account uzivatelske ucty", r"shell:::{60632754-c523-4b62-b45c-4172da012619}"),
    tool("Windows Defender Firewall", "firewall brana", r"firewall.cpl"),
    tool("Sound (classic)", "mmsys playback recording devices zvuk prehravani nahravani", r"mmsys.cpl"),
    tool("Mouse properties", "mouse pointer mys ukazatel", r"main.cpl"),
    tool("System Properties", "sysdm computer name remote system restore vlastnosti systemu", r"sysdm.cpl"),
    tool("Region (classic)", "intl formats region format", r"intl.cpl"),
    tool("Internet Options", "inetcpl internet moznosti", r"inetcpl.cpl"),
    tool("Indexing Options", "index search indexovani hledani", r"shell:::{87D66A43-7B11-4A28-9811-C86EE395ACF7}"),
    tool("File Explorer Options", "folder options hidden files extensions moznosti slozky skryte soubory pripony", r"shell:::{6DFD7C5C-2451-11d3-A299-00C04F8EF6AF}"),
    tool("Windows Tools", "administrative tools nastroje pro spravu", r"shell:::{D20EA4E1-3957-11d2-A40B-0C5020524153}"),
    tool("Task Scheduler", "taskschd plan scheduled tasks planovac uloh", r"taskschd.msc"),
    tool("Local Group Policy Editor", "gpedit policy zasady", r"gpedit.msc"),
    tool("Local Users and Groups", "lusrmgr users groups uzivatele skupiny", r"lusrmgr.msc"),
    tool("Disk Cleanup", "cleanmgr cleanup space vycisteni disku", r"cleanmgr.exe"),
    tool("Defragment and Optimize Drives", "dfrgui defrag trim optimize defragmentace optimalizace", r"dfrgui.exe"),
    tool("Recovery Drive", "recoverydrive usb recovery obnovovaci jednotka", r"RecoveryDrive.exe"),
    tool("Performance Monitor", "perfmon performance vykon", r"perfmon.exe"),
    tool("Certificates", "certmgr certificates certifikaty", r"certmgr.msc"),
];

impl Def {
    /// A part of the Control Panel: its applets (.cpl), the panel itself and the system properties.
    pub fn control_panel(&self) -> bool {
        let t = self.target.to_ascii_lowercase();
        t.ends_with(".cpl")
            || t == "control.exe"
            || t.starts_with("systemproperties")
            || t.starts_with("shell:::")
    }

    /// The group in the results: the settings, the Control Panel, the tools.
    pub fn group(&self) -> u8 {
        match (self.tool, self.control_panel()) {
            (false, _) => 0,
            (true, true) => 1,
            (true, false) => 2,
        }
    }
}

/// At most five that fit `query` (through `simple`), by the English and the translated name and the keywords, the
/// settings first, then the Control Panel, then the tools.
pub fn find(query: &str, translated: impl Fn(&'static str) -> String) -> Vec<&'static Def> {
    let mut found: Vec<(u32, &Def)> = DEFS
        .iter()
        .filter_map(|d| {
            let name =
                score(&simple(d.name), query).max(score(&simple(&translated(d.name)), query));
            let words = if simple(d.keywords).contains(query) {
                200
            } else {
                0
            };
            let best = name.max(words);
            (best > 0).then_some((best, d))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.truncate(5);
    let mut defs: Vec<&Def> = found.into_iter().map(|(_, d)| d).collect();
    defs.sort_by_key(|d| d.group());
    defs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_tools() {
        let same = |s: &'static str| s.to_string();
        let names = |q: &str| {
            find(&simple(q), same)
                .iter()
                .map(|d| d.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("sound")[0], "Sound");
        assert!(names("alias").contains(&"App execution aliases"));
        let regedit = names("regedit");
        assert_eq!(regedit, ["Registry Editor"]);
        // the translated name finds it too
        let czech = |s: &'static str| {
            if s == "Device Manager" {
                "Správce zařízení".into()
            } else {
                s.to_string()
            }
        };
        assert_eq!(find(&simple("spravce"), czech)[0].name, "Device Manager");
        assert!(
            DEFS.iter()
                .any(|d| d.name == "Certificates" && d.tool && !d.control_panel())
        );
        assert!(
            DEFS.iter()
                .any(|d| d.name == "Power Options" && d.group() == 1)
        );
        assert!(names("x").len() <= 5);
    }
}
