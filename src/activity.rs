//! Play activity over time, for the Sessions page (#52): per-day totals for the
//! heatmap, weekly streaks, and totals for a date range. No UI code.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{ToSpan, civil::Date};

use crate::sessions::Session;

/// What was logged on one day.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct DayTotal {
    pub minutes: u64,
    pub sessions: usize,
}

/// Sums sessions per day.
pub fn daily_totals<'a>(
    sessions: impl IntoIterator<Item = &'a Session>,
) -> BTreeMap<Date, DayTotal> {
    let mut days: BTreeMap<Date, DayTotal> = BTreeMap::new();
    for s in sessions {
        let day = days.entry(s.played_on).or_default();
        day.minutes += u64::from(s.minutes);
        day.sessions += 1;
    }
    days
}

/// Minutes at which a day moves up a shade: under 30m is level 1, 30m–1h is
/// 2, 1h–2h is 3, 2h or more is 4. Fixed (rather than relative to the busiest
/// day) so a shade always means the same thing.
pub const LEVEL_LIMITS: [u64; 3] = [30, 60, 120];
pub const MAX_LEVEL: u8 = 4;

/// Heatmap shade for a day: 0 (nothing logged) to [`MAX_LEVEL`].
pub fn level(minutes: u64) -> u8 {
    if minutes == 0 {
        return 0;
    }
    1 + LEVEL_LIMITS
        .iter()
        .filter(|limit| minutes >= **limit)
        .count() as u8
}

/// The Sunday on or before `date`. Weeks run Sunday to Saturday, as on GitHub.
pub fn week_start(date: Date) -> Date {
    date.saturating_sub(i64::from(date.weekday().to_sunday_zero_offset()).days())
}

/// The first and last day the heatmap shows (inclusive).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DateRange {
    pub first: Date,
    pub last: Date,
}

impl DateRange {
    /// 53 weeks ending today, starting on a Sunday.
    pub fn past_year(today: Date) -> Self {
        Self {
            first: week_start(today).saturating_sub(52.weeks()),
            last: today,
        }
    }

    /// A calendar year, cut off at today.
    pub fn year(year: i16, today: Date) -> Self {
        let first = Date::new(year, 1, 1).unwrap_or(today);
        let last = Date::new(year, 12, 31).unwrap_or(today).min(today);
        Self { first, last }
    }

    pub fn contains(&self, day: Date) -> bool {
        self.first <= day && day <= self.last
    }

    /// Number of heatmap columns (weeks) needed to show the range.
    pub fn weeks(&self) -> usize {
        let days = (week_start(self.last) - week_start(self.first)).get_days();
        usize::try_from(days / 7 + 1).unwrap_or(1)
    }
}

/// Totals over a date range.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RangeSummary {
    pub sessions: usize,
    pub minutes: u64,
    pub active_days: usize,
}

pub fn summarize_range(days: &BTreeMap<Date, DayTotal>, range: DateRange) -> RangeSummary {
    let mut summary = RangeSummary::default();
    for day in days.range(range.first..=range.last).map(|(_, d)| d) {
        summary.sessions += day.sessions;
        summary.minutes += day.minutes;
        summary.active_days += 1;
    }
    summary
}

/// Runs of consecutive weeks with at least one session.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Streaks {
    /// Weeks in a row up to now. A week with nothing logged *yet* doesn't break
    /// it: until it's over, the streak counts up to the week before.
    pub current: u32,
    pub longest: u32,
    /// True if this week already has a session (the streak is safe).
    pub this_week_done: bool,
}

pub fn weekly_streaks(days: &BTreeMap<Date, DayTotal>, today: Date) -> Streaks {
    let weeks: BTreeSet<Date> = days
        .keys()
        .filter(|d| **d <= today)
        .map(|d| week_start(*d))
        .collect();

    let mut longest = 0;
    let mut run = 0;
    let mut previous: Option<Date> = None;
    for &week in &weeks {
        run = match previous {
            Some(p) if p.saturating_add(1.week()) == week => run + 1,
            _ => 1,
        };
        longest = longest.max(run);
        previous = Some(week);
    }

    let this_week = week_start(today);
    let this_week_done = weeks.contains(&this_week);
    let mut week = if this_week_done {
        this_week
    } else {
        this_week.saturating_sub(1.week())
    };
    let mut current = 0;
    while weeks.contains(&week) {
        current += 1;
        week = week.saturating_sub(1.week());
    }
    Streaks {
        current,
        longest,
        this_week_done,
    }
}

