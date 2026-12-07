//! The system controls as rows of the search (Start and the quick search), as the original's `QuickControlView`: the
//! name whole and right of it the slider with its value, the switch with "On" / "Off", or the buttons of a choice
//! sharing the width the name leaves (long names of devices end with "…"; the buttons with signs drop their names when
//! those do not fit). An action has only its line under the name.

use crate::control::{on_accent, paint_slider, slider_bar, wifi::paint_switch_at};
use logic::text::t;
use ui::*;

/// What a control shows right of its name.
#[derive(Clone, Debug, PartialEq)]
pub enum Widget {
    /// An action: only its line under the name.
    Text,
    Toggle(bool),
    /// 0 to 1.
    Slider(f32),
    /// The options, their signs (may be none) and the one chosen.
    Choice(Vec<String>, Vec<char>, Option<usize>),
}

/// A control the search found.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub sign: char,
    pub id: String,
    /// The line under the name (an action, "Not available on this PC").
    pub sub: String,
    pub widget: Widget,
}

/// A press on the part of a control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Slider(f32),
    Choice(usize),
}

const VALUE: Style = Style::new(Font::Text, 13.0, Align::End);
const STATE: Style = Style::new(Font::Text, 14.0, Align::Start);
const OPTION: Style = Style::new(Font::Text, 13.0, Align::Middle);
const VALUE_W: f32 = 32.0;
const SWITCH_W: f32 = 40.0;
/// Room for "On" / "Off" in the longer languages ("Vypnuto").
const STATE_W: f32 = 70.0;
const OPTION_MAX: f32 = 170.0;

/// The width the widget wants at most and at least.
fn wish(w: &Widget) -> (f32, f32) {
    match w {
        Widget::Text => (0.0, 0.0),
        // the slider 80 to 220, its value right of it
        Widget::Slider(_) => (220.0 + 8.0 + VALUE_W, 80.0 + 8.0 + VALUE_W),
        Widget::Toggle(_) => (SWITCH_W + 10.0 + STATE_W, SWITCH_W + 10.0 + STATE_W),
        Widget::Choice(options, ..) => {
            let n = options.len() as f32;
            (n * OPTION_MAX + (n - 1.0).max(0.0) * 4.0, n * 36.0)
        }
    }
}

/// The place of the widget in the row `r` whose name starts at `text_x` and needs `name_w`, and the width left for
/// the name: the name whole when it can be, the widget in the rest.
pub fn place(w: &Widget, r: Rect, text_x: f32, name_w: f32) -> (Option<Rect>, f32) {
    let right = r.x + r.w - 10.0;
    let (most, least) = wish(w);
    if most == 0.0 {
        return (None, right - text_x);
    }
    let free = right - (text_x + name_w + 12.0);
    let width = free.min(most).max(least);
    let x = right - width;
    (Some(Rect::new(x, r.y, width, r.h)), x - 12.0 - text_x)
}

fn slider_part(area: Rect) -> Rect {
    Rect::new(area.x, area.y, area.w - 8.0 - VALUE_W, area.h)
}

fn option_parts(area: Rect, n: usize) -> Vec<Rect> {
    let n = n.max(1);
    let w = ((area.w - (n - 1) as f32 * 4.0) / n as f32).min(OPTION_MAX);
    let start = area.x + area.w - (w * n as f32 + (n - 1) as f32 * 4.0);
    let h = 30.0f32.min(area.h - 8.0);
    (0..n)
        .map(|i| {
            Rect::new(
                start + i as f32 * (w + 4.0),
                area.y + (area.h - h) / 2.0,
                w,
                h,
            )
        })
        .collect()
}

/// Where a press at `x` lands: the slider at its level, a button of a choice; None for the rest of the row.
pub fn hit(w: &Widget, area: Rect, x: f32, y: f32) -> Option<Hit> {
    match w {
        Widget::Slider(_) if area.contains(x, y) => {
            let bar = slider_bar(slider_part(area));
            Some(Hit::Slider(((x - bar.x) / bar.w).clamp(0.0, 1.0)))
        }
        Widget::Choice(options, ..) => option_parts(area, options.len())
            .iter()
            .position(|r| r.contains(x, y))
            .map(Hit::Choice),
        _ => None,
    }
}

/// The widget changed by a press, as it shows before the system reads it again.
pub fn apply(w: &mut Widget, h: Hit) {
    match (w, h) {
        (Widget::Slider(level), Hit::Slider(to)) => *level = to,
        (Widget::Choice(_, _, chosen), Hit::Choice(i)) => *chosen = Some(i),
        _ => {}
    }
}

