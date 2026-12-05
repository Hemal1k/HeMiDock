//! Appointments of an internet calendar (RFC 5545): time zones, repeats and single changed or cancelled days.

use crate::date::{DAY, Date, Seconds, weekday};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub summary: String,
    pub location: String,
    /// On the clock of the user.
    pub start: Seconds,
    pub end: Seconds,
    pub all_day: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Zone {
    /// The clock of the user, wherever that is.
    Local,
    Utc,
    Named(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Moment {
    /// On the clock of the zone.
    at: Seconds,
    zone: Zone,
    day_only: bool,
}

impl Moment {
    fn read(parameters: &str, value: &str) -> Option<Moment> {
        let number = |from: usize, to: usize| value.get(from..to)?.parse::<i64>().ok();
        let date = Date::new(number(0, 4)?, number(4, 6)?, number(6, 8)?);
        let day = date.days() * DAY;
        if value.len() == 8 {
            return Some(Moment {
                at: day,
                zone: Zone::Local,
                day_only: true,
            });
        }
        let time = number(9, 11)? * 3600 + number(11, 13)? * 60 + number(13, 15)?;
        let named = || {
            let mut all = parameters.split(';');
            let name = all.find_map(|p| p.strip_prefix("TZID="))?;
            Some(Zone::Named(name.trim_matches('"').into()))
        };
        let zone = if value.ends_with('Z') {
            Zone::Utc
        } else {
            named().unwrap_or(Zone::Local)
        };
        Some(Moment {
            at: day + time,
            zone,
            day_only: false,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Every {
    Day,
    Week,
    Month,
    Year,
}

/// How an appointment repeats.
#[derive(Clone, Debug, PartialEq)]
struct Rule {
    every: Every,
    interval: i64,
    count: Option<usize>,
    until: Option<Moment>,
    /// Which one in the month (0 = each, -1 = the last one), and the day of the week.
    days: Vec<(i64, i64)>,
    month_days: Vec<i64>,
    months: Vec<i64>,
    positions: Vec<i64>,
    week_start: i64,
}

fn day_name(name: &str) -> Option<i64> {
    let all = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    all.iter().position(|d| *d == name).map(|i| i as i64)
}

impl Rule {
    fn read(text: &str) -> Option<Rule> {
        let parts: HashMap<&str, &str> =
            text.split(';').filter_map(|p| p.split_once('=')).collect();
        let get = |k: &str| parts.get(k).copied().unwrap_or_default();
        let numbers = |k: &str| get(k).split(',').filter_map(|n| n.parse().ok()).collect();
        let day = |d: &str| {
            let (n, name) = d.split_at_checked(d.len().checked_sub(2)?)?;
            Some((n.parse().unwrap_or(0), day_name(name)?))
        };
        Some(Rule {
            every: match get("FREQ") {
                "DAILY" => Every::Day,
                "WEEKLY" => Every::Week,
                "MONTHLY" => Every::Month,
                "YEARLY" => Every::Year,
                _ => return None,
            },
            interval: get("INTERVAL").parse().unwrap_or(1).max(1),
            count: get("COUNT").parse().ok(),
            until: Moment::read("", get("UNTIL")),
            days: get("BYDAY").split(',').filter_map(day).collect(),
            month_days: numbers("BYMONTHDAY"),
            months: numbers("BYMONTH"),
            positions: numbers("BYSETPOS"),
            week_start: day_name(get("WKST")).unwrap_or(0),
        })
    }

    /// The days of a month, for an appointment that began on `first`.
    fn in_month(&self, month: Date, first: Date) -> Vec<i64> {
        let (start, length) = (month.days(), month.month_length());
        let of_week = |d: i64| {
            self.days.iter().any(|&(n, day)| {
                let nth = (d - 1) / 7 + 1;
                let from_end = -((length - d) / 7 + 1);
                weekday(start + d - 1) == day && (n == 0 || n == nth || n == from_end)
            })
        };
        let of_month = |d: i64| {
            let both = [d, d - length - 1];
            both.iter().any(|d| self.month_days.contains(d))
        };
        let fits = |d: &i64| match (self.days.is_empty(), self.month_days.is_empty()) {
            (true, true) => *d == first.day,
            (no_days, no_dates) => (no_days || of_week(*d)) && (no_dates || of_month(*d)),
        };
        (1..=length).filter(fits).map(|d| start + d - 1).collect()
    }

    /// The days of the period `k` after the first one.
    fn period(&self, first: i64, k: i64) -> Vec<i64> {
        let begin = Date::from_days(first);
        let step = k * self.interval;
        let month_fits = |m: i64| self.months.is_empty() || self.months.contains(&m);
        let mut days = match self.every {
            Every::Day => {
                let (day, date) = (first + step, Date::from_days(first + step));
                let of_week = self.days.iter().any(|d| d.1 == weekday(day));
                let of_month = self.month_days.contains(&date.day)
                    || self
                        .month_days
                        .contains(&(date.day - date.month_length() - 1));
                let fits = (self.days.is_empty() || of_week)
                    && (self.month_days.is_empty() || of_month)
                    && month_fits(date.month);
                if fits { vec![day] } else { vec![] }
            }
            Every::Week => {
                let week = first - (weekday(first) - self.week_start).rem_euclid(7) + 7 * step;
                let fits = |d: &i64| {
                    let day = weekday(*d);
                    let chosen = self.days.iter().any(|n| n.1 == day);
                    let own = self.days.is_empty() && day == weekday(first);
                    (chosen || own) && month_fits(Date::from_days(*d).month)
                };
                (week..week + 7).filter(fits).collect()
            }
            Every::Month => {
                let month = Date::month_start(begin.year, begin.month + step);
                if month_fits(month.month) {
                    self.in_month(month, begin)
                } else {
                    vec![]
                }
            }
            Every::Year => {
                let months = if self.months.is_empty() {
                    vec![begin.month]
                } else {
                    self.months.clone()
                };
                let month = |m| Date::month_start(begin.year + step, m);
                let all = months
                    .into_iter()
                    .flat_map(|m| self.in_month(month(m), begin));
                all.collect()
            }
        };
        days.sort_unstable();
        if !self.positions.is_empty() {
            let n = days.len() as i64;
            let at = |i: i64| {
                let (i, p) = (i + 1, &self.positions);
                p.contains(&i) || p.contains(&(i - n - 1))
            };
            let chosen = (0..n).filter(|&i| at(i)).map(|i| days[i as usize]);
            days = chosen.collect();
        }
        days
    }
}

/// All beginnings up to `to`, on the clock of the zone of the appointment.
fn repeats(start: &Moment, rule: Option<&Rule>, to: Seconds, zones: &Zones) -> Vec<Seconds> {
    /// More than 50 years of days.
    const PERIODS: i64 = 20_000;
    let Some(rule) = rule else {
        return vec![start.at];
    };
    let (first, time) = (start.at.div_euclid(DAY), start.at.rem_euclid(DAY));
    let over = |at: Seconds| match &rule.until {
        None => false,
        Some(u) if u.day_only => at >= u.at + DAY,
        Some(u) if u.zone == Zone::Utc => {
            let moment = Moment {
                at,
                ..start.clone()
            };
            zones.utc(&moment).unwrap_or(at) > u.at
        }
        Some(u) => at > u.at,
    };
    let mut all = vec![];
    for k in 0..PERIODS {
        for day in rule.period(first, k) {
            let at = day * DAY + time;
            if at < start.at {
                continue;
            }
            if at >= to || over(at) || rule.count.is_some_and(|n| all.len() >= n) {
                return all;
            }
            all.push(at);
        }
        // a rule that never fits
        let month = Date::from_days(to.div_euclid(DAY)).year + 1;
        let passed = match rule.every {
            Every::Day => first + k * rule.interval,
            Every::Week => first + 7 * k * rule.interval,
            Every::Month => first + 28 * k * rule.interval,
            Every::Year => first + 365 * k * rule.interval,
        };
        if passed > Date::new(month, 1, 1).days() {
            break;
        }
    }
    all
}

/// From a day on, the clock of a zone is moved by `offset`.
#[derive(Debug)]
struct Change {
    start: Moment,
    rule: Option<Rule>,
    before: Seconds,
    offset: Seconds,
}

impl Change {
    /// The last time it happened before `at`.
    fn last(&self, at: Seconds, zones: &Zones) -> Option<Seconds> {
        let mut start = self.start.clone();
        // the zones of Outlook begin in 1601
        let year = Date::from_days(at.div_euclid(DAY)).year - 2;
        let begin = Date::from_days(start.at.div_euclid(DAY));
        let each_year = |r: &Rule| r.every == Every::Year && r.interval == 1 && r.count.is_none();
        if begin.year < year && self.rule.as_ref().is_some_and(each_year) {
            let time = start.at.rem_euclid(DAY);
            start.at = Date::new(year, begin.month, begin.day).days() * DAY + time;
        }
        let all = repeats(&start, self.rule.as_ref(), at + 1, zones);
        all.last().copied().filter(|&l| l <= at)
    }
}

/// The time zones written in the calendar.
#[derive(Debug, Default)]
struct Zones(HashMap<String, Vec<Change>>);

impl Zones {
    /// None for a moment on the clock of the user.
    fn utc(&self, m: &Moment) -> Option<Seconds> {
        match &m.zone {
            Zone::Local => None,
            Zone::Utc => Some(m.at),
            Zone::Named(name) => {
                let changes = self.0.get(name)?;
                let last = changes
                    .iter()
                    .filter_map(|c| Some((c.last(m.at, self)?, c.offset)))
                    .max();
                let first = || changes.iter().min_by_key(|c| c.start.at).map(|c| c.before);
                Some(m.at - last.map(|l| l.1).or_else(first)?)
            }
        }
    }
}

#[derive(Debug, Default)]
struct Entry {
    id: String,
    summary: String,
    location: String,
    start: Option<Moment>,
    end: Option<Moment>,
    length: Option<Seconds>,
    rule: Option<Rule>,
    /// Days taken out of the repeats.
    without: Vec<Moment>,
    /// This one stands in place of that repeat.
    replaces: Option<Moment>,
    cancelled: bool,
}

#[derive(Debug, Default)]
pub struct Calendar {
    entries: Vec<Entry>,
    zones: Zones,
}

fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => out.push(' '),
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

/// `P1DT2H30M`.
fn length(text: &str) -> Option<Seconds> {
    let mut total = 0;
    let mut number = String::new();
    for c in text.strip_prefix('P')?.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let unit = match c {
            'W' => 7 * DAY,
            'D' => DAY,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => 0,
        };
        total += number.parse().unwrap_or(0) * unit;
        number.clear();
    }
    Some(total)
}

/// `+0130`.
fn offset(text: &str) -> Option<Seconds> {
    let digits = text.trim_start_matches(['+', '-']);
    let part = |at: usize| digits.get(at..at + 2)?.parse::<i64>().ok();
    let seconds = part(0)? * 3600 + part(2)? * 60 + part(4).unwrap_or(0);
    Some(if text.starts_with('-') {
        -seconds
    } else {
        seconds
    })
}

/// The name without parameters, the parameters, the value. A colon can also be in a quoted parameter.
fn split(line: &str) -> Option<(&str, &str, &str)> {
    let mut quoted = false;
    let colon = line.find(|c: char| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    let (name, value) = (&line[..colon], &line[colon + 1..]);
    let (name, parameters) = name.split_once(';').unwrap_or((name, ""));
    Some((name, parameters, value))
}

impl Calendar {
    pub fn read(text: &str) -> Calendar {
        // long lines go on after a space
        let text = text.replace("\r\n", "\n");
        let text = text.replace("\n ", "").replace("\n\t", "");
        let mut calendar = Calendar::default();
        let mut entry = None;
        let mut zone = String::new();
        let mut change = None;
        // an alarm in an event has its own texts
        let mut inner = 0;
        for (name, parameters, value) in text.lines().filter_map(split) {
            match (name, value) {
                ("BEGIN", "VEVENT") => entry = Some(Entry::default()),
                ("END", "VEVENT") => calendar.entries.extend(entry.take()),
                ("BEGIN", "STANDARD" | "DAYLIGHT") => {
                    change = Some((None, None, 0, 0));
                }
                ("END", "STANDARD" | "DAYLIGHT") => {
                    if let Some((Some(start), rule, before, offset)) = change.take() {
                        let all = calendar.zones.0.entry(zone.clone()).or_default();
                        all.push(Change {
                            start,
                            rule,
                            before,
                            offset,
                        });
                    }
                }
                ("BEGIN", _) if entry.is_some() => inner += 1,
                ("END", _) if entry.is_some() => inner -= 1,
                ("TZID", _) if entry.is_none() => zone = value.trim_matches('"').into(),
                _ => {}
            }
            if let Some((start, rule, before, after)) = &mut change {
                match name {
                    "DTSTART" => *start = Moment::read("", value),
                    "RRULE" => *rule = Rule::read(value),
                    "TZOFFSETFROM" => *before = offset(value).unwrap_or(0),
                    "TZOFFSETTO" => *after = offset(value).unwrap_or(0),
                    _ => {}
                }
            }
            let Some(e) = entry.as_mut().filter(|_| inner == 0) else {
                continue;
            };
            match name {
                "UID" => e.id = value.into(),
                "SUMMARY" => e.summary = plain(value),
                "LOCATION" => e.location = plain(value),
                "DTSTART" => e.start = Moment::read(parameters, value),
                "DTEND" => e.end = Moment::read(parameters, value),
                "DURATION" => e.length = length(value),
                "RRULE" => e.rule = Rule::read(value),
                "EXDATE" => {
                    let days = value.split(',');
                    e.without
                        .extend(days.filter_map(|v| Moment::read(parameters, v)));
                }
                "RECURRENCE-ID" => e.replaces = Moment::read(parameters, value),
                "STATUS" => e.cancelled = value == "CANCELLED",
                _ => {}
            }
        }
        calendar
    }

    /// The appointments between two moments on the clock of the user, at most 400. `local` = from UTC to that clock.
    pub fn events(
        &self,
        from: Seconds,
        to: Seconds,
        local: impl Fn(Seconds) -> Seconds,
    ) -> Vec<Event> {
        let here = |m: &Moment| self.zones.utc(m).map_or(m.at, &local);
        let replaced = |e: &Entry| {
            let same = self.entries.iter().filter(|o| o.id == e.id);
            same.filter_map(|o| o.replaces.clone()).collect::<Vec<_>>()
        };
        let mut all = vec![];
        for e in &self.entries {
            let Some(start) = e.start.as_ref().filter(|_| !e.cancelled) else {
                continue;
            };
            let begin = here(start);
            let length = match (&e.end, e.length) {
                (Some(end), _) => here(end) - begin,
                (None, Some(length)) => length,
                _ if start.day_only => DAY,
                _ => 0,
            };
            let mut without = e.without.clone();
            if e.rule.is_some() {
                without.extend(replaced(e));
            }
            let out: Vec<_> = without.iter().map(|m| (here(m), m.day_only)).collect();
            // a day more: the clock there can be behind the one here
            for at in repeats(start, e.rule.as_ref(), to + DAY, &self.zones) {
                let start_here = here(&Moment {
                    at,
                    ..start.clone()
                });
                let end = start_here + length.max(0);
                let gone = |&(m, day_only): &(Seconds, bool)| {
                    m == start_here || (day_only && m == at - at.rem_euclid(DAY))
                };
                if start_here < to && end.max(start_here + 1) > from && !out.iter().any(gone) {
                    all.push(Event {
                        summary: e.summary.clone(),
                        location: e.location.clone(),
                        start: start_here,
                        end,
                        all_day: start.day_only,
                    });
                }
            }
        }
        all.sort_by_key(|e| e.start);
        all.truncate(400);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONES: &str = "BEGIN:VTIMEZONE\r\nTZID:Eastern\r\n\
        BEGIN:STANDARD\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\n\
        RRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11\r\nEND:STANDARD\r\n\
        BEGIN:DAYLIGHT\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\n\
        RRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n";

    fn at(month: i64, day: i64, hour: i64) -> Seconds {
        Date::new(2026, month, day).days() * DAY + hour * 3600
    }

    /// The starts in 2026 as (month, day, hour), for a user one hour after UTC.
    fn starts(events: &str) -> Vec<(i64, i64, i64)> {
        let text = format!("{ZONES}BEGIN:VEVENT\r\n{events}\r\nEND:VEVENT\r\n");
        let all = Calendar::read(&text).events(at(1, 1, 0), at(13, 1, 0), |t| t + 3600);
        let start = |e: &Event| {
            let d = Date::from_days(e.start.div_euclid(DAY));
            (d.month, d.day, e.start.rem_euclid(DAY) / 3600)
        };
        all.iter().map(start).collect()
    }

    #[test]
    fn time_zones() {
        assert_eq!(starts("DTSTART:20260105T100000Z"), [(1, 5, 11)]);
        assert_eq!(starts("DTSTART:20260105T100000"), [(1, 5, 10)]);
        assert_eq!(starts("DTSTART;VALUE=DATE:20260105"), [(1, 5, 0)]);
        // summer time there begins on March 8
        let each = "DTSTART;TZID=Eastern:20260307T100000\r\nRRULE:FREQ=DAILY;COUNT=2";
        assert_eq!(starts(each), [(3, 7, 16), (3, 8, 15)]);
        assert_eq!(
            starts("DTSTART;TZID=Eastern:20261102T100000"),
            [(11, 2, 16)]
        );
        // a zone the calendar does not describe
        assert_eq!(starts("DTSTART;TZID=Mars:20260105T100000"), [(1, 5, 10)]);
    }

    #[test]
    fn chosen_days() {
        let rule = |r: &str| {
            let all = starts(&format!("DTSTART:20260105T100000\r\nRRULE:{r}"));
            all.into_iter().map(|(m, d, _)| (m, d)).collect::<Vec<_>>()
        };
        // two times in a week, each second week
        assert_eq!(
            rule("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=4"),
            [(1, 5), (1, 7), (1, 19), (1, 21)]
        );
        assert_eq!(
            rule("FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20260301T000000Z"),
            [(1, 30), (2, 27)]
        );
        // the first working day
        let first = "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=1;COUNT=2";
        assert_eq!(rule(first), [(2, 2), (3, 2)]);
        assert_eq!(
            rule("FREQ=MONTHLY;BYMONTHDAY=31;COUNT=2"),
            [(1, 31), (3, 31)]
        );
        assert_eq!(rule("FREQ=DAILY;UNTIL=20260106"), [(1, 5), (1, 6)]);
        assert_eq!(rule("FREQ=YEARLY"), [(1, 5)]);
        // no such day: it ends
        assert_eq!(rule("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30"), []);
    }

    #[test]
    fn cancelled_and_moved_days() {
        let text = "UID:a\r\nDTSTART:20260105T100000\r\nRRULE:FREQ=DAILY;COUNT=4\r\n\
            EXDATE:20260106T100000\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a\r\n\
            RECURRENCE-ID:20260107T100000\r\nDTSTART:20260107T150000\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20260108T100000\r\nSTATUS:CANCELLED\r\n\
            DTSTART:20260108T100000";
        assert_eq!(starts(text), [(1, 5, 10), (1, 7, 15)]);
    }

    #[test]
    fn texts_and_lengths() {
        let text = "BEGIN:VEVENT\nSUMMARY;X=\"a:b\":Porada\\, d\n louhá\\nvěc\nLOCATION:Brno\n\
            DTSTART:20260105T100000\nDURATION:PT1H30M\nBEGIN:VALARM\nSUMMARY:no\nEND:VALARM\nEND:VEVENT";
        let all = Calendar::read(text).events(at(1, 1, 0), at(2, 1, 0), |t| t);
        assert_eq!(all[0].summary, "Porada, dlouhá věc");
        assert_eq!((all[0].end - all[0].start, all.len()), (5400, 1));
        assert!(Calendar::read("nonsense").entries.is_empty());
    }
}
