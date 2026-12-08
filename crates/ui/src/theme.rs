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
            // as WinUI does with the shades it derives: lighter on the dark theme, darker on the light one
            |rgb| own_shade(rgb, light),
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

/// The shade of an own accent colour 0xRRGGBB for controls: as Light2 of the palette of Windows on the dark theme, as
/// Dark1 on the light one (the hue and saturation stay, the lightness moves). For 0x0078D4 Windows gives 0x4CC2FF and
/// 0x0067C0.
pub fn own_shade(rgb: u32, light: bool) -> Color {
    let [r, g, b] = [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8].map(|c| f32::from(c) / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let l = (most + least) / 2.0;
    let d = most - least;
    let s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs())
    };
    let h = if d == 0.0 {
        0.0
    } else if most == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if most == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let l = if light { l * 0.9 } else { l + (1.0 - l) * 0.4 };
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u32;
    Color(0xFF00_0000 | byte(r) << 16 | byte(g) << 8 | byte(b))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shades_of_an_own_accent() {
        let near = |a: Color, b: u32| {
            let [_, r, g, bl] = a.0.to_be_bytes();
            let [_, r2, g2, b2] = b.to_be_bytes();
            [(r, r2), (g, g2), (bl, b2)]
                .iter()
                .all(|(x, y)| x.abs_diff(*y) <= 40)
        };
        assert!(
            near(own_shade(0x0078D4, false), 0x4CC2FF),
            "{:X}",
            own_shade(0x0078D4, false).0
        );
        assert!(
            near(own_shade(0x0078D4, true), 0x0067C0),
            "{:X}",
            own_shade(0x0078D4, true).0
        );
        assert_eq!(
            own_shade(0x808080, true).0 & 0xFF,
            own_shade(0x808080, true).0 >> 8 & 0xFF
        );
    }
}
