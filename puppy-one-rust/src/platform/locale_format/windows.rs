//! Windows regional date/time formatting via `GetDateFormatEx` + `GetTimeFormatEx`.
use super::Span;
use chrono::{Datelike, Local, TimeZone, Timelike};
use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Globalization::{DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS},
    },
    core::PCWSTR,
};

fn system_time(unix_ms: i64) -> Option<SYSTEMTIME> {
    let dt = Local.timestamp_millis_opt(unix_ms).single()?;
    Some(SYSTEMTIME {
        wYear: dt.year().try_into().ok()?,
        wMonth: dt.month().try_into().ok()?,
        wDayOfWeek: dt.weekday().num_days_from_sunday().try_into().ok()?,
        wDay: dt.day().try_into().ok()?,
        wHour: dt.hour().try_into().ok()?,
        wMinute: dt.minute().try_into().ok()?,
        wSecond: dt.second().try_into().ok()?,
        wMilliseconds: 0,
    })
}

/// The locale's short date (`DATE_SHORTDATE`).
fn short_date(st: &SYSTEMTIME) -> Option<String> {
    let mut buf = [0u16; 64];
    // SAFETY: `st` is valid and the buffer is a mutable fixed-size slice.
    let len = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            DATE_SHORTDATE,
            Some(st),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    (len > 1)
        .then(|| String::from_utf16(&buf[..(len as usize - 1)]).ok())
        .flatten()
}

/// The locale's time without seconds (`TIME_NOSECONDS`).
fn short_time(st: &SYSTEMTIME) -> Option<String> {
    let mut buf = [0u16; 64];
    // SAFETY: `st` is valid and the buffer is a mutable fixed-size slice.
    let len = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(st),
            PCWSTR::null(),
            Some(&mut buf),
        )
    };
    (len > 1)
        .then(|| String::from_utf16(&buf[..(len as usize - 1)]).ok())
        .flatten()
}

pub(super) fn format_month_day_time(unix_ms: i64) -> Option<String> {
    let st = system_time(unix_ms)?;
    Some(format!("{} {}", short_date(&st)?, short_time(&st)?))
}

/// A list row's date in the person's locale ([`super::compact_date`]): the
/// time today, otherwise the short date.
pub(super) fn format_compact(unix_ms: i64, span: Span) -> Option<String> {
    let st = system_time(unix_ms)?;
    match span {
        Span::Time => short_time(&st),
        Span::MonthDay | Span::Date => short_date(&st),
    }
}
