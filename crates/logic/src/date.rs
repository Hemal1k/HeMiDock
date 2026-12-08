//! Days of the calendar as numbers.

pub const DAY: i64 = 86_400;

/// Seconds since the beginning of 1970 on the clock of some place.
pub type Seconds = i64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i64,
    /// From 1.
    pub month: i64,
    pub day: i64,
}

impl Date {
    pub const fn new(year: i64, month: i64, day: i64) -> Date {
        Date { year, month, day }
    }

    /// Days since the beginning of 1970. March is the first month here, the leap day comes last.
    pub const fn days(self) -> i64 {
        let year = if self.month <= 2 {
            self.year - 1
        } else {
            self.year
        };
        let month = (self.month + 9) % 12;
        let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
        let of_year = (153 * month + 2) / 5 + self.day - 1;
        era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
    }

    pub const fn from_days(days: i64) -> Date {
        let z = days + 719_468;
        let (era, of_era) = (z.div_euclid(146_097), z.rem_euclid(146_097));
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let m = (5 * of_year + 2) / 153;
        let month = if m < 10 { m + 3 } else { m - 9 };
        let late = if month <= 2 { 1 } else { 0 };
        Date {
            year: year + era * 400 + late,
            month,
            day: of_year - (153 * m + 2) / 5 + 1,
        }
    }

    /// Any number of months from the first one of the year, also over its end.
    pub const fn month_start(year: i64, month: i64) -> Date {
        Date::new(
            year + (month - 1).div_euclid(12),
            (month - 1).rem_euclid(12) + 1,
            1,
        )
    }

    pub const fn month_length(self) -> i64 {
        let first = Date::month_start(self.year, self.month);
        Date::month_start(self.year, self.month + 1).days() - first.days()
    }
}

/// 0 = Monday.
pub const fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        assert_eq!(Date::new(1970, 1, 1).days(), 0);
        assert_eq!(Date::new(2000, 3, 1).days(), 11_017);
        for days in (-200_000..200_000).step_by(7) {
            assert_eq!(Date::from_days(days).days(), days);
        }
        assert_eq!(weekday(Date::new(2026, 12, 5).days()), 5);
        assert_eq!(Date::new(2028, 2, 1).month_length(), 29);
        assert_eq!(Date::month_start(2026, 13), Date::new(2027, 1, 1));
    }
}
