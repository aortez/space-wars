//! Validated Gregorian dates supplied by the host, never sampled from a clock.

use engine_common::ClockWeekStart;

const WEEKDAYS: [&str; 7] = [
    "MONDAY",
    "TUESDAY",
    "WEDNESDAY",
    "THURSDAY",
    "FRIDAY",
    "SATURDAY",
    "SUNDAY",
];
const MONTHS: [&str; 12] = [
    "JANUARY",
    "FEBRUARY",
    "MARCH",
    "APRIL",
    "MAY",
    "JUNE",
    "JULY",
    "AUGUST",
    "SEPTEMBER",
    "OCTOBER",
    "NOVEMBER",
    "DECEMBER",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockDate {
    year: u16,
    month: u8,
    day: u8,
}

impl ClockDate {
    /// Civil years 1..=9999. No timezone, timestamp, or independent weekday.
    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let days = days_in_month(year, month)?;
        (year > 0 && year <= 9999 && day > 0 && day <= days).then_some(Self { year, month, day })
    }

    pub const fn parts(self) -> [u16; 3] {
        [self.year, self.month as u16, self.day as u16]
    }

    pub const fn year(self) -> u16 {
        self.year
    }

    pub const fn month(self) -> u8 {
        self.month
    }

    pub const fn day(self) -> u8 {
        self.day
    }

    /// The day before, across months and years, or None before the first.
    pub fn previous(self) -> Option<Self> {
        if self.day > 1 {
            return Some(Self {
                day: self.day - 1,
                ..self
            });
        }
        let (year, month) = match self.month {
            1 => (self.year - 1, 12),
            month => (self.year, month - 1),
        };
        Self::new(year, month, days_in_month(year, month)?)
    }

    pub(crate) fn ordinal(self) -> i32 {
        let year = i32::from(self.year) - 1;
        let before_month = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
        let leap = is_leap_year(self.year);
        year * 365 + year / 4 - year / 100
            + year / 400
            + before_month[usize::from(self.month - 1)]
            + i32::from(self.month > 2 && leap)
            + i32::from(self.day)
            - 1
    }

    pub(crate) fn month_name(self) -> &'static str {
        MONTHS[usize::from(self.month - 1)]
    }

    pub fn label(self) -> String {
        let weekday = WEEKDAYS[(self.ordinal() % 7) as usize];
        let month = self.month_name();
        format!("{weekday} · {month} {}", self.day)
    }
}

fn days_in_month(year: u16, month: u8) -> Option<u8> {
    match month {
        4 | 6 | 9 | 11 => Some(30),
        2 if is_leap_year(year) => Some(29),
        2 => Some(28),
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        _ => None,
    }
}

fn is_leap_year(year: u16) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

/// One civil month. There are no dates from neighbouring months, even at
/// the two ends of the supported range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MonthGrid {
    pub date: ClockDate,
    pub week_start: ClockWeekStart,
    pub days: [Option<u8>; 42],
    pub today_index: u8,
}

impl MonthGrid {
    pub fn new(date: ClockDate, week_start: ClockWeekStart) -> Self {
        // Day zero was a Monday. Shift Sunday to column zero when requested.
        let first = date.ordinal() - i32::from(date.day - 1);
        let offset = ((first + i32::from(week_start == ClockWeekStart::Sunday)) % 7) as u8;
        let mut days = [None; 42];
        let length = days_in_month(date.year, date.month).expect("validated month");
        for day in 1..=length {
            days[usize::from(offset + day - 1)] = Some(day);
        }
        Self {
            date,
            week_start,
            days,
            today_index: offset + date.day - 1,
        }
    }

    /// Three-letter heading and weekend flag, in display order.
    pub fn headings(&self) -> impl Iterator<Item = (&'static str, bool)> {
        let start = match self.week_start {
            ClockWeekStart::Monday => 0,
            ClockWeekStart::Sunday => 6,
        };
        (start..start + 7).map(|i| {
            let day = i % 7;
            (&WEEKDAYS[day][..3], day >= 5)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_grid_has_one_today_and_only_this_month_across_the_gregorian_cycle() {
        // 1 January 2000 was a Saturday. Count forward independently of ordinal.
        let mut first = 5;
        let mut lengths = [false; 4];
        let mut starts = [false; 7];
        for year in 2000..2400 {
            for month in 1..=12 {
                let length = days_in_month(year, month).unwrap();
                starts[first] = true;
                lengths[usize::from(length - 28)] = true;
                for week in ClockWeekStart::ALL {
                    let offset = (first + usize::from(week == ClockWeekStart::Sunday)) % 7;
                    for day in 1..=length {
                        let date = ClockDate::new(year, month, day).unwrap();
                        let grid = MonthGrid::new(date, week);
                        assert_eq!(grid.days[usize::from(grid.today_index)], Some(day));
                        assert_eq!(usize::from(grid.today_index), offset + usize::from(day) - 1);
                        if day == 1 {
                            assert!(grid.days[..offset].iter().all(Option::is_none));
                            assert!(
                                grid.days[offset + usize::from(length)..]
                                    .iter()
                                    .all(Option::is_none)
                            );
                            assert!(grid.days.iter().copied().flatten().eq(1..=length));
                            assert_eq!(
                                grid.headings().nth(offset).unwrap().0,
                                &WEEKDAYS[first][..3]
                            );
                        }
                    }
                }
                first = (first + usize::from(length)) % 7;
            }
        }
        assert_eq!(starts, [true; 7]);
        assert_eq!(lengths, [true; 4]);
        assert_eq!(first, 5);
    }

    #[test]
    fn month_grid_includes_the_sixth_row_and_handles_extreme_years() {
        use ClockWeekStart::{Monday, Sunday};
        for (year, month, day, week, index) in [
            (1, 1, 1, Monday, 0),
            (9999, 12, 31, Sunday, 33),
            (2024, 9, 30, Monday, 35),
            (2026, 8, 31, Sunday, 36),
            (2000, 2, 29, Monday, 29),
            (2100, 2, 28, Monday, 27),
        ] {
            let grid = MonthGrid::new(ClockDate::new(year, month, day).unwrap(), week);
            assert_eq!(grid.today_index, index, "{year}-{month}-{day}");
            assert_eq!(grid.days[usize::from(index)], Some(day));
            assert!(
                grid.days[usize::from(index) + 1..]
                    .iter()
                    .all(Option::is_none)
                    || day == 1
            );
        }
    }
}
