use super::*;
use core::prelude::v1::test;

struct Reply(Value);
impl Transport for Reply {
    fn request(&self, _: ApiRequest) -> Result<Value> {
        Ok(self.0.clone())
    }
}
fn client(value: Value) -> Client {
    Client::new(Arc::new(Reply(value)))
}
fn lifecycle(id: &str, terminal: bool) -> Operation {
    serde_json::from_value(json!({"id": id, "org_id": "o", "kind": "checkout",
            "state": if terminal { "succeeded" } else { "processing" }, "terminal": terminal}))
    .unwrap()
}
fn catalog(add_ons: Value) -> Value {
    json!({"schema_version": "1.0", "runtime": {"unit_seconds": 60},
            "plans": [{"id": "free", "name": "Free", "space_kinds": ["personal", "team"]}],
            "add_ons": add_ons})
}
fn add_on() -> Value {
    json!({"id": "agent_hours_100", "name": "Hours", "price_cents": 500, "currency": "USD",
            "available_on_plans": ["team_v2"], "max_quantity": 20, "runtime_units": 6000,
            "limit_increments": {}})
}
/// `validateDesktopBillingCatalog` (v0.4.4): add-ons are read, and one
/// that carries the provider's data, or breaks its bounds, fails the
/// whole catalog.
#[test]
fn the_catalog_reads_add_ons_and_refuses_private_or_broken_ones() {
    let read = client(catalog(json!([add_on()]))).catalog().unwrap();
    let add_ons = read.add_ons.unwrap();
    assert_eq!(add_ons[0].runtime_units, 6000);
    assert_eq!(read.runtime.unit_seconds, 60);
    let mut private = add_on();
    private["provider"] = json!({"price": "price_123"});
    assert!(client(catalog(json!([private]))).catalog().is_err());
    for (field, value) in [
        ("price_cents", json!(0)),
        ("max_quantity", json!(0)),
        ("runtime_units", json!(-1)),
        ("name", json!(" ")),
        ("limit_increments", json!({"storage.max_bytes": -1})),
    ] {
        let mut broken = add_on();
        broken[field] = value;
        assert!(
            client(catalog(json!([broken]))).catalog().is_err(),
            "{field}"
        );
    }
    let mut kinds = catalog(json!([]));
    kinds["plans"][0]["space_kinds"] = json!(["company"]);
    assert!(client(kinds).catalog().is_err());
}
fn summary(extra: Value) -> Value {
    let mut summary = json!({"org_id": "o", "plan_id": "team_v2", "status": "active",
            "seat_quantity": 3});
    summary
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    summary
}
#[test]
fn a_summary_states_a_change_that_waits_for_renewal_and_the_add_ons_held() {
    let read = client(summary(json!({"pending_seat_quantity": 2,
            "pending_effective_at": "2026-12-01T00:00:00Z",
            "add_ons": [{"add_on_id": "storage_10gb", "quantity": 2, "status": "active",
                "cancel_at_period_end": false, "current_period_end": null}]})))
    .summary("o")
    .unwrap();
    assert_eq!(read.pending_seat_quantity, Some(2));
    assert_eq!(read.add_ons.unwrap()[0].quantity, 2);
    assert!(
        client(summary(json!({"pending_seat_quantity": 0})))
            .summary("o")
            .is_err()
    );
    assert!(
        client(summary(json!({"pending_effective_at": "soon"})))
            .summary("o")
            .is_err()
    );
}
#[test]
fn usage_reads_the_allowance_and_refuses_impossible_storage() {
    let usage = |storage: Value| {
        json!({"runtime": {"org_id": "o", "allowance": {"granted_units": 2400,
                "consumed_units": 600, "reserved_units": 60, "resets_at": null,
                "unit_seconds": 60}}, "storage": storage})
    };
    let read = client(usage(json!({"logical_bytes": 5, "threshold_percent": 80,
            "percent": 81, "limit_bytes": 10})))
    .usage("o")
    .unwrap();
    assert_eq!(read.runtime.allowance.unwrap().consumed_units, 600);
    for storage in [
        json!({"logical_bytes": 5, "threshold_percent": 50}),
        json!({"logical_bytes": 5, "threshold_percent": 0, "percent": 101}),
        json!({"logical_bytes": 5, "threshold_percent": 0, "limit_bytes": 0}),
    ] {
        assert!(client(usage(storage)).usage("o").is_err());
    }
}
#[test]
fn retired_add_ons_only_accept_cancellation_in_the_right_space() {
    let change = |outcome: &str, url: Value| {
        json!({"org_id": "o", "add_on_id": "storage_10gb", "current_quantity": 1,
                "target_quantity": 0, "monthly_amount_cents": 0, "currency": "USD",
                "outcome": outcome, "checkout_url": url, "effective": "now"})
    };
    let key = || "k".to_owned();
    assert!(
        client(change("checkout", json!("https://checkout.stripe.com/c/1")))
            .change_add_on("o", "storage_10gb", 1, key())
            .is_err()
    );
    assert!(
        client(change("pending_provider_confirmation", Value::Null))
            .change_add_on("o", "storage_10gb", 0, key())
            .is_ok()
    );
    assert!(
        client(change("checkout", Value::Null))
            .change_add_on("o", "storage_10gb", 0, key())
            .is_err()
    );
    assert!(
        client(change("unchanged", Value::Null))
            .change_add_on("other", "storage_10gb", 0, key())
            .is_err()
    );
    assert!(
        client(change("refunded", Value::Null))
            .change_add_on("o", "storage_10gb", 0, key())
            .is_err()
    );
}
#[test]
fn a_lagging_list_does_not_reopen_what_ended() {
    let ended = lifecycle("a", true);
    let kept = keep_ended(
        std::slice::from_ref(&ended),
        vec![lifecycle("a", false), lifecycle("b", false)],
    );
    assert_eq!(kept, [ended.clone(), lifecycle("b", false)]);
    assert!(resumable(&kept[..1]).is_none());
    // A later word from the server is not older than what was seen.
    let mut failed = ended.clone();
    failed.state = "failed".into();
    assert_eq!(keep_ended(&[ended], vec![failed.clone()]), [failed]);
}
#[test]
fn a_foreign_operation_is_told_from_a_malformed_one() {
    let foreign = json!({"id": "a", "org_id": "other", "kind": "checkout",
            "state": "processing", "terminal": false});
    assert!(matches!(
        client(foreign).operation("o", "a"),
        Err(Error::Invalid(FOREIGN))
    ));
    let other = json!({"id": "b", "org_id": "o", "kind": "checkout",
            "state": "processing", "terminal": false});
    assert!(matches!(
        client(other).operation("o", "a"),
        Err(Error::Invalid(FOREIGN))
    ));
    assert!(matches!(
        client(json!({"id": 1})).operation("o", "a"),
        Err(Error::Invalid("billing"))
    ));
}
fn quote() -> Quote {
    serde_json::from_value(
        json!({"quote_id": "q", "org_id": "o", "target_plan_id": "team",
            "target_seats": 3, "application_mode": "checkout",
            "expires_at": "2026-10-30T12:00:00Z"}),
    )
    .unwrap()
}
fn operation() -> Operation {
    serde_json::from_value(json!({"id": "op", "org_id": "o", "kind": "checkout",
            "state": "pending", "terminal": false, "quote_id": "q", "target_plan_id": "team",
            "target_seat_quantity": 3}))
    .unwrap()
}