/// Years with at least one session, newest first.
pub fn years_with_sessions(days: &BTreeMap<Date, DayTotal>) -> Vec<i16> {
    let years: BTreeSet<i16> = days.keys().map(|d| d.year()).collect();
    years.into_iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn played(day: Date, minutes: u32) -> Session {
        Session {
            minutes,
            ..Session::new(1, day)
        }
    }

    fn totals(list: &[(Date, u32)]) -> BTreeMap<Date, DayTotal> {
        let sessions: Vec<Session> = list.iter().map(|(d, m)| played(*d, *m)).collect();
        daily_totals(&sessions)
    }

    #[test]
    fn days_add_up_their_sessions() {
        let days = totals(&[
            (date(2026, 12, 2), 30),
            (date(2026, 12, 2), 45),
            (date(2026, 12, 3), 10),
        ]);
        assert_eq!(
            days[&date(2026, 12, 2)],
            DayTotal {
                minutes: 75,
                sessions: 2
            }
        );
        assert_eq!(days.len(), 2);
    }

    #[test]
    fn levels_use_fixed_limits() {
        let levels: Vec<u8> = [0, 1, 29, 30, 59, 60, 119, 120, 600]
            .into_iter()
            .map(level)
            .collect();
        assert_eq!(levels, vec![0, 1, 1, 2, 2, 3, 3, 4, 4]);
    }

    #[test]
    fn weeks_start_on_sunday() {
        // 2026-12-05 is a Saturday; 2026-11-29 the Sunday before.
        assert_eq!(week_start(date(2026, 12, 5)), date(2026, 11, 29));
        assert_eq!(week_start(date(2026, 11, 29)), date(2026, 11, 29));
        let past = DateRange::past_year(date(2026, 12, 5));
        assert_eq!(past.weeks(), 53);
        assert_eq!(past.first.weekday(), jiff::civil::Weekday::Sunday);
        let year = DateRange::year(2026, date(2026, 12, 5));
        assert_eq!(
            (year.first, year.last),
            (date(2026, 1, 1), date(2026, 12, 5))
        );
        assert!(year.contains(date(2026, 6, 1)) && !year.contains(date(2026, 12, 6)));
    }

    #[test]
    fn range_summary_counts_only_the_range() {
        let days = totals(&[
            (date(2025, 12, 31), 60),
            (date(2026, 1, 1), 30),
            (date(2026, 1, 1), 30),
            (date(2026, 3, 1), 15),
        ]);
        let summary = summarize_range(&days, DateRange::year(2026, date(2026, 12, 5)));
        assert_eq!(
            summary,
            RangeSummary {
                sessions: 3,
                minutes: 75,
                active_days: 2
            }
        );
        assert_eq!(years_with_sessions(&days), vec![2026, 2025]);
    }

    #[test]
    fn weekly_streaks_count_whole_weeks() {
        let today = date(2026, 12, 5); // Saturday; this week began Sun 2026-11-29.
        // Three weeks in a row before this one, then nothing logged this week yet.
        let days = totals(&[
            (date(2026, 11, 10), 5),
            (date(2026, 11, 16), 5),
            (date(2026, 11, 28), 5),
        ]);
        assert_eq!(
            weekly_streaks(&days, today),
            Streaks {
                current: 3,
                longest: 3,
                this_week_done: false
            }
        );

        // Logging this week extends it.
        let days = totals(&[
            (date(2026, 11, 10), 5),
            (date(2026, 11, 16), 5),
            (date(2026, 11, 28), 5),
            (date(2026, 12, 1), 5),
        ]);
        assert_eq!(
            weekly_streaks(&days, today),
            Streaks {
                current: 4,
                longest: 4,
                this_week_done: true
            }
        );

        // A missed full week breaks it; the older run is still the longest.
        let days = totals(&[
            (date(2026, 10, 1), 5),
            (date(2026, 10, 8), 5),
            (date(2026, 12, 1), 5),
        ]);
        assert_eq!(
            weekly_streaks(&days, today),
            Streaks {
                current: 1,
                longest: 2,
                this_week_done: true
            }
        );

        assert_eq!(weekly_streaks(&BTreeMap::new(), today), Streaks::default());
    }
}
