//! Calendar dates, kept as a count of days since 1970-01-01, so one taken
//! from another gives the days between them.

/// 0001-01-01, the first date that can be written with a four-digit year.
pub const FIRST: i64 = days_from_civil(1, 1, 1);
/// 9999-12-31.
pub const LAST: i64 = days_from_civil(9999, 12, 31);

/// Reads a date written as `2026-10-01`, if there is such a day.
pub fn parse(s: &str) -> Option<i64> {
    let field = |from: usize, to: usize| -> Option<i64> {
        let digits = s.get(from..to)?;
        if digits.bytes().all(|c| c.is_ascii_digit()) {
            digits.parse().ok()
        } else {
            None
        }
    };
    if s.len() != 10 || s.get(4..5) != Some("-") || s.get(7..8) != Some("-") {
        return None;
    }
    let (year, month, day) = (field(0, 4)?, field(5, 7)?, field(8, 10)?);
    let real =
        year >= 1 && (1..=12).contains(&month) && (1..=days_in_month(year, month)).contains(&day);
    real.then(|| days_from_civil(year, month, day))
}

pub fn format(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

fn days_in_month(year: i64, month: i64) -> i64 {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// The two conversions below are Howard Hinnant's, which count in 400-year
// cycles of the Gregorian calendar with years starting in March, so the leap
// day comes last.

const fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = (if year >= 0 { year } else { year - 399 }) / 400;
    let year_of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = (if days >= 0 { days } else { days - 146_096 }) / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dates() {
        assert_eq!(parse("1970-01-01"), Some(0));
        assert_eq!(parse("1970-01-02"), Some(1));
        assert_eq!(parse("1969-12-31"), Some(-1));
        assert_eq!(parse("2000-03-01"), Some(11_017));
        let due = parse("2026-10-01").unwrap();
        assert_eq!(parse("2026-10-08").unwrap() - due, 7);
        assert_eq!(due - parse("2026-09-01").unwrap(), 30);
        assert_eq!(parse("2027-10-01").unwrap() - due, 365);
        assert_eq!(
            parse("2028-10-01").unwrap() - parse("2027-10-01").unwrap(),
            366
        );
    }

    #[test]
    fn only_real_days_are_dates() {
        assert!(parse("2024-02-29").is_some());
        assert!(parse("2000-02-29").is_some());
        for s in [
            "2026-02-29",
            "1900-02-29",
            "2026-04-31",
            "2026-13-01",
            "2026-00-10",
            "2026-01-00",
            "0000-01-01",
            "2026-1-01",
            "2026-01-1",
            "26-01-01",
            "2026/01/01",
            "2026-01-01x",
            "+026-01-01",
            "2026-£1-01",
            "",
        ] {
            assert_eq!(parse(s), None, "{s}");
        }
    }

    #[test]
    fn every_day_reads_back_as_itself() {
        // The calendar repeats every 400 years, so one cycle and the two
        // ends cover every case.
        let cycle = days_from_civil(1600, 1, 1)..days_from_civil(2000, 1, 1);
        for days in cycle.chain(FIRST..FIRST + 800).chain(LAST - 800..=LAST) {
            let written = format(days);
            assert_eq!(parse(&written), Some(days), "{written}");
        }
        assert_eq!(format(FIRST), "0001-01-01");
        assert_eq!(format(LAST), "9999-12-31");
    }
}
