use super::format_message_time_at;
use chrono::{Local, TimeZone};

#[test]
fn message_timestamp_shows_time_today_and_date_with_time_for_earlier_days() {
    let now = Local
        .with_ymd_and_hms(2026, 12, 4, 15, 0, 0)
        .single()
        .expect("local time")
        .timestamp_millis();
    let same_day = Local
        .with_ymd_and_hms(2026, 12, 4, 14, 37, 0)
        .single()
        .expect("local time")
        .timestamp_millis();
    let earlier = Local
        .with_ymd_and_hms(2026, 12, 3, 14, 37, 0)
        .single()
        .expect("local time")
        .timestamp_millis();

    let today_text = format_message_time_at(same_day, now);
    let earlier_text = format_message_time_at(earlier, now);
    assert!(
        today_text.contains("37"),
        "same-day timestamp should carry minute: {today_text:?}"
    );
    assert!(
        earlier_text.contains("37") && earlier_text.len() > today_text.len(),
        "earlier-day timestamp should include date alongside time: {earlier_text:?} vs {today_text:?}"
    );
}
