//! `planPricing.ts`' wording and `CloudPlans.tsx`' small decisions: money,
//! storage and hours as the product writes them, the plan's status, and what
//! confirming a quote will do.
use crate::localization::{Arg, format_currency, format_decimal, month_day, t, tf};
use crate::workspace::cloud::{billing::Quote, pricing::PlanHolding};

const BYTES_PER_MB: f64 = 1_000_000.;
const BYTES_PER_GB: f64 = 1_000_000_000.;

/// `formatMoney`: "Free" for nothing, "Custom" while unknown.
pub fn money(cents: Option<i64>, currency: &str) -> String {
    match cents {
        None => t("settings.plan.custom").to_owned(),
        Some(0) => t("settings.plan.freePrice").to_owned(),
        Some(cents) => currency_amount(cents, currency),
    }
}
/// `formatCurrency`: a price as currency, $0 included.
pub fn currency_amount(cents: i64, currency: &str) -> String {
    format_currency(
        cents as f64 / 100.,
        currency,
        if cents % 100 == 0 { 0 } else { 2 },
    )
}
/// `formatStorage`: MB below one gigabyte, so a few saved files never read
/// as "0 GB", and GB with at most one decimal from there.
pub fn storage(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes < BYTES_PER_GB {
        return tf(
            "settings.plan.amountMb",
            &[(
                "amount",
                format_decimal((bytes / BYTES_PER_MB).round(), 0).into(),
            )],
        );
    }
    tf(
        "settings.plan.amountGb",
        &[(
            "amount",
            format_decimal(((bytes / BYTES_PER_GB) * 10.).round() / 10., 1).into(),
        )],
    )
}
/// `formatHours`: one decimal below ten hours, none from there.
pub fn hours(value: f64) -> String {
    format_decimal(value, if value < 10. { 1 } else { 0 })
}
/// `formatDate(…, {month: "short", day: "numeric"})` of an ISO timestamp,
/// in local time.
pub fn short_date(iso: &str) -> String {
    use chrono::{Datelike, Local};
    chrono::DateTime::parse_from_rfc3339(iso)
        .map(|at| {
            let local = at.with_timezone(&Local);
            month_day(None, local.month(), local.day())
        })
        .unwrap_or_default()
}

/// `PlanStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Free,
    Active,
    Ending,
    Attention,
    Updating,
}
impl Status {
    pub fn key(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Active => "active",
            Self::Ending => "ending",
            Self::Attention => "attention",
            Self::Updating => "updating",
        }
    }
}
/// `planStatus`.
pub fn status(holding: &PlanHolding) -> Status {
    if !holding.subscribed {
        return Status::Free;
    }
    match holding.status.as_deref() {
        Some("past_due" | "disputed") => Status::Attention,
        _ if holding.cancel_at_period_end => Status::Ending,
        Some("cancel_scheduled") => Status::Ending,
        Some("change_pending") => Status::Updating,
        _ => Status::Active,
    }
}

/// `planKey`: the plan a catalog id is sold as.
pub fn plan_key(plan_id: &str) -> &'static str {
    match plan_id {
        "personal" | "plus" | "team_v2" => "team",
        "free" => "free",
        _ => "enterprise",
    }
}

/// `describeScheduledChange`.
pub fn scheduled_change(holding: &PlanHolding) -> String {
    let Some(scheduled) = &holding.scheduled else {
        return String::new();
    };
    let date = short_date(&scheduled.effective_at);
    if scheduled.plan_id == holding.plan_id {
        return tf(
            "settings.plan.scheduledSeats",
            &[
                ("count", Arg::Number(scheduled.seats as i64)),
                ("date", date.into()),
            ],
        );
    }
    tf(
        "settings.plan.scheduledPlan",
        &[
            (
                "plan",
                t(&format!("settings.plan.name.{}", scheduled.plan_id)).into(),
            ),
            ("date", date.into()),
        ],
    )
}

/// `describeQuoteTiming`: what confirming a quote will do, in words: pay
/// now, wait for renewal, or withdraw a scheduled change by keeping what is
/// held.
#[derive(Clone, Debug, PartialEq)]
pub struct QuoteTiming {
    pub confirm: &'static str,
    pub note: String,
    pub opens_browser: bool,
}
pub fn quote_timing(quote: Option<&Quote>, holding: &PlanHolding) -> QuoteTiming {
    let keeps = quote.is_some_and(|q| {
        holding.scheduled.is_some()
            && plan_key(&q.target_plan_id) == holding.plan_id
            && q.target_seats == holding.seats
    });
    if keeps {
        return QuoteTiming {
            confirm: "settings.plan.keepCurrent",
            note: t("settings.plan.quoteKeep").to_owned(),
            opens_browser: false,
        };
    }
    if let (Some(q), Some(renews)) = (quote, holding.renews_at.as_deref())
        && q.effective.as_deref() == Some("next_period")
    {
        return QuoteTiming {
            confirm: "settings.plan.confirmSchedule",
            note: tf(
                "settings.plan.quoteNextPeriod",
                &[("date", short_date(renews).into())],
            ),
            opens_browser: false,
        };
    }
    // Only a new subscription is paid in the browser; a change to one held
    // applies to it, charged to the card it already uses.
    if quote.is_some_and(|q| q.application_mode != "checkout") {
        return QuoteTiming {
            confirm: "settings.plan.confirm",
            note: t("native.plan.chargedNow").to_owned(),
            opens_browser: false,
        };
    }
    QuoteTiming {
        confirm: "settings.plan.confirmAndPay",
        note: t("settings.plan.quoteNote").to_owned(),
        opens_browser: true,
    }
}

/// `percentOf`.
pub fn percent_of(used: Option<f64>, total: Option<f64>) -> Option<f64> {
    match (used, total) {
        (Some(used), Some(total)) if total > 0. => Some((used / total * 100.).clamp(0., 100.)),
        _ => None,
    }
}
/// A meter is forty cells, 2.5% each.
pub const CELLS: usize = 40;
/// How many cells are used and how many are held by agents still running
/// (`percent`s of the allowance); any reading above zero lights at least
/// one, and the two never pass the end together.
pub fn cells(used: Option<f64>, running: Option<f64>) -> (usize, usize) {
    let count = |percent: Option<f64>| match percent.map(|p| p.clamp(0., 100.)) {
        None => 0,
        Some(0.) => 0,
        Some(p) => ((p / 100. * CELLS as f64).round() as usize).max(1),
    };
    let used = count(used);
    (used, count(running).min(CELLS - used))
}
/// How full a meter reads: its used cells turn warning from 80% and danger
/// once nothing is left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Calm,
    Near,
    Full,
}
pub fn fill(percent: Option<f64>) -> Fill {
    match percent {
        Some(p) if p >= 100. => Fill::Full,
        Some(p) if p >= 80. => Fill::Near,
        _ => Fill::Calm,
    }
}
/// A percentage as a meter prints it.
pub fn percent(value: f64) -> String {
    format!("{}%", value.round() as i64)
}
/// History kept: days, whole years, or no limit.
pub fn history(days: Option<u64>) -> String {
    match days {
        None => t("settings.plan.spec.unlimited").to_owned(),
        Some(days) if days >= 365 && days % 365 == 0 => tf(
            "settings.plan.spec.years",
            &[("count", Arg::Number((days / 365) as i64))],
        ),
        Some(days) => tf(
            "settings.plan.spec.days",
            &[("count", Arg::Number(days as i64))],
        ),
    }
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/settings/unit/po_app/settings/main/plan/format.rs"]
mod unit_tests;
