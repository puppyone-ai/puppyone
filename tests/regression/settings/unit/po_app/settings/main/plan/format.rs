use super::*;
use crate::workspace::cloud::pricing::Scheduled;
use core::prelude::v1::test;
use std::collections::BTreeMap;

fn holding(plan: &str, seats: u64, scheduled: Option<Scheduled>) -> PlanHolding {
    PlanHolding {
        subscribed: true,
        plan_id: plan.into(),
        seats,
        monthly_cents: Some(2000 * seats as i64),
        currency: "USD".into(),
        status: Some("active".into()),
        renews_at: Some("2026-12-08T12:00:00Z".into()),
        cancel_at_period_end: false,
        add_ons: BTreeMap::new(),
        scheduled,
    }
}
fn quote(plan: &str, seats: u64, effective: Option<&str>) -> Quote {
    quote_as(plan, seats, effective, "plan_change")
}
fn quote_as(plan: &str, seats: u64, effective: Option<&str>, mode: &str) -> Quote {
    serde_json::from_value(serde_json::json!({"quote_id": "q", "org_id": "o",
            "target_plan_id": plan, "target_seats": seats, "application_mode": mode,
            "effective": effective, "expires_at": "2026-12-01T00:00:00Z"}))
    .unwrap()
}

/// `planSubscription.test.tsx`: "never reads a few saved files as zero
/// gigabytes".
#[test]
fn storage_reads_in_mb_below_a_gigabyte() {
    crate::localization::set_current("en");
    assert_eq!(storage(0), "0 MB");
    assert_eq!(storage(10_000_000_000), "10 GB");
    assert_eq!(storage(3_240_000_000), "3.2 GB");
    assert_eq!(money(Some(0), "USD"), "Free");
    assert_eq!(money(None, "USD"), "Custom");
    assert_eq!(money(Some(2000), "USD"), "$20");
    assert_eq!(currency_amount(0, "USD"), "$0");
    assert_eq!(hours(12.5), "13");
    assert_eq!(hours(2.5), "2.5");
}

/// "tells a downgrade apart from a payment before it is confirmed",
/// "says what changes at renewal and offers to keep the current plan";
/// only a new subscription is paid in the browser.
#[test]
fn a_quote_says_whether_it_pays_now_waits_or_keeps() {
    crate::localization::set_current("en");
    let held = holding("team", 3, None);
    let later = quote_timing(Some(&quote("team_v2", 2, Some("next_period"))), &held);
    assert_eq!(later.confirm, "settings.plan.confirmSchedule");
    assert!(!later.opens_browser);
    assert!(later.note.starts_with("Takes effect on Dec 8"));
    assert!(later.note.contains("nothing is refunded"));
    let now = quote_timing(Some(&quote("team_v2", 4, Some("now"))), &held);
    assert!(!now.opens_browser && now.confirm == "settings.plan.confirm");
    assert!(now.note.starts_with("Starts now."));
    let people = quote_timing(
        Some(&quote_as("team_v2", 5, Some("now"), "seat_change")),
        &held,
    );
    assert!(!people.opens_browser && people.confirm == "settings.plan.confirm");
    let free = holding("free", 1, None);
    let new = quote_timing(
        Some(&quote_as("team_v2", 3, Some("now"), "checkout")),
        &free,
    );
    assert!(new.opens_browser && new.confirm == "settings.plan.confirmAndPay");
    let scheduled = holding(
        "team",
        3,
        Some(Scheduled {
            plan_id: "team".into(),
            seats: 2,
            effective_at: "2026-12-08T12:00:00Z".into(),
        }),
    );
    assert_eq!(
        quote_timing(Some(&quote("team_v2", 3, Some("now"))), &scheduled).confirm,
        "settings.plan.keepCurrent"
    );
    assert_eq!(scheduled_change(&scheduled), "2 people from Dec 8");
}

#[test]
fn the_status_pill_and_the_rail_follow_the_holding_and_reading() {
    let mut held = holding("team", 1, None);
    assert_eq!(status(&held), Status::Active);
    held.status = Some("past_due".into());
    assert_eq!(status(&held), Status::Attention);
    held.status = Some("active".into());
    held.cancel_at_period_end = true;
    assert_eq!(status(&held), Status::Ending);
    held.cancel_at_period_end = false;
    held.status = Some("change_pending".into());
    assert_eq!(status(&held), Status::Updating);
    held.subscribed = false;
    assert_eq!(status(&held), Status::Free);
    // Every cell stays; any reading above zero lights one, and what
    // agents still hold follows what is used without passing the end.
    assert_eq!(cells(None, None), (0, 0));
    assert_eq!(cells(Some(0.), Some(0.)), (0, 0));
    assert_eq!(cells(Some(0.1), None), (1, 0));
    assert_eq!(cells(Some(50.), Some(2.)), (20, 1));
    assert_eq!(cells(Some(140.), Some(10.)), (40, 0));
    assert_eq!(cells(Some(95.), Some(10.)), (38, 2));
    assert_eq!(fill(None), Fill::Calm);
    assert_eq!(fill(Some(79.)), Fill::Calm);
    assert_eq!(fill(Some(80.)), Fill::Near);
    assert_eq!(fill(Some(100.)), Fill::Full);
    assert_eq!(percent(92.6), "93%");
    assert_eq!(percent_of(Some(20.), Some(40.)), Some(50.));
    assert_eq!(percent_of(Some(1.), Some(0.)), None);
}
