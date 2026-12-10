//! Cron expressions for the sync schedule: the five fields of crontab(5), read in the server's
//! local time.

use std::str::FromStr;

use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDateTime, TimeZone, Timelike};

use crate::ports::Error;

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
/// How far ahead a run is looked for; an expression with none in this span never runs.
const HORIZON_DAYS: i64 = 5 * 366;

/// A parsed expression: minute, hour, day of month, month and day of week. Each field is a set
/// of values; `*`, lists, ranges, steps and English month and day names work, as do the
/// `@hourly` to `@yearly` shorthands. As in cron, a day matches either day field when both
/// are restricted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cron {
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    weekdays: u64,
    any_day: bool,
    any_weekday: bool,
}

impl FromStr for Cron {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let text = match text.trim().to_ascii_lowercase().as_str() {
            "@yearly" | "@annually" => "0 0 1 1 *".to_owned(),
            "@monthly" => "0 0 1 * *".to_owned(),
            "@weekly" => "0 0 * * 0".to_owned(),
            "@daily" | "@midnight" => "0 0 * * *".to_owned(),
            "@hourly" => "0 * * * *".to_owned(),
            other => other.to_owned(),
        };
        let fields: Vec<&str> = text.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = fields[..] else {
            return Err(Error::Invalid);
        };
        let weekdays = field(weekday, 0, 7, &WEEKDAYS).ok_or(Error::Invalid)?;
        Ok(Self {
            minutes: field(minute, 0, 59, &[]).ok_or(Error::Invalid)?,
            hours: field(hour, 0, 23, &[]).ok_or(Error::Invalid)?,
            days: field(day, 1, 31, &[]).ok_or(Error::Invalid)?,
            months: field(month, 1, 12, &MONTHS).ok_or(Error::Invalid)?,
            // Both 0 and 7 are Sunday.
            weekdays: (weekdays | weekdays >> 7) & 0x7f,
            any_day: day.starts_with('*'),
            any_weekday: weekday.starts_with('*'),
        })
    }
}

impl Cron {
    /// The first minute after `after` that the expression names. A time that a clock change
    /// skips does not run; one it repeats runs once.
    pub fn next_after<Tz: TimeZone>(&self, after: &DateTime<Tz>) -> Option<DateTime<Tz>> {
        let zone = after.timezone();
        let mut time =
            after.naive_local().with_second(0)?.with_nanosecond(0)? + Duration::minutes(1);
        let limit = time + Duration::days(HORIZON_DAYS);
        while time < limit {
            let date = time.date();
            if !has(self.months, date.month()) {
                let (year, month) = if date.month() == 12 {
                    (date.year() + 1, 1)
                } else {
                    (date.year(), date.month() + 1)
                };
                time = start_of(chrono::NaiveDate::from_ymd_opt(year, month, 1)?);
            } else if !self.day(date) {
                time = start_of(date.succ_opt()?);
            } else if !has(self.hours, time.hour()) {
                time = time.with_minute(0)? + Duration::hours(1);
            } else if !has(self.minutes, time.minute()) {
                time += Duration::minutes(1);
            } else {
                match zone.from_local_datetime(&time) {
                    LocalResult::Single(found) | LocalResult::Ambiguous(found, _) => {
                        return Some(found);
                    }
                    LocalResult::None => time += Duration::minutes(1),
                }
            }
        }
        None
    }

    fn day(&self, date: chrono::NaiveDate) -> bool {
        let day = has(self.days, date.day());
        let weekday = has(self.weekdays, date.weekday().num_days_from_sunday());
        if self.any_day || self.any_weekday {
            day && weekday
        } else {
            day || weekday
        }
    }
}

fn start_of(date: chrono::NaiveDate) -> NaiveDateTime {
    date.and_time(chrono::NaiveTime::MIN)
}

fn has(set: u64, value: u32) -> bool {
    set >> value & 1 == 1
}

