//! Where the parts of the dock are, and how big an icon under the mouse is. No windows here.

use config::Settings;
use ui::Rect;

/// Sizes in points.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    pub icon: f32,
    pub system_icon: f32,
    pub tray_icon: f32,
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
            tray_icon: s.tray_icon_size.clamp(12.0, 32.0) as f32,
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

/// The buttons after Start, in the default order of HeMiDock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    Search,
    TaskView,
    Bin,
    Downloads,
}

/// The buttons the settings show; none while the top bar has the system icons.
pub fn extras(s: &Settings) -> Vec<Extra> {
    let bar = s.top_bar && s.dock_position != 3 && s.sys_icons_on_bar;
    let all = [
        (Extra::Search, s.show_search_buttons),
        (Extra::TaskView, s.show_task_view_button),
        (Extra::Bin, s.show_recycle_bin),
        (Extra::Downloads, s.show_downloads),
    ];
    all.into_iter()
        .filter(|(_, on)| *on && !bar)
        .map(|(e, _)| e)
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    pub start: Option<Rect>,
    pub buttons: Vec<(Extra, Rect)>,
    /// The line between the buttons and the apps (`ShowSeparators`).
    pub start_line: Option<Rect>,
    pub apps: Vec<Rect>,
    pub tray: Vec<Rect>,
    /// Opens the hidden tray icons.
    pub arrow: Option<Rect>,
    pub status: Option<Rect>,
    /// The keyboard language.
    pub lang: Option<Rect>,
    pub clock: Option<Rect>,
    pub width: f32,
}

/// What is in the dock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Content<'a> {
    /// The widths of the icons and gaps.
    pub apps: &'a [f32],
    pub tray: usize,
    pub arrow: bool,
    /// The width of the status icons, 0 without any.
    pub status: f32,
    /// The width of the keyboard language, 0 without it.
    pub lang: f32,
    /// The width of the clock.
    pub clock: f32,
}

pub fn places(s: &Settings, sizes: &Sizes, content: Content<'_>) -> Places {
    let Content {
        apps,
        tray,
        arrow,
        status,
        lang,
        clock,
    } = content;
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
    let mut buttons = vec![];
    for extra in extras(s) {
        buttons.push((extra, slot(x)));
        x += sizes.slot + GAP;
    }
    // a line of 1 with 4 on each side, after Start, search or task view
    let first = buttons
        .iter()
        .any(|(e, _)| matches!(e, Extra::Search | Extra::TaskView));
    let start_line = (s.show_separators && (start.is_some() || first)).then(|| {
        let r = Rect::new(x + 4.0, 3.0 + 10.0, 1.0, sizes.slot - 20.0);
        x += 9.0 + GAP;
        r
    });
    let mut places = vec![];
    for &w in apps {
        places.push(Rect::new(x, 3.0, w, sizes.slot));
        x += w + sizes.spacing;
    }
    if !apps.is_empty() {
        x -= sizes.spacing;
    }
    if tray > 0 || arrow || status > 0.0 || lang > 0.0 || s.show_clock {
        x += GAP + DIVIDER;
    }
    let cell = |x: f32, w: f32| {
        let h = sizes.tray_icon + 12.0;
        Rect::new(x, 3.0 + (sizes.slot - h) / 2.0, w, h)
    };
    let wide = sizes.tray_icon + 10.0;
    let icons = (0..tray).map(|i| cell(x + GAP + i as f32 * wide, wide));
    let icons: Vec<Rect> = icons.collect();
    if tray > 0 {
        x += GAP + tray as f32 * wide;
    }
    let arrow = arrow.then(|| {
        let r = cell(x + GAP, 23.0);
        x += GAP + r.w;
        r
    });
    let status = (status > 0.0).then(|| {
        let r = Rect {
            w: status,
            ..cell(x + GAP, status)
        };
        x += GAP + status;
        r
    });
    let lang = (lang > 0.0).then(|| {
        let r = Rect {
            w: lang,
            ..cell(x + GAP, lang)
        };
        x += GAP + lang;
        r
    });
    let clock = s.show_clock.then(|| {
        let r = Rect::new(x + GAP, 3.0, clock, sizes.slot);
        x += GAP + clock;
        r
    });
    Places {
        start,
        buttons,
        start_line,
        apps: places,
        tray: icons,
        arrow,
        status,
        lang,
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
    fn buttons_after_start() {
        let s = Settings {
            show_recycle_bin: true,
            show_search_buttons: true,
            show_separators: true,
            ..Default::default()
        };
        assert_eq!(extras(&s), [Extra::Search, Extra::Bin]);
        let z = Sizes::new(&s);
        let p = places(&s, &z, Content::default());
        let start = p.start.unwrap();
        assert_eq!(p.buttons[0].1.x, start.x + z.slot + 2.0);
        assert!(p.start_line.unwrap().x > p.buttons[1].1.x + z.slot);
        let bar = Settings { top_bar: true, ..s };
        assert!(extras(&bar).is_empty());
    }

    #[test]
    fn parts_follow_each_other() {
        let s = Settings::default();
        let z = Sizes::new(&s);
        let content = Content {
            apps: &[z.slot; 3],
            tray: 2,
            arrow: true,
            status: 50.0,
            lang: 30.0,
            clock: 60.0,
        };
        let p = places(&s, &z, content);
        let mut all = vec![p.start.unwrap()];
        all.extend(&p.apps);
        all.extend(&p.tray);
        all.extend([
            p.arrow.unwrap(),
            p.status.unwrap(),
            p.lang.unwrap(),
            p.clock.unwrap(),
        ]);
        assert!(all.windows(2).all(|w| w[0].x + w[0].w <= w[1].x));
        assert!(all[9].x + all[9].w < p.width);
        assert_eq!(p.apps[1].x - p.apps[0].x, z.slot + z.spacing);
        assert_eq!(places(&s, &z, Content::default()).apps, vec![]);
    }
}