struct Recorded(std::sync::Mutex<Vec<ApiRequest>>);
impl Transport for Recorded {
    fn request(&self, request: ApiRequest) -> Result<Value> {
        let quote = json!({"quote_id": "q", "org_id": "o", "target_plan_id": "team",
                "target_seats": 3, "application_mode": "checkout",
                "expires_at": "2026-10-30T12:00:00Z"});
        let operation = json!({"id": "op", "org_id": "o", "kind": "checkout",
                "state": "pending", "terminal": false});
        let reply = if request.path.ends_with("/subscription/cancel") {
            let cancel = request
                .body
                .as_ref()
                .and_then(|b| b["cancel_at_period_end"].as_bool())
                .unwrap_or(true);
            json!({"ok": true, "cancel_at_period_end": cancel})
        } else if request.path.ends_with("/checkout") {
            json!({"checkout_url": "https://checkout.example/session", "quote": quote,
                    "operation": operation})
        } else if request.path.ends_with("/change") {
            let mut applied = quote.clone();
            applied["operation"] = operation;
            applied
        } else {
            quote
        };
        self.0.lock().unwrap().push(request);
        Ok(reply)
    }
}

/// `cloudApi.client.test.ts`: "uses only the PuppyOne BFF and preserves
/// billing idempotency headers" — every billing call is the BFF's own
/// route for the organization, with the intent's key and the body the
/// product sends.
#[test]
fn billing_calls_use_the_organizations_routes_with_their_intent_keys() {
    let transport = Arc::new(Recorded(Default::default()));
    let client = Client::new(transport.clone());
    let quote = client
        .quote_plan("o", "team", 3, "desktop:plan-quote:k1".into())
        .unwrap();
    client
        .checkout(
            "o",
            &quote,
            Some("operation-1"),
            "desktop:checkout:k2".into(),
        )
        .unwrap();
    let mut plan = quote.clone();
    plan.application_mode = "plan_change".into();
    client
        .apply("o", &plan, None, "desktop:plan-change:k3".into())
        .unwrap();
    let mut seats = quote.clone();
    seats.application_mode = "seat_change".into();
    client
        .apply(
            "o",
            &seats,
            Some("operation-1"),
            "desktop:seat-change:k4".into(),
        )
        .unwrap();
    client.stop_renewal("o", "desktop:stop:k5".into()).unwrap();
    client
        .resume_renewal("o", "desktop:resume:k6".into())
        .unwrap();
    let sent = transport.0.lock().unwrap();
    let calls: Vec<_> = sent
        .iter()
        .map(|r| {
            (
                r.method.as_str(),
                r.path.as_str(),
                r.idempotency_key.as_deref(),
                r.body.clone(),
            )
        })
        .collect();
    assert_eq!(
        calls,
        [
            (
                "POST",
                "/billing/organizations/o/plan/quote",
                Some("desktop:plan-quote:k1"),
                Some(json!({"target_plan_id": "team", "seat_quantity": 3}))
            ),
            (
                "POST",
                "/billing/organizations/o/checkout",
                Some("desktop:checkout:k2"),
                Some(
                    json!({"plan_id": "team", "seat_quantity": 3, "quote_id": "q",
                        "operation_id": "operation-1"})
                )
            ),
            (
                "POST",
                "/billing/organizations/o/plan/change",
                Some("desktop:plan-change:k3"),
                Some(json!({"quote_id": "q"}))
            ),
            (
                "POST",
                "/billing/organizations/o/seats/change",
                Some("desktop:seat-change:k4"),
                Some(json!({"quote_id": "q", "operation_id": "operation-1"}))
            ),
            (
                "POST",
                "/billing/organizations/o/subscription/cancel",
                Some("desktop:stop:k5"),
                Some(json!({"cancel_at_period_end": true}))
            ),
            (
                "POST",
                "/billing/organizations/o/subscription/cancel",
                Some("desktop:resume:k6"),
                Some(json!({"cancel_at_period_end": false}))
            ),
        ]
    );
    assert!(client.quote_plan("o/1", "team", 3, "k".into()).is_err());
    assert_eq!(sent.len(), 6, "an unsafe organization id is never sent");
}

