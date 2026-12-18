use super::{Operation, Outcome, PlanSnapshot, Receipt, hour_pack, usage_summary};
use serde_json::json;

fn snapshot() -> PlanSnapshot {
    PlanSnapshot {
        organization:Some("acme".into()),can_manage_billing:Some(true),
        catalog:Some(serde_json::from_value(json!({"schema_version":"1.1","runtime":{"unit_seconds":60},
            "plans":[{"id":"free","name":"Free"},{"id":"team_v2","name":"Team"},{"id":"enterprise_v2","name":"Enterprise"}],
            "add_ons":[{"id":"hours","name":"Hours","price_cents":750,"currency":"USD","available_on_plans":["team_v2"],"max_quantity":2,"runtime_units":3000,"limit_increments":{}}]})).unwrap()),
        summary:Some(serde_json::from_value(json!({"org_id":"acme","plan_id":"team_v2","seat_quantity":2,"status":"active",
            "add_ons":[{"add_on_id":"hours","quantity":1,"status":"active","cancel_at_period_end":false}]})).unwrap()),
        usage:Some(serde_json::from_value(json!({"runtime":{"org_id":"acme","allowance":{"granted_units":300,"consumed_units":300,"reserved_units":0,"unit_seconds":60}},"storage":{"logical_bytes":10,"limit_bytes":100}})).unwrap()),
        ..Default::default()
    }
}
fn receipt() -> (Receipt, Operation) {
    let quote=serde_json::from_value(json!({"org_id":"acme","quote_id":"q","target_plan_id":"team_v2","target_seats":2,"application_mode":"checkout","expires_at":"2099-01-01T00:00:00Z"})).unwrap();
    let op=serde_json::from_value(json!({"org_id":"acme","id":"op","kind":"checkout","state":"succeeded","terminal":true,"quote_id":"q","target_plan_id":"team_v2","target_seat_quantity":2})).unwrap();
    (
        Receipt::Plan {
            id: "op".into(),
            quote: Box::new(quote),
        },
        op,
    )
}
#[test]
fn success_requires_both_matching_operation_and_fresh_space_read() {
    let mut s = snapshot();
    let (receipt, op) = receipt();
    let operations = [op];
    assert_eq!(receipt.outcome(&s, &[]), Outcome::Waiting);
    assert_eq!(receipt.outcome(&s, &operations), Outcome::Applied);
    s.loading = true;
    assert_eq!(receipt.outcome(&s, &operations), Outcome::Waiting);
    s.loading = false;
    s.error = true;
    assert_eq!(receipt.outcome(&s, &operations), Outcome::Waiting);
    s.error = false;
    s.summary.as_mut().unwrap().seat_quantity = 1;
    assert_eq!(receipt.outcome(&s, &operations), Outcome::Waiting);
    s.summary.as_mut().unwrap().seat_quantity = 2;
    s.summary.as_mut().unwrap().org_id = "other".into();
    assert_eq!(receipt.outcome(&s, &operations), Outcome::Waiting);
}
#[test]
fn wrong_quote_or_terminal_failure_never_resumes() {
    let s = snapshot();
    let (r, mut op) = receipt();
    op.terminal = false;
    assert_eq!(r.outcome(&s, std::slice::from_ref(&op)), Outcome::Waiting);
    op.terminal = true;
    op.state = "cancelled".into();
    assert_eq!(r.outcome(&s, std::slice::from_ref(&op)), Outcome::Failed);
    op.state = "succeeded".into();
    op.quote_id = Some("other".into());
    assert_eq!(r.outcome(&s, &[op]), Outcome::Failed);
}
#[test]
fn member_or_failed_access_never_exposes_cached_owner_readings() {
    let mut s = snapshot();
    assert_eq!(usage_summary(&s).len(), 2);
    for access in [None, Some(false)] {
        s.can_manage_billing = access;
        assert!(usage_summary(&s).is_empty());
    }
    s.can_manage_billing = Some(true);
    s.error = true;
    assert!(usage_summary(&s).is_empty());
}
#[test]
fn hour_pack_respects_actual_catalog_eligibility_and_quantity() {
    let mut s = snapshot();
    let (pack, held) = hour_pack(&s).unwrap();
    assert_eq!((pack.hours, pack.price_cents, held), (50., 750, 1));
    let r = Receipt::Pack {
        id: "hours".into(),
        quantity: 2,
    };
    assert_eq!(r.outcome(&s, &[]), Outcome::Waiting);
    s.summary.as_mut().unwrap().add_ons.as_mut().unwrap()[0].quantity = 2;
    assert_eq!(r.outcome(&s, &[]), Outcome::Applied);
    assert!(hour_pack(&s).is_none());
    s.summary.as_mut().unwrap().add_ons = None;
    s.summary.as_mut().unwrap().plan_id = "free".into();
    assert!(hour_pack(&s).is_none());
    s.catalog = None;
    assert!(hour_pack(&s).is_none());
}
