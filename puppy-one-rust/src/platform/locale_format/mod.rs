//! Regional date/time formatting matching the operating system's locale settings:
//! macOS uses `NSDateFormatter`, Windows uses `GetDateFormatEx` / `GetTimeFormatEx`,
//! and Linux/fallback uses local `chrono` short form.

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod imp;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod imp;

/// `{ month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }`
/// in local time ("Jan 15, 3:55 PM", "1月15日 15:55").
pub fn month_day_time(unix_ms: i64) -> String {
    // The pixel lab compares against references rendered in en-US.
    if std::env::var_os("PUPPYONE_LAB").is_some() {
        return fallback(unix_ms);
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if let Some(text) = imp::format_month_day_time(unix_ms) {
        return text;
    }
    fallback(unix_ms)
}

/// How much of a date a list row needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Span {
    /// Today: the time alone.
    Time,
    /// This year: month and day.
    MonthDay,
    /// Earlier years: the date with its year.
    Date,
}

/// A list row's date, as short as it can be in local time: the time for
/// today, the month and day this year, else the date with its year
/// ("5:06 AM", "Nov 29", "Nov 29, 2025"; "05:06", "11月29日").
pub fn compact_date(unix_ms: i64) -> String {
    compact_date_at(unix_ms, chrono::Local::now().timestamp_millis())
}

/// [`compact_date`] against a given `now_ms` instead of the clock.
pub fn compact_date_at(unix_ms: i64, now_ms: i64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let (Some(time), Some(now)) = (
        Local.timestamp_millis_opt(unix_ms).single(),
        Local.timestamp_millis_opt(now_ms).single(),
    ) else {
        return String::new();
    };
    let span = if time.date_naive() == now.date_naive() {
        Span::Time
    } else if time.year() == now.year() {
        Span::MonthDay
    } else {
        Span::Date
    };
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if std::env::var_os("PUPPYONE_LAB").is_none()
        && let Some(text) = imp::format_compact(unix_ms, span)
    {
        return text;
    }
    fallback_compact(time, span)
}

/// en-US compact form.
fn fallback_compact(time: chrono::DateTime<chrono::Local>, span: Span) -> String {
    use chrono::{Datelike, Timelike};
    let month = MONTHS[time.month0() as usize];
    match span {
        Span::Time => {
            let hour = match time.hour() % 12 {
                0 => 12,
                h => h,
            };
            let half = if time.hour() < 12 { "AM" } else { "PM" };
            format!("{hour}:{:02} {half}", time.minute())
        }
        Span::MonthDay => format!("{month} {}", time.day()),
        Span::Date => format!("{month} {}, {}", time.day(), time.year()),
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// en-US short form in local time.
fn fallback(unix_ms: i64) -> String {
    use chrono::{Datelike, Local, TimeZone, Timelike};
    let Some(time) = Local.timestamp_millis_opt(unix_ms).single() else {
        return String::new();
    };
    let hour = match time.hour() % 12 {
        0 => 12,
        h => h,
    };
    format!(
        "{} {}, {}:{:02} {}",
        MONTHS[time.month0() as usize],
        time.day(),
        hour,
        time.minute(),
        if time.hour() < 12 { "AM" } else { "PM" }
    )
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn list_dates_say_only_what_the_row_needs() {
        use chrono::{Local, TimeZone};
        let at = |y, mo, d, h, mi| {
            Local
                .with_ymd_and_hms(y, mo, d, h, mi, 0)
                .single()
                .unwrap()
                .timestamp_millis()
        };
        let now = at(2026, 11, 30, 18, 0);
        let today = compact_date_at(at(2026, 11, 30, 5, 6), now);
        let this_year = compact_date_at(at(2026, 11, 29, 5, 6), now);
        let last_year = compact_date_at(at(2025, 11, 29, 5, 6), now);
        assert!(today.contains('5') && today.contains("06"), "{today}");
        assert!(!today.contains("29") && !today.contains("2026"), "{today}");
        assert!(
            this_year.contains("29") && !this_year.contains(':'),
            "{this_year}"
        );
        assert!(!this_year.contains("2026"), "{this_year}");
        assert!(
            last_year.contains("2025") && !last_year.contains(':'),
            "{last_year}"
        );
        assert_eq!(
            fallback_compact(
                Local.timestamp_millis_opt(at(2026, 11, 30, 5, 6)).unwrap(),
                Span::Time
            ),
            "5:06 AM"
        );
        assert_eq!(
            fallback_compact(
                Local.timestamp_millis_opt(at(2026, 11, 29, 5, 6)).unwrap(),
                Span::MonthDay
            ),
            "Nov 29"
        );
    }

    #[test]
    fn dates_render_in_a_regional_short_form() {
        let text = month_day_time(1_700_000_000_000);
        assert!(!text.is_empty());
        assert!(text.chars().any(|c| c.is_ascii_digit()), "{text}");
        assert!(fallback(1_700_000_000_000).contains(':'));
    }
}