#[test]
fn the_same_intent_keeps_its_key_and_a_new_context_never_shares_one() {
    let mut keys = Keys::default();
    let first = keys.key("quote:o:team:3", "plan-quote");
    assert_eq!(keys.key("quote:o:team:3", "plan-quote"), first);
    assert!(first.starts_with("desktop:plan-quote:"));
    assert_ne!(keys.key("quote:o:team:4", "plan-quote"), first);
    keys.forget("quote:o:team:3");
    assert_ne!(keys.key("quote:o:team:3", "plan-quote"), first);
    assert_ne!(Keys::default().key("quote:o:team:4", "plan-quote"), first);
}

#[test]
fn a_quote_and_its_operation_must_answer_the_request() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-10-30T11:00:00Z")
        .unwrap()
        .to_utc();
    let later = chrono::DateTime::parse_from_rfc3339("2026-10-30T13:00:00Z")
        .unwrap()
        .to_utc();
    let requested = quote();
    assert!(quote_live(&requested, now) && !quote_live(&requested, later));
    let mut other = quote();
    other.target_seats = 9;
    assert!(same_quote(&quote(), &requested, "o"));
    assert!(!same_quote(&other, &requested, "o"));
    assert!(!same_quote(&quote(), &requested, "another"));
    for changed in [
        Quote {
            currency: "EUR".into(),
            ..quote()
        },
        Quote {
            target_amount_cents: 7900,
            ..quote()
        },
        Quote {
            delta_amount_cents: 100,
            ..quote()
        },
        Quote {
            effective: Some("next_period".into()),
            ..quote()
        },
    ] {
        assert!(!same_quote(&changed, &requested, "o"));
    }
    assert!(operation_matches(&operation(), &requested, "o", None));
    assert!(operation_matches(&operation(), &requested, "o", Some("op")));
    assert!(!operation_matches(&operation(), &requested, "o", Some("x")));
    assert!(!operation_matches(&operation(), &other, "o", None));
}

