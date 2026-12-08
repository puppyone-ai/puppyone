//! macOS regional date/time formatting via `NSDateFormatter`.
use super::Span;
use objc2_foundation::{NSDate, NSDateFormatter, NSLocale, NSString};

pub(super) fn format_month_day_time(unix_ms: i64) -> Option<String> {
    format_template(unix_ms, "MMMdjmm")
}

/// A list row's date in the person's locale ([`super::compact_date`]).
pub(super) fn format_compact(unix_ms: i64, span: Span) -> Option<String> {
    format_template(
        unix_ms,
        match span {
            Span::Time => "jmm",
            Span::MonthDay => "MMMd",
            Span::Date => "yMMMd",
        },
    )
}

/// `unix_ms` in the locale's own pattern for the ICU skeleton `template`.
fn format_template(unix_ms: i64, template: &str) -> Option<String> {
    let locale = NSLocale::currentLocale();
    let pattern = NSDateFormatter::dateFormatFromTemplate_options_locale(
        &NSString::from_str(template),
        0,
        Some(&locale),
    )?;
    let formatter = NSDateFormatter::new();
    formatter.setLocale(Some(&locale));
    formatter.setDateFormat(Some(&pattern));
    let date = NSDate::dateWithTimeIntervalSince1970(unix_ms as f64 / 1000.);
    Some(formatter.stringFromDate(&date).to_string())
}
