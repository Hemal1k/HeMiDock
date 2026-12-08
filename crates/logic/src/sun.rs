//! The light and dark mode of Windows by a schedule: by sunrise and sunset or at own times.

use crate::date::Date;

/// The time of sunrise or sunset in UTC hours (the algorithm of the Almanac for Computers); None at polar day or night.
pub fn sun(day_of_year: i64, lat: f64, lon: f64, rising: bool) -> Option<f64> {
    const ZENITH: f64 = 90.833;
    let rad = std::f64::consts::PI / 180.0;
    let lng_hour = lon / 15.0;
    let t = day_of_year as f64 + ((if rising { 6.0 } else { 18.0 }) - lng_hour) / 24.0;
    let m = 0.9856 * t - 3.289;
    let l =
        (m + 1.916 * (m * rad).sin() + 0.020 * (2.0 * m * rad).sin() + 282.634).rem_euclid(360.0);
    let mut ra = ((0.91764 * (l * rad).tan()).atan() / rad).rem_euclid(360.0);
    ra += (l / 90.0).floor() * 90.0 - (ra / 90.0).floor() * 90.0;
    ra /= 15.0;
    let sin_dec = 0.39782 * (l * rad).sin();
    let cos_dec = sin_dec.asin().cos();
    let cos_h =
        ((ZENITH * rad).cos() - sin_dec * (lat * rad).sin()) / (cos_dec * (lat * rad).cos());
    if !(-1.0..=1.0).contains(&cos_h) {
        return None;
    }
    let angle = cos_h.acos() / rad;
    let h = if rising { 360.0 - angle } else { angle } / 15.0;
    let local = h + ra - 0.06571 * t - 6.622;
    Some((local - lng_hour).rem_euclid(24.0))
}

/// Sunrise and sunset in minutes of the local day; 7:00 and 19:00 at polar day or night.
pub fn sun_times(local_seconds: i64, offset_hours: f64, lat: f64, lon: f64) -> (u32, u32) {
    let date = Date::from_days(local_seconds.div_euclid(86_400));
    let day_of_year = date.days() - Date::new(date.year, 1, 1).days() + 1;
    let at = |rising: bool, fallback: u32| match sun(day_of_year, lat, lon, rising) {
        Some(ut) => ((ut + offset_hours).rem_euclid(24.0) * 60.0) as u32,
        None => fallback,
    };
    (at(true, 7 * 60), at(false, 19 * 60))
}

/// "07:30" in minutes; the given hour when it is not a time.
pub fn minutes(text: &str, hours: u32) -> u32 {
    let parsed = text.trim().split_once(':').and_then(|(h, m)| {
        let (h, m): (u32, u32) = (h.parse().ok()?, m.get(..2).unwrap_or(m).parse().ok()?);
        (h < 24 && m < 60).then_some(h * 60 + m)
    });
    parsed.unwrap_or(hours * 60)
}

/// Light at this minute of the day, with light from `from` until `to` (also over midnight).
pub fn light_now(now: u32, from: u32, to: u32) -> bool {
    if from <= to {
        now >= from && now < to
    } else {
        now >= from || now < to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prague_in_summer_and_winter() {
        // 21 June and 21 December at 50.08 N, 14.42 E; summer time +2, winter +1
        let june = Date::new(2026, 6, 21).days() * 86_400;
        let (rise, set) = sun_times(june, 2.0, 50.08, 14.42);
        assert!((290..=305).contains(&rise), "{rise}");
        assert!((1270..=1285).contains(&set), "{set}");
        let december = Date::new(2026, 12, 21).days() * 86_400;
        let (rise, set) = sun_times(december, 1.0, 50.08, 14.42);
        assert!((475..=490).contains(&rise), "{rise}");
        assert!((955..=970).contains(&set), "{set}");
        // polar night
        assert_eq!(sun_times(december, 1.0, 80.0, 15.0), (420, 1140));
    }

    #[test]
    fn times_and_the_mode() {
        assert_eq!(minutes("07:30", 7), 450);
        assert_eq!(minutes("7:05:00", 7), 425);
        assert_eq!(minutes("25:00", 19), 19 * 60);
        assert_eq!(minutes("", 19), 19 * 60);
        assert!(light_now(600, 420, 1140));
        assert!(!light_now(1200, 420, 1140));
        // light over midnight
        assert!(light_now(30, 1320, 60));
        assert!(!light_now(600, 1320, 60));
    }
}
