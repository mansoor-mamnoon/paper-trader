//! Regular US equity sessions. Includes the 2025 national day of mourning.
use Weekday::{Fri, Mon, Sat, Sun, Thu};
use chrono::{Datelike, Days, NaiveDate, Weekday};

fn observed(d: NaiveDate, month: u32, day: u32) -> bool {
    let holiday = NaiveDate::from_ymd_opt(d.year(), month, day).unwrap();
    match holiday.weekday() {
        Sat => d == holiday.pred_opt().unwrap(),
        Sun => d == holiday.succ_opt().unwrap(),
        _ => d == holiday,
    }
}

// Gregorian computus, Meeus/Jones/Butcher.
#[allow(clippy::many_single_char_names)]
fn good_friday(year: i32) -> NaiveDate {
    let (a, b, c) = (year % 19, year / 100, year % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let x = h + l - 7 * ((a + 11 * h + 22 * l) / 451) + 114;
    NaiveDate::from_ymd_opt(year, (x / 31) as u32, (x % 31 + 1) as u32).unwrap() - Days::new(2)
}

pub fn trading(d: NaiveDate) -> bool {
    let md = (d.month(), d.day(), d.weekday());
    !matches!(
        md,
        (_, _, Sat | Sun)
            | (1, 1, _)
            | (1, 2, Mon)
            | (1 | 2, 15..=21, Mon)
            | (5, 25..=31, Mon)
            | (9, 1..=7, Mon)
            | (11, 22..=28, Thu)
    ) && !((d.year() >= 2022 && observed(d, 6, 19))
        || observed(d, 7, 4)
        || observed(d, 12, 25)
        || d == good_friday(d.year())
        || (d.year() == 2025 && md == (1, 9, Thu)))
}

pub fn close_hour(d: NaiveDate) -> u32 {
    if matches!(
        (d.month(), d.day(), d.weekday()),
        (7, 3, _) | (11, 23..=29, Fri) | (12, 24, _)
    ) {
        13
    } else {
        16
    }
}

pub fn next(mut d: NaiveDate) -> NaiveDate {
    loop {
        d = d.succ_opt().unwrap();
        if trading(d) {
            return d;
        }
    }
}

pub fn settlement(d: NaiveDate) -> NaiveDate {
    let mut t = next(d);
    while matches!((t.month(), t.day(), t.weekday()), (10, 8..=14, Mon)) || observed(t, 11, 11) {
        t = next(t);
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exchange_and_settlement_calendars() {
        let d = |m, n| NaiveDate::from_ymd_opt(2026, m, n).unwrap();
        assert_eq!(next(d(11, 25)), d(11, 27));
        assert_eq!(close_hour(d(11, 27)), 13);
        assert_eq!(settlement(d(11, 10)), d(11, 12));
        assert_eq!(next(d(11, 10)), d(11, 11));
        assert_eq!(next(d(4, 2)), d(4, 6));
        assert_eq!(next(d(7, 2)), d(7, 6));
        assert_eq!(next(d(12, 11)), d(12, 14));
        assert_eq!(close_hour(d(12, 24)), 13);
        assert!(!(25..=27).any(|day| trading(d(12, day))));
        assert_eq!(next(d(12, 24)), d(12, 28));
        assert_eq!(close_hour(d(12, 28)), 16);
    }
}
