use super::*;
use core::prelude::v1::test;
use serde_json::json;

const GB: u64 = BYTES_PER_GB;

/// `planSubscription.test.tsx`'s 2026-11-09.2 catalog.
fn catalog() -> Catalog {
    let required = json!({"access_surface.agent": true, "remote_workspace.create": true});
    let mut team = required.clone();
    team["team.member_roles"] = json!(true);
    team["billing.consolidated"] = json!(true);
    serde_json::from_value(json!({
            "schema_version": "1.2",
            "runtime": {"unit_seconds": 60, "charged_sources": ["agent", "automation"]},
            "plans": [
                {"id": "free", "aliases": [], "name": "Free", "public": true, "purchasable": false,
                    "currency": "USD", "price_per_seat_cents": 0, "seats": {"minimum": 1, "maximum": 1},
                    "features": required, "runtime": {"fixed_units": 300, "units_per_seat": 0},
                    "per_seat_limits": {}, "fixed_limits": {"projects.max": 1,
                        "storage.max_bytes": GB, "upload.max_single_file_bytes": 100_000_000, "history.retention_days": 30}},
                {"id": "team_v2", "aliases": [], "name": "Pro", "public": true, "purchasable": true,
                    "currency": "USD", "price_per_seat_cents": 2000, "seats": {"minimum": 1, "maximum": 1},
                    "features": {"team.member_roles": true, "billing.consolidated": true},
                    "runtime": {"fixed_units": 0, "units_per_seat": 2400},
                    "fixed_limits": {"history.retention_days": 30, "upload.max_single_file_bytes": GB},
                    "per_seat_limits": {"projects.max": 5, "storage.max_bytes": 10 * GB}},
                {"id": "enterprise_v2", "aliases": [], "name": "Team", "public": true,
                    "purchasable": true, "currency": "USD", "price_per_seat_cents": 4000,
                    "seats": {"minimum": 1, "maximum": null}, "features": team,
                    "runtime": {"fixed_units": 0, "units_per_seat": 6000},
                    "fixed_limits": {"history.retention_days": 365, "upload.max_single_file_bytes": GB},
                    "per_seat_limits": {"projects.max": 20, "storage.max_bytes": 20 * GB}},
            ],
            "add_ons": []
        }))
        .unwrap()
}
fn summary(extra: serde_json::Value) -> Summary {
    let mut value = json!({"org_id": "o1", "plan_id": "personal", "status": "active",
            "seat_quantity": 1, "current_period_end": null, "cancel_at_period_end": false});
    value
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    serde_json::from_value(value).unwrap()
}
fn usage(used_units: u64, granted_units: u64, used_bytes: u64, limit: Option<u64>) -> Usage {
    serde_json::from_value(json!({
            "runtime": {"org_id": "o1", "allowance": {"granted_units": granted_units,
                "consumed_units": used_units, "reserved_units": 0,
                "resets_at": "2026-12-01T00:00:00Z", "unit_seconds": 60}},
            "storage": {"logical_bytes": used_bytes, "limit_bytes": limit}}))
    .unwrap()
}

#[test]
fn offers_three_plans_with_one_price_each_and_the_same_allowances() {
    let view = resolve_catalog(None);
    assert!(!view.authoritative);
    assert_eq!(
        view.plans
            .iter()
            .map(|p| (p.id, p.price_cents, p.per_person))
            .collect::<Vec<_>>(),
        [
            (PlanId::Free, 0, false),
            (PlanId::Pro, 2000, false),
            (PlanId::Team, 4000, true)
        ]
    );
    assert_eq!(
        view.plans.iter().map(|p| p.agent_hours).collect::<Vec<_>>(),
        [5., 40., 100.]
    );
    assert_eq!(
        view.plans
            .iter()
            .map(|p| p.storage_bytes)
            .collect::<Vec<_>>(),
        [Some(GB), Some(10 * GB), Some(20 * GB)]
    );
    assert_eq!(view.plan(PlanId::Pro).unwrap().projects, Some(5));
    assert_eq!(view.plan(PlanId::Pro).unwrap().upload_bytes, GB);
    // Indicative offers carry no catalog plan, so nothing can be bought.
    assert!(view.plans.iter().all(|p| p.catalog_plan.is_none()));
}

