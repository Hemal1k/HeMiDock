//! Where the parts of the dock are, and how big an icon under the mouse is. No windows here.

use config::Settings;
use ui::Rect;

/// Sizes in points.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    pub icon: f32,
    pub system_icon: f32,
    /// The square place of an icon.
    pub slot: f32,
    spacing: f32,
    pad: f32,
    /// How many times bigger the icon under the mouse is.
    pub magnification: f32,
    spread: f32,
}

impl Sizes {
    pub fn new(s: &Settings) -> Sizes {
        let icon = (s.icon_size.clamp(24.0, 96.0) * s.icon_scale / 100.0).round() as f32;
        let slot = icon.max(s.icon_size as f32) + 10.0;
        // a full dock has only the highlight
        let wanted = if s.hover_effect == 1 || s.dock_full != 0 {
            1.0
        } else {
            s.magnification as f32
        };
        Sizes {
            icon,
            system_icon: (s.icon_size * s.sys_icon_scale / 100.0).round() as f32,
            slot,
            spacing: s.icon_spacing as f32,
            pad: s.end_padding as f32,
            magnification: wanted.min((slot - 4.0) / icon).max(1.0),
            spread: s.magnification_spread.max(1.5) as f32 * slot / 2.0,
        }
    }

    pub fn height(&self) -> f32 {
        self.slot + 6.0
    }

    /// The scale of an icon whose middle is `distance` from the mouse.
    pub fn magnified(&self, distance: f32) -> f32 {
        let d = distance.abs() / self.spread;
        if d >= 1.0 {
            return 1.0;
        }
        let near = ((d * std::f32::consts::PI).cos() + 1.0) / 2.0;
        1.0 + (self.magnification - 1.0) * near
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    pub start: Option<Rect>,
    pub apps: Vec<Rect>,
    pub clock: Option<Rect>,
    pub width: f32,
}

/// `clock` = the width of the clock.
pub fn places(s: &Settings, sizes: &Sizes, apps: usize, clock: f32) -> Places {
    // between the parts of the row
    const GAP: f32 = 2.0;
    // before the notification area: a line with 28 on each side, the place stays without the line
    const DIVIDER: f32 = 57.0;
    let slot = |x: f32| Rect::new(x, 3.0, sizes.slot, sizes.slot);
    let mut x = sizes.pad + 1.5;
    let start = s.show_start_button.then(|| slot(x));
    if start.is_some() {
        x += sizes.slot + GAP;
    }
    let step = sizes.slot + sizes.spacing;
    let places = (0..apps).map(|i| slot(x + i as f32 * step)).collect();
    if apps > 0 {
        x += apps as f32 * step - sizes.spacing;
    }
    let clock = s.show_clock.then(|| {
        x += 2.0 * GAP + DIVIDER;
        let r = Rect::new(x, 3.0, clock, sizes.slot);
        x += clock;
        r
    });
    Places {
        start,
        apps: places,
        clock,
        width: x + 1.5 + sizes.pad,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_stay_inside_the_dock() {
        for (icon_size, magnification) in [(24.0, 1.8), (34.0, 1.15), (96.0, 1.5)] {
            let s = Settings {
                icon_size,
                magnification,
                hover_effect: 2,
                ..Default::default()
            };
            let z = Sizes::new(&s);
            assert!(z.icon * z.magnified(0.0) <= z.slot - 3.9);
            assert_eq!(z.magnified(1000.0), 1.0);
        }
    }

    #[test]
    fn parts_follow_each_other() {
        let s = Settings::default();
        let z = Sizes::new(&s);
        let p = places(&s, &z, 3, 60.0);
        assert!(p.start.unwrap().x < p.apps[0].x && p.apps[2].x < p.clock.unwrap().x);
        assert_eq!(p.apps[1].x - p.apps[0].x, z.slot + z.spacing);
        assert_eq!(places(&s, &z, 0, 60.0).apps, vec![]);
    }
}
