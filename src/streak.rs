//! Streak maths. A "day" is a local calendar date on which at least one
//! question was ticked as solved.

use chrono::{Days, NaiveDate};
use std::collections::BTreeSet;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Streak {
    /// Consecutive days ending today, or ending yesterday if nothing is solved yet today.
    pub current: u32,
    pub longest: u32,
    pub solved_today: bool,
}

pub fn compute(days: &BTreeSet<NaiveDate>, today: NaiveDate) -> Streak {
    let mut longest = 0u32;
    let mut run = 0u32;
    let mut prev: Option<NaiveDate> = None;
    for &d in days {
        run = match prev {
            Some(p) if p.checked_add_days(Days::new(1)) == Some(d) => run + 1,
            _ => 1,
        };
        longest = longest.max(run);
        prev = Some(d);
    }

    let solved_today = days.contains(&today);
    let mut cursor = if solved_today {
        Some(today)
    } else {
        today.pred_opt().filter(|y| days.contains(y))
    };
    let mut current = 0u32;
    while let Some(d) = cursor.filter(|d| days.contains(d)) {
        current += 1;
        cursor = d.pred_opt();
    }

    Streak {
        current,
        longest,
        solved_today,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }
    fn set(days: &[&str]) -> BTreeSet<NaiveDate> {
        days.iter().map(|s| d(s)).collect()
    }

    #[test]
    fn empty() {
        assert_eq!(compute(&set(&[]), d("2026-12-16")), Streak::default());
    }

    #[test]
    fn streak_including_today() {
        let s = compute(
            &set(&["2026-12-14", "2026-12-15", "2026-12-16"]),
            d("2026-12-16"),
        );
        assert_eq!(
            s,
            Streak {
                current: 3,
                longest: 3,
                solved_today: true
            }
        );
    }

    #[test]
    fn streak_still_alive_until_today_ends() {
        let s = compute(&set(&["2026-12-14", "2026-12-15"]), d("2026-12-16"));
        assert_eq!(
            s,
            Streak {
                current: 2,
                longest: 2,
                solved_today: false
            }
        );
    }

    #[test]
    fn broken_streak_keeps_longest() {
        let s = compute(
            &set(&[
                "2026-12-01",
                "2026-12-02",
                "2026-12-03",
                "2026-12-04",
                "2026-12-14",
            ]),
            d("2026-12-16"),
        );
        assert_eq!(
            s,
            Streak {
                current: 0,
                longest: 4,
                solved_today: false
            }
        );
    }

    #[test]
    fn across_month_boundary() {
        let s = compute(&set(&["2026-11-30", "2026-12-01"]), d("2026-12-01"));
        assert_eq!(s.current, 2);
    }
}
