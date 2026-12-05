//! Settings → General: the light and dark mode of Windows switched by itself, by sunrise and sunset (at the city of the
//! weather, else a place guessed from the time zone) or at own times. Off by default; Windows is changed only at the
//! moment of a switch, so a mode chosen by hand in between stays until the next one.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, SystemTime};

use config::Settings;
use logic::sun;

/// What the settings say.
#[derive(Clone, PartialEq, Default)]
struct Plan {
    /// 0 off, 1 by the sun, 2 at own times.
    mode: i32,
    light_at: String,
    dark_at: String,
    city: String,
    czech: bool,
}

/// The thread that switches the mode; it ends with the dock.
pub struct ThemeSchedule {
    plans: Sender<Plan>,
    last: std::cell::RefCell<Plan>,
}

impl ThemeSchedule {
    pub fn start() -> ThemeSchedule {
        let (plans, receive) = channel();
        std::thread::spawn(move || run(&receive));
        ThemeSchedule {
            plans,
            last: Default::default(),
        }
    }

    /// The settings now; a changed schedule applies at once.
    pub fn apply(&self, s: &Settings) {
        let plan = Plan {
            mode: s.os_theme_schedule,
            light_at: s.os_theme_light_at.clone(),
            dark_at: s.os_theme_dark_at.clone(),
            city: s.weather_city.clone(),
            czech: logic::text::is_czech(),
        };
        if *self.last.borrow() != plan {
            let _ = self.plans.send(plan.clone());
            self.last.replace(plan);
        }
    }
}

fn run(plans: &Receiver<Plan>) {
    let mut plan = Plan::default();
    let mut last: Option<bool> = None;
    let mut place: Option<(String, f64, f64)> = None;
    loop {
        match plans.recv_timeout(Duration::from_secs(60)) {
            Ok(new) => {
                plan = new;
                last = None;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if plan.mode == 0 {
            continue;
        }
        let utc = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let local = system::web::utc_to_local(utc);
        let (from, to) = if plan.mode == 1 {
            let (lat, lon) = where_(&plan, &mut place, utc);
            sun::sun_times(local, (local - utc) as f64 / 3600.0, lat, lon)
        } else {
            (
                sun::minutes(&plan.light_at, 7),
                sun::minutes(&plan.dark_at, 19),
            )
        };
        let light = sun::light_now((local.rem_euclid(86_400) / 60) as u32, from, to);
        if last != Some(light) {
            last = Some(light);
            system::theme::set_windows(light);
        }
    }
}

/// The city of the weather (looked up once), else the middle of the time zone at 50° north.
fn where_(plan: &Plan, place: &mut Option<(String, f64, f64)>, utc: i64) -> (f64, f64) {
    let city = plan.city.trim();
    if !city.is_empty()
        && place.as_ref().is_none_or(|p| p.0 != city)
        && let Some((lat, lon)) = system::web::find_place(city, plan.czech)
    {
        *place = Some((city.to_string(), lat, lon));
    }
    match place {
        Some((c, lat, lon)) if c == city => (*lat, *lon),
        _ => {
            // the offset without summer time: the one of January
            let january = utc - utc.rem_euclid(365 * 86_400);
            let base = (system::web::utc_to_local(january) - january) as f64 / 3600.0;
            (50.0, base * 15.0)
        }
    }
}