pub fn paint(p: &Painter, w: &Widget, area: Rect, c: &Palette) {
    match w {
        Widget::Text => {}
        Widget::Slider(level) => {
            paint_slider(p, slider_part(area), *level, c);
            let value = Rect::new(area.x + area.w - VALUE_W, area.y, VALUE_W, area.h);
            let shown = format!("{}", (level * 100.0).round());
            p.text(&shown, value, VALUE, c.text2);
        }
        Widget::Toggle(on) => {
            let switch = Rect::new(area.x, area.y + (area.h - 20.0) / 2.0, SWITCH_W, 20.0);
            paint_switch_at(p, switch, if *on { 1.0 } else { 0.0 }, false, c);
            let text = Rect::new(switch.x + SWITCH_W + 10.0, area.y, STATE_W, area.h);
            p.text(t(if *on { "On" } else { "Off" }), text, STATE, c.text);
        }
        Widget::Choice(options, signs, chosen) => {
            let parts = option_parts(area, options.len());
            // the names only when all of them fit, else the signs alone
            let names = signs.is_empty()
                || options
                    .iter()
                    .zip(&parts)
                    .all(|(o, r)| p.gfx.measure(o, OPTION) + 14.0 + 6.0 + 20.0 <= r.w);
            for (i, (name, r)) in options.iter().zip(&parts).enumerate() {
                let on = *chosen == Some(i);
                if on {
                    p.fill(*r, 6.0, c.accent);
                } else {
                    p.fill(*r, 6.0, c.control);
                    p.outline(*r, 6.0, c.control_stroke);
                }
                let ink = if on { on_accent(c) } else { c.text };
                match signs.get(i) {
                    Some(&sign) if names => {
                        let need = p.gfx.measure(name, OPTION).min(r.w - 40.0);
                        let x = r.x + (r.w - 14.0 - 6.0 - need) / 2.0;
                        p.glyph(sign, Rect::new(x, r.y, 14.0, r.h), 14.0, ink);
                        let text = Rect::new(x + 20.0, r.y, need + 1.0, r.h);
                        p.text(
                            name,
                            text,
                            Style {
                                align: Align::Start,
                                ..OPTION
                            },
                            ink,
                        );
                    }
                    Some(&sign) => p.glyph(sign, *r, 14.0, ink),
                    None => p.text(name, r.inset(6.0), OPTION, ink),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_stays_whole() {
        let r = Rect::new(0.0, 0.0, 500.0, 52.0);
        // room enough: the slider as wide as it wants, the name whole
        let w = Widget::Slider(0.5);
        let (area, name) = place(&w, r, 50.0, 60.0);
        let area = area.unwrap();
        assert_eq!(area.w, 260.0);
        assert!(name >= 60.0 && area.x + area.w == 490.0);
        // a narrow row: the slider keeps its least width, the name is cut
        let narrow = Rect::new(0.0, 0.0, 220.0, 52.0);
        let (area, name) = place(&w, narrow, 50.0, 100.0);
        assert_eq!(area.unwrap().w, 120.0);
        assert!(name < 100.0);
        // an action has nothing right of its name
        assert_eq!(place(&Widget::Text, r, 50.0, 60.0).0, None);
    }

    #[test]
    fn presses_land_on_their_part() {
        let area = Rect::new(100.0, 0.0, 260.0, 52.0);
        let w = Widget::Slider(0.2);
        let bar = slider_bar(slider_part(area));
        assert_eq!(hit(&w, area, bar.x, 26.0), Some(Hit::Slider(0.0)));
        assert_eq!(hit(&w, area, bar.x + bar.w, 26.0), Some(Hit::Slider(1.0)));
        let choice = Widget::Choice(vec!["A".into(), "B".into()], vec![], Some(0));
        let parts = option_parts(area, 2);
        let second = parts[1];
        assert_eq!(
            hit(&choice, area, second.x + 1.0, 26.0),
            Some(Hit::Choice(1))
        );
        assert_eq!(hit(&choice, area, parts[0].x - 2.0, 26.0), None);
        let mut changed = choice.clone();
        apply(&mut changed, Hit::Choice(1));
        assert_eq!(
            changed,
            Widget::Choice(vec!["A".into(), "B".into()], vec![], Some(1))
        );
    }
}