#[test]
fn only_a_safe_billing_url_may_open() {
    assert!(safe_url("https://pay.example.com/c/1").is_some());
    assert!(safe_url("http://127.0.0.1:3000/c").is_some());
    assert!(safe_url("http://pay.example.com/c").is_none());
    assert!(safe_url("https://user:pw@pay.example.com/").is_none());
    assert!(safe_url("https://pay.example.com/a%0Ab").is_none());
    assert!(safe_url("https://pay.example.com/a%7fb").is_none());
    assert!(safe_url("https://pay.example.com/a\nb").is_none());
    assert!(safe_url("javascript:alert(1)").is_none());
}

#[test]
fn responses_are_held_to_the_organization_and_the_url_rule() {
    let summary = json!({"org_id": "o", "plan_id": "free", "status": "free", "seat_quantity": 1});
    assert!(client(summary.clone()).summary("o").is_ok());
    assert!(client(summary).summary("other").is_err());
    let bad = json!({"checkout_url": "http://pay.example.com", "quote": {}, "operation": {}});
    assert!(
        client(bad)
            .checkout("o", &quote(), None, "k".into())
            .is_err()
    );
    let catalog = json!({"schema_version": "2.0", "plans": [{"id": "a", "name": "A"}]});
    assert!(client(catalog).catalog().is_err());
    let twice = json!({"schema_version": "1.0", "plans": [
            {"id": "a", "name": "A"}, {"id": "a", "name": "A"}]});
    assert!(client(twice).catalog().is_err());
}

#[test]
fn seats_stay_in_the_plans_range_and_polling_backs_off() {
    let plan: Plan = serde_json::from_value(
        json!({"id": "t", "name": "T", "seats": {"minimum": 2, "maximum": 10}}),
    )
    .unwrap();
    assert_eq!(clamp_seats(1, &plan), 2);
    assert_eq!(clamp_seats(50, &plan), 10);
    assert_eq!(clamp_seats(5, &plan), 5);
    assert_eq!(poll_delay(0), Duration::from_secs(2));
    assert_eq!(poll_delay(99), Duration::from_secs(30));
}

#[test]
fn the_offer_is_the_cheapest_public_paid_plan_and_holding_is_the_servers_word() {
    let catalog: Catalog = serde_json::from_value(json!({"schema_version": "1.0", "plans": [
            {"id": "free", "name": "F", "public": true, "price_per_seat_cents": 0},
            {"id": "team", "name": "T", "public": true, "price_per_seat_cents": 4000},
            {"id": "personal", "name": "P", "public": true, "price_per_seat_cents": 1900,
             "per_seat_limits": {"storage.max_bytes": 1024}},
            {"id": "secret", "name": "S", "public": false, "price_per_seat_cents": 100}]}))
    .unwrap();
    let offer = personal_offer(&catalog).unwrap();
    assert_eq!(offer.id, "personal");
    assert_eq!(offer.storage_bytes(), Some(1024));
    let summary = |status: &str| -> Summary {
        serde_json::from_value(
            json!({"org_id": "o", "plan_id": "personal", "status": status,
                "seat_quantity": 1}),
        )
        .unwrap()
    };
    assert!(summary("active").held() && summary("past_due").held());
    assert!(!summary("checkout_pending").held() && !summary("free").held());
}

#[test]
fn a_finished_operation_is_not_resumed() {
    assert!(resumable(&[operation()]).is_some());
    let mut done = operation();
    done.terminal = true;
    assert!(resumable(&[done]).is_none());
    let mut seats = operation();
    seats.kind = "member_activation".into();
    assert!(resumable(&[seats]).is_none());
}