/// The values one field names, as bits, or `None` when it names one outside `low..=high`.
fn field(text: &str, low: u32, high: u32, names: &[&str]) -> Option<u64> {
    let mut set = 0;
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, step.parse::<usize>().ok().filter(|step| *step > 0)?),
            None => (part, 1),
        };
        let (start, end) = if range == "*" {
            (low, high)
        } else if let Some((start, end)) = range.split_once('-') {
            (value(start, low, names)?, value(end, low, names)?)
        } else {
            let start = value(range, low, names)?;
            // `5/15` runs from 5 to the end of the field.
            (start, if step > 1 { high } else { start })
        };
        if start < low || end > high || start > end {
            return None;
        }
        set |= (start..=end)
            .step_by(step)
            .fold(0, |set, value| set | 1 << value);
    }
    Some(set)
}

fn value(text: &str, low: u32, names: &[&str]) -> Option<u32> {
    text.parse().ok().or_else(|| {
        let index = names.iter().position(|name| *name == text)?;
        Some(low + u32::try_from(index).ok()?)
    })
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, TimeZone, Utc};

    use super::Cron;

    fn next(expression: &str, after: &str) -> String {
        let cron: Cron = expression.parse().unwrap();
        let after = chrono::DateTime::parse_from_rfc3339(after)
            .unwrap()
            .with_timezone(&Utc);
        cron.next_after(&after).unwrap().to_rfc3339()
    }

    #[test]
    fn finds_the_next_minute_an_expression_names() {
        assert_eq!(
            next("*/15 * * * *", "2026-03-01T10:07:30Z"),
            "2026-03-01T10:15:00+00:00"
        );
        assert_eq!(
            next("0 3 * * *", "2026-03-01T03:00:00Z"),
            "2026-03-02T03:00:00+00:00"
        );
        assert_eq!(
            next("30 2 * * mon-fri", "2026-03-06T23:00:00Z"),
            "2026-03-09T02:30:00+00:00"
        );
        assert_eq!(
            next("0 0 1 jan,jul *", "2026-03-01T00:00:00Z"),
            "2026-07-01T00:00:00+00:00"
        );
        assert_eq!(
            next("@weekly", "2026-03-04T12:00:00Z"),
            "2026-03-08T00:00:00+00:00"
        );
        assert_eq!(
            next("0 12 * * 7", "2026-03-04T12:00:00Z"),
            "2026-03-08T12:00:00+00:00"
        );
        assert_eq!(
            next("5/20 8 * * *", "2026-03-04T08:30:00Z"),
            "2026-03-04T08:45:00+00:00"
        );
        assert_eq!(
            next("0 0 29 2 *", "2026-03-01T00:00:00Z"),
            "2028-02-29T00:00:00+00:00"
        );
    }

    #[test]
    fn a_day_matches_either_day_field_when_both_are_set() {
        // The 13th or any Friday, whichever comes first.
        assert_eq!(
            next("0 9 13 * fri", "2026-03-01T00:00:00Z"),
            "2026-03-06T09:00:00+00:00"
        );
        assert_eq!(
            next("0 9 13 * fri", "2026-03-10T00:00:00Z"),
            "2026-03-13T09:00:00+00:00"
        );
        // With one of them `*`, only the other counts.
        assert_eq!(
            next("0 9 */2 * fri", "2026-03-01T00:00:00Z"),
            "2026-03-13T09:00:00+00:00"
        );
    }

    #[test]
    fn keeps_the_time_zone_it_is_given() {
        let cron: Cron = "0 6 * * *".parse().unwrap();
        let zone = FixedOffset::east_opt(3600).unwrap();
        let after = zone.with_ymd_and_hms(2026, 3, 1, 7, 0, 0).unwrap();
        assert_eq!(
            cron.next_after(&after).unwrap().to_rfc3339(),
            "2026-03-02T06:00:00+01:00"
        );
    }

    #[test]
    fn refuses_what_cron_would_not_read_or_never_runs() {
        for bad in [
            "",
            "* * * *",
            "* * * * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * * 13 *",
            "* * * * 8",
            "*/0 * * * *",
            "5-1 * * * *",
            "* * * foo *",
            "@often",
        ] {
            assert!(bad.parse::<Cron>().is_err(), "{bad:?}");
        }
        let never: Cron = "0 0 30 feb *".parse().unwrap();
        assert!(never.next_after(&Utc::now()).is_none());
    }
}
