//! The Fluent colours of Windows 11 for the light and the dark theme.

use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW,
};
use windows::core::{PCWSTR, w};

/// 0xAARRGGBB, not premultiplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const TRANSPARENT: Color = Color(0);
    pub const WHITE: Color = Color(0xFFFF_FFFF);

    /// Alpha, red, green, blue.
    pub const fn argb(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }

    pub fn with_alpha(self, a: u8) -> Color {
        Color(self.0 & 0x00FF_FFFF | (a as u32) << 24)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub light: bool,
    pub text: Color,
    pub text2: Color,
    pub text3: Color,
    pub hover: Color,
    pub pressed: Color,
    pub divider: Color,
    pub control: Color,
    pub control_stroke: Color,
    pub accent: Color,
    pub caution: Color,
    /// A window without transparency.
    pub solid: Color,
}

impl Palette {
    pub const fn new(light: bool, accent: Color) -> Palette {
        if light {
            Palette {
                light,
                text: Color(0xE400_0000),
                text2: Color(0x9E00_0000),
                text3: Color(0x7200_0000),
                // HeMiDock: stronger than WinUI, the highlight was hard to see in the light theme
                hover: Color(0x1F00_0000),
                pressed: Color(0x1400_0000),
                divider: Color(0x0F00_0000),
                control: Color(0xB3FF_FFFF),
                control_stroke: Color(0x0F00_0000),
                accent,
                caution: Color(0xFF9D_5D00),
                solid: Color(0xFFF9_F9F9),
            }
        } else {
            Palette {
                light,
                text: Color(0xFFFF_FFFF),
                text2: Color(0xC5FF_FFFF),
                text3: Color(0x87FF_FFFF),
                hover: Color(0x15FF_FFFF),
                pressed: Color(0x0BFF_FFFF),
                divider: Color(0x15FF_FFFF),
                control: Color(0x0FFF_FFFF),
                control_stroke: Color(0x12FF_FFFF),
                accent,
                caution: Color(0xFFFC_E100),
                solid: Color(0xFF2C_2C2C),
            }
        }
    }

    /// As Windows is set now.
    pub fn of_windows() -> Palette {
        Palette::of(0, None)
    }

    /// `ThemeMode` (0 = as the apps of Windows, 1 = light, 2 = dark) and an own accent colour 0xRRGGBB, else the one of
    /// Windows.
    pub fn of(mode: i32, accent: Option<u32>) -> Palette {
        let light = match mode {
            1 => true,
            2 => false,
            _ => dword(PERSONALIZE, w!("AppsUseLightTheme")).is_some_and(|v| v != 0),
        };
        let accent = accent.map_or_else(
            || {
                let shades = accent_shades();
                // the accent of controls: a lighter shade on the dark theme, a darker one on the light theme
                if light { shades[4] } else { shades[1] }
            },
            |rgb| Color(0xFF00_0000 | rgb),
        );
        Palette::new(light, accent)
    }
}

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

/// "Transparency effects" of Windows.
pub fn windows_transparency() -> bool {
    dword(PERSONALIZE, w!("EnableTransparency")).is_none_or(|v| v != 0)
}

fn dword(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut data = 0u32;
    let mut size = 4u32;
    // SAFETY: `data` holds the 4 bytes `size` says.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    Some(data)
}

/// Light3, Light2, Light1, accent, Dark1, Dark2, Dark3.
fn accent_shades() -> [Color; 7] {
    let mut data = [0u8; 32];
    let mut size = data.len() as u32;
    // SAFETY: `size` is the length of `data`, so no more is written.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some((&raw mut data).cast()),
            Some(&mut size),
        )
    };
    if read.is_err() || size < 28 {
        return [
            0xFF99_EBFF,
            0xFF4C_C2FF,
            0xFF00_91F8,
            0xFF00_78D4,
            0xFF00_67C0,
            0xFF00_3E92,
            0xFF00_1A68,
        ]
        .map(Color);
    }
    std::array::from_fn(|i| {
        let c = &data[i * 4..];
        Color(u32::from_be_bytes([255, c[0], c[1], c[2]]))
    })
}