#[test]
fn reads_v4_plans_from_the_catalog_in_hours_and_bytes() {
    let catalog = catalog();
    let view = resolve_catalog(Some(&catalog));
    assert!(view.authoritative);
    let team = view.plan(PlanId::Pro).unwrap();
    assert_eq!(
        (
            team.per_person,
            team.minimum_seats,
            team.agent_hours,
            team.storage_bytes
        ),
        (false, 1, 40., Some(10 * GB))
    );
    assert!(!team.team_features);
    assert_eq!(view.plan(PlanId::Free).unwrap().agent_hours, 5.);
    assert!(view.add_ons.is_empty());
    assert_eq!(view.plan(PlanId::Team).unwrap().agent_hours, 100.);
    let mut stale = catalog.clone();
    stale.plans[1]
        .per_seat_limits
        .insert("projects.max".into(), json!(20));
    assert!(!resolve_catalog(Some(&stale)).authoritative);
    stale = catalog.clone();
    stale.plans[1]
        .fixed_limits
        .insert("upload.max_single_file_bytes".into(), json!(500_000_000));
    assert!(!resolve_catalog(Some(&stale)).authoritative);
    stale = catalog.clone();
    stale.schema_version = "1.1".into();
    assert!(!resolve_catalog(Some(&stale)).authoritative);
    let mut stale = catalog.clone();
    stale.plans[2].runtime.units_per_seat = 2400;
    assert!(!resolve_catalog(Some(&stale)).authoritative);
}

#[test]
fn every_space_gets_the_same_ordered_tiers_from_published_or_indicative_catalogs() {
    for catalog in [None, Some(catalog())] {
        assert_eq!(
            resolve_catalog(catalog.as_ref())
                .plans
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            [PlanId::Free, PlanId::Pro, PlanId::Team]
        );
    }
}

#[test]
fn keeps_indicative_prices_when_the_catalog_is_an_older_price_list() {
    let mut legacy = catalog();
    legacy.plans.retain(|p| p.id != "enterprise_v2");
    assert!(!resolve_catalog(Some(&legacy)).authoritative);
}

#[test]
fn treats_holding_nothing_as_free_a_complete_answer() {
    let holding = resolve_holding(None, None);
    assert_eq!(
        (
            holding.subscribed,
            holding.plan_id.as_str(),
            holding.monthly_cents
        ),
        (false, "free", Some(0))
    );
    let pending = summary(json!({"status": "checkout_pending"}));
    let pending = resolve_holding(Some(&pending), Some(&catalog()));
    assert!(!pending.subscribed);
    // The status read stays, though nothing paid is held.
    assert_eq!(pending.status.as_deref(), Some("checkout_pending"));
}

#[test]
fn bills_a_team_per_person_and_names_a_legacy_plan_by_its_new_name() {
    let catalog = catalog();
    let team = resolve_holding(
        Some(&summary(json!({"plan_id": "business", "seat_quantity": 5}))),
        Some(&catalog),
    );
    assert_eq!(
        (team.plan_id.as_str(), team.seats, team.monthly_cents),
        ("team", 5, None)
    );
    let held = resolve_holding(
        Some(&summary(json!({"add_ons": [
                {"add_on_id": "agent_hours_100", "quantity": 2, "status": "active",
                    "cancel_at_period_end": false, "current_period_end": null},
                {"add_on_id": "storage_10gb", "quantity": 1, "status": "cancel_scheduled",
                    "cancel_at_period_end": true, "current_period_end": null}]}))),
        Some(&catalog),
    );
    // A pack scheduled to end is not counted as held going forward.
    assert_eq!(
        held.add_ons,
        BTreeMap::from([("agent_hours_100".to_owned(), 2)])
    );
}

#[test]
fn pools_team_hours_and_storage_without_inventing_legacy_grants() {
    let catalog = catalog();
    let view = resolve_catalog(Some(&catalog));
    let holding = resolve_holding(
        Some(&summary(
            json!({"plan_id": "enterprise_v2", "seat_quantity": 3, "add_ons": [
                {"add_on_id": "agent_hours_100", "quantity": 1, "status": "active",
                    "cancel_at_period_end": false, "current_period_end": null}]}),
        )),
        Some(&catalog),
    );
    let reading = resolve_allowance(
        None,
        view.plan(PlanId::Team).unwrap(),
        &holding,
        &view.add_ons,
    );
    assert_eq!(
        (
            reading.used_hours,
            reading.included_hours,
            reading.included_bytes
        ),
        (None, 300., Some(60 * GB))
    );
}

