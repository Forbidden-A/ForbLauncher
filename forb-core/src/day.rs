//! When something was, in the words of a calendar.

use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, NaiveDate};

/// The day of something that already happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Day {
    Today,
    Yesterday,
    /// In the last seven days, from 0 for Monday to 6.
    Weekday(usize),
    LastWeek,
    Date {
        day: u32,
        /// From 0 for January to 11.
        month: usize,
        /// `None` for this year.
        year: Option<i32>,
    },
}

impl Day {
    /// The day of `time`, seen from today.
    pub fn of(time: SystemTime) -> Self {
        let day = DateTime::<Local>::from(time).date_naive();
        Self::between(day, Local::now().date_naive())
    }

    /// The date itself, even for one that has a shorter name.
    pub fn date(day: NaiveDate) -> Self {
        Self::date_seen_from(day, Local::now().date_naive())
    }

    /// The date itself, always with its year.
    pub fn full_date(time: SystemTime) -> Self {
        let day = DateTime::<Local>::from(time).date_naive();
        Self::Date {
            day: day.day(),
            month: day.month0() as usize,
            year: Some(day.year()),
        }
    }

    /// A date, with its year only if that's not this one.
    fn date_seen_from(day: NaiveDate, today: NaiveDate) -> Self {
        Self::Date {
            day: day.day(),
            month: day.month0() as usize,
            year: (day.year() != today.year()).then_some(day.year()),
        }
    }

    /// The day `day` seen from `today`, where the future counts as today.
    fn between(day: NaiveDate, today: NaiveDate) -> Self {
        match (today - day).num_days() {
            ..=0 => Self::Today,
            1 => Self::Yesterday,
            2..=6 => Self::Weekday(day.weekday().num_days_from_monday() as usize),
            7..=13 => Self::LastWeek,
            _ => Self::date_seen_from(day, today),
        }
    }
}

#[cfg(test)]
mod test_day {
    use chrono::NaiveDate;

    use std::time::UNIX_EPOCH;

    use super::Day;

    #[test]
    fn names_days() {
        let date = |year, month, day| NaiveDate::from_ymd_opt(year, month, day).unwrap();
        // A Sunday.
        let today = date(2026, 12, 27);
        let far = |year| Day::Date {
            day: 10,
            month: 11,
            year,
        };
        for (day, expected) in [
            (date(2026, 12, 28), Day::Today),
            (today, Day::Today),
            (date(2026, 12, 26), Day::Yesterday),
            (date(2026, 12, 24), Day::Weekday(3)),
            (date(2026, 12, 20), Day::LastWeek),
            (date(2026, 12, 10), far(None)),
            (date(2025, 12, 10), far(Some(2025))),
        ] {
            assert_eq!(Day::between(day, today), expected, "{day}");
        }
    }

    #[test]
    fn a_full_date_has_its_year() {
        let date = Day::full_date(UNIX_EPOCH + std::time::Duration::from_secs(1_763_812_800));
        let expected = Day::Date {
            day: 22,
            month: 10,
            year: Some(2025),
        };
        assert_eq!(date, expected);
    }
}
