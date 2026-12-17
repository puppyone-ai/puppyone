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