#[test]
fn reads_used_hours_only_from_the_billing_service_never_invents_them() {
    let catalog = catalog();
    let view = resolve_catalog(Some(&catalog));
    let holding = resolve_holding(Some(&summary(json!({}))), Some(&catalog));
    let used_bytes = 3_200_000_000;
    let reading = resolve_allowance(
        Some(&usage(12 * 60, 40 * 60, used_bytes, Some(10 * GB))),
        view.plan(PlanId::Pro).unwrap(),
        &holding,
        &view.add_ons,
    );
    assert_eq!(
        (
            reading.used_hours,
            reading.included_hours,
            reading.used_bytes,
            reading.included_bytes
        ),
        (Some(12.), 40., Some(used_bytes), Some(10 * GB))
    );
}

#[test]
fn reads_a_scheduled_seat_decrease_and_a_scheduled_downgrade_from_the_summary() {
    let catalog = catalog();
    let scheduled = json!({"plan_id": "team_v2", "seat_quantity": 3,
            "current_period_end": "2026-12-08T12:00:00Z", "pending_plan_id": null,
            "pending_seat_quantity": 2, "pending_effective_at": "2026-12-08T12:00:00Z"});
    assert_eq!(
        resolve_holding(Some(&summary(scheduled.clone())), Some(&catalog)).scheduled,
        Some(Scheduled {
            plan_id: "pro".into(),
            seats: 2,
            effective_at: "2026-12-08T12:00:00Z".into()
        })
    );
    let mut downgrade = scheduled;
    downgrade["pending_plan_id"] = json!("plus");
    downgrade["pending_seat_quantity"] = json!(1);
    assert_eq!(
        resolve_holding(Some(&summary(downgrade)), Some(&catalog))
            .scheduled
            .unwrap()
            .plan_id,
        "pro"
    );
    // A change still waiting on the payment service is not a schedule.
    let waiting = summary(json!({"status": "change_pending", "pending_plan_id": "team"}));
    assert_eq!(
        resolve_holding(Some(&waiting), Some(&catalog)).scheduled,
        None
    );
}

/// Computer time adds up by kind; a running computer out of hours shows.
#[test]
fn short_computer_runs_are_rounded_once_per_kind() {
    let mut sample = usage(6, 300, 0, Some(GB));
    sample.computers = serde_json::from_value(json!([
        {"computer_id":"a","kind":"computer.personal","units":2},
        {"computer_id":"b","kind":"computer.personal","units":2},
        {"computer_id":"c","kind":"computer.personal","units":2}
    ]))
    .unwrap();
    assert_eq!(resolve_computer_hours(Some(&sample)).unwrap().personal, 0.1);
}

#[test]
fn computer_hours_add_up_by_kind() {
    assert_eq!(resolve_computer_hours(Some(&usage(0, 600, 0, None))), None);
    let mut reading = usage(0, 600, 0, None);
    reading.computers = serde_json::from_value(json!([
            {"computer_id": "wb-1", "kind": "computer.personal", "units": 90, "running": true, "state": "low"},
            {"computer_id": "wb-2", "kind": "computer.project", "units": 30, "running": false},
            {"computer_id": "wb-3", "kind": "computer.project", "units": 6, "running": true, "state": "exhausted"}
        ]))
        .unwrap();
    assert_eq!(
        resolve_computer_hours(Some(&reading)),
        Some(ComputerHours {
            personal: 1.5,
            project: 0.6,
            exhausted: true
        })
    );
}

/// `resolveAgentHours`: the allowance's remaining hours leave out what
/// is reserved; a legacy balance reads its own available units.
#[test]
fn agent_hours_come_from_the_allowance_or_the_legacy_balance() {
    let mut reading = usage(600, 2400, 0, None);
    reading.runtime.allowance.as_mut().unwrap().reserved_units = 60;
    assert_eq!(
        resolve_agent_hours(Some(&reading)),
        AgentHours {
            used: Some(10.),
            total: Some(40.),
            remaining: Some(29.),
            reserved: Some(1.)
        }
    );
    let last_minute = usage(2399, 2400, 0, None);
    assert_eq!(
        resolve_agent_hours(Some(&last_minute)).remaining,
        Some(1. / 60.)
    );
    let legacy: Usage = serde_json::from_value(json!({"runtime": {"org_id": "o1",
            "available_units": 120, "consumed_units": 300, "granted_units": 0}, "storage": {}}))
    .unwrap();
    let hours = resolve_agent_hours(Some(&legacy));
    assert_eq!((hours.used, hours.remaining), (Some(5.), Some(2.)));
    assert_eq!(resolve_agent_hours(None), AgentHours::default());
}

#[test]
fn the_meter_warns_from_80_and_is_exhausted_from_90() {
    assert_eq!(meter_tone(79.9), MeterTone::Calm);
    assert_eq!(meter_tone(80.), MeterTone::Warning);
    assert_eq!(meter_tone(90.), MeterTone::Exhausted);
}
