//! Click through the same controller as the ADE surface, with no external payment.
use super::*;
use crate::features::settings::BillingIntent;
use crate::workspace::machine::ConnectionTarget;
use std::{cell::Cell, rc::Rc};

fn catalog() -> Value {
    json!({"schema_version":"1.2","runtime":{"unit_seconds":60},
    "add_ons":[],
    "plans":[
        {"id":"free","name":"Free","public":true,"purchasable":false,"price_per_seat_cents":0,"currency":"USD","seats":{"minimum":1,"maximum":1},"runtime":{"fixed_units":300}},
        {"id":"team_v2","name":"Pro","public":true,"purchasable":true,"price_per_seat_cents":2000,"currency":"USD","seats":{"minimum":1,"maximum":1},"runtime":{"units_per_seat":2400}},
        {"id":"enterprise_v2","name":"Team","public":true,"purchasable":true,"price_per_seat_cents":4000,"currency":"USD","seats":{"minimum":1,"maximum":null},"runtime":{"units_per_seat":6000}}
    ]})
}
fn free() -> Value {
    json!({"org_id":"o1","status":"free","plan_id":"free","seat_quantity":1,"seat_changes_available":true})
}
fn fixture() -> BillingFixture {
    let server = Arc::new(Mutex::new(Server::default()));
    server.lock().unwrap().replies.insert(
        "/billing/catalog".into(),
        (0..12).map(|_| Ok(catalog())).collect(),
    );
    let mut h = BillingFixture::with_server(server);
    h.wait(|s| s.plan_page.controller.operations_loaded == Some(true));
    h
}
fn open_screen(h: &mut BillingFixture) -> Rc<Cell<u32>> {
    let continued = Rc::new(Cell::new(0));
    let calls = continued.clone();
    h.f.surface.update(&mut h.f.cx, |s, cx| {
        s.open_billing(
            BillingIntent::Screen {
                target: ConnectionTarget::Remote("peer".into()),
                name: "ThinkPad".into(),
            },
            Some(Rc::new(move |_| calls.set(calls.get() + 1))),
            cx,
        )
    });
    continued
}
fn click(h: &mut BillingFixture, id: &'static str) {
    h.f.draw();
    h.f.cx.update(|w, cx| w.click(id, cx));
    h.f.cx.run_until_parked();
}
#[test]
fn remote_screen_reopens_one_checkout_and_only_resumes_after_settlement() {
    for close in [false, true] {
        let mut h = fixture();
        h.enqueue("summary", Ok(free()));
        let mut q = quote_value("checkout");
        q["target_seats"] = json!(1);
        q["target_amount_cents"] = json!(2000);
        let mut op = operation_value("processing");
        op["target_seat_quantity"] = json!(1);
        h.enqueue("plan/quote", Ok(q.clone()));
        h.enqueue(
            "checkout",
            Ok(json!({"quote":q,"operation":op,"checkout_url":"https://checkout.example/session"})),
        );
        let calls = open_screen(&mut h);
        h.wait(|s| s.plan_page.controller.quote.is_some());
        click(&mut h, "billing-confirm");
        h.wait(|s| s.plan_page.controller.polling.is_some());
        click(&mut h, "billing-reopen");
        assert_eq!(h.requests("checkout").len(), 1);
        assert_eq!(calls.get(), 0);
        op["state"] = json!("succeeded");
        op["terminal"] = json!(true);
        h.enqueue("operations/operation-o1", Ok(op));
        h.enqueue(
            "summary",
            Ok(json!({"org_id":"o1","plan_id":"team_v2","status":"active","seat_quantity":1})),
        );
        h.advance(2);
        h.wait(|s| {
            s.plan_page.controller.polling.is_none()
                && s.plan_page.controller.receipt.is_none()
                && !s.plan_page.snapshot.loading
        });
        h.f.draw();
        h.f.contains("Your change is active");
        assert_eq!(calls.get(), 0);
        if close {
            h.f.surface
                .update(&mut h.f.cx, |s, cx| s.dismiss_billing(cx));
        }
        h.advance(4);
        assert_eq!(calls.get(), u32::from(!close));
        assert!(
            h.f.surface
                .read_with(&h.f.cx, |s, _| s.billing_prompt.is_none())
        );
    }
}
#[test]
fn checkout_cannot_reprice_the_reviewed_quote_or_hijack_a_closed_prompt() {
    for closed in [false, true] {
        let mut h = fixture();
        h.enqueue("summary", Ok(free()));
        let mut q = quote_value("checkout");
        q["target_seats"] = json!(1);
        q["target_amount_cents"] = json!(2000);
        h.enqueue("plan/quote", Ok(q.clone()));
        if !closed {
            // All IDs and the quantity match. Only the price changed.
            q["target_amount_cents"] = json!(8000);
        }
        let mut op = operation_value("processing");
        op["target_seat_quantity"] = json!(1);
        h.enqueue(
            "checkout",
            Ok(json!({"quote":q,"operation":op,"checkout_url":"https://checkout.example/session"})),
        );
        let calls = open_screen(&mut h);
        h.wait(|s| s.plan_page.controller.quote.is_some());
        h.f.draw();
        h.f.cx.update(|w, cx| w.click("billing-confirm", cx));
        if closed {
            // Dismiss without draining the completion queued by the click.
            h.f.surface
                .update(&mut h.f.cx, |s, cx| s.dismiss_billing(cx));
        }
        h.wait(|s| !s.plan_page.controller.acting);
        assert_eq!(h.requests("checkout").len(), 1);
        assert!(h.f.cx.opened_url().is_none());
        h.f.surface.read_with(&h.f.cx, |s, _| {
            let c = &s.plan_page.controller;
            assert!(c.receipt.is_none());
            if closed {
                assert!(s.billing_prompt.is_none());
                assert!(c.polling.is_some(), "an admitted operation still settles");
            } else {
                assert!(c.checkout_url.is_none());
                assert_eq!(c.error, Some(billing::MISMATCH));
            }
        });
        assert_eq!(calls.get(), 0);
    }
}
#[test]
fn member_and_unknown_space_do_not_quote_or_sell() {
    let mut h = fixture();
    h.server.lock().unwrap().replies.insert(
        "/organizations/o1/access".into(),
        VecDeque::from([Ok(
            json!({"org_id":"o1","role":"member","user_id":"alice","can_manage_billing":false}),
        )]),
    );
    let calls = open_screen(&mut h);
    h.wait(|s| s.plan_page.snapshot.can_manage_billing == Some(false));
    h.f.draw();
    h.f.contains("Copy request");
    h.f.contains("Only the space owner can change the plan or seat count.");
    h.f.excludes("Only this space’s owner can change its plan and add-ons.");
    click(&mut h, "billing-cancel");
    h.f.surface.update(&mut h.f.cx, |s, cx| {
        s.open_billing(BillingIntent::Hours("unrelated".into()), None, cx)
    });
    h.f.draw();
    h.f.excludes("Continue to payment");
    assert_eq!(calls.get(), 0);
    assert!(h.requests("quote").is_empty());
    assert!(h.requests("checkout").is_empty());
}
#[test]
fn free_member_activation_shows_paid_plan_and_keeps_requested_quantity() {
    let mut h = fixture();
    let mut q = quote_value("checkout");
    q["target_plan_id"] = json!("enterprise_v2");
    q["target_amount_cents"] = json!(8000);
    let mut op = operation_value("processing");
    op["target_plan_id"] = json!("enterprise_v2");
    h.enqueue("seats/quote", Ok(q.clone()));
    h.enqueue(
        "checkout",
        Ok(json!({"checkout_url":"https://checkout.example/seat","quote":q,"operation":op})),
    );
    h.f.surface.update(&mut h.f.cx, |s, cx| {
        let mut op: Operation = serde_json::from_value(operation_value("requires_action")).unwrap();
        op.kind = "member_activation".into();
        op.action_required = true;
        s.plan_page.controller.operations = vec![op];
        s.plan_page.snapshot.summary = Some(serde_json::from_value(free()).unwrap());
        s.open_billing(
            BillingIntent::Seats {
                operation: "operation-o1".into(),
                seats: 2,
            },
            None,
            cx,
        );
    });
    h.wait(|s| s.plan_page.controller.quote.is_some());
    assert_eq!(
        h.requests("seats/quote")[0].body,
        Some(json!({"seat_quantity":2,"operation_id":"operation-o1"}))
    );
    h.f.draw();
    h.f.contains("Team");
    click(&mut h, "billing-confirm");
    h.wait(|s| s.plan_page.controller.polling.is_some());
    assert_eq!(
        h.requests("checkout")[0].body.as_ref().unwrap()["operation_id"],
        "operation-o1"
    );
    assert!(h.requests("seats/change").is_empty());
}
fn set_machine_space(h: &mut BillingFixture, org: &str) {
    use crate::features::cloud::{CatalogState, global_catalog};
    use crate::workspace::cloud::catalog::CloudEntry;
    h.f.cx.update(|_, cx| {
        global_catalog(cx).update(cx, |catalog, cx| {
            catalog.state = CatalogState::Ready(vec![CloudEntry {
                id: "vm".into(),
                name: "Work".into(),
                org: Some(org.into()),
                updated: None,
                can_rename: false,
                can_delete: false,
                appearance: None,
            }]);
            cx.notify();
        })
    });
}
#[test]
fn cloud_hours_do_not_sell_extra_seats_or_packs_or_resume_automatically() {
    for plan in ["team_v2", "enterprise_v2"] {
        let mut h = fixture();
        set_machine_space(&mut h, "o1");
        let calls = Rc::new(Cell::new(0));
        let resume = calls.clone();
        let summary = json!({"org_id":"o1","plan_id":plan,"status":"active","seat_quantity":1});
        h.enqueue("summary", Ok(summary.clone()));
        h.f.surface.update(&mut h.f.cx, |s, cx| {
            s.plan_page.snapshot.summary = Some(serde_json::from_value(summary).unwrap());
            s.open_billing(
                BillingIntent::Hours("vm".into()),
                Some(Rc::new(move |_| resume.set(resume.get() + 1))),
                cx,
            )
        });
        h.wait(|s| {
            !s.plan_page.snapshot.loading && s.plan_page.controller.operations_loaded == Some(true)
        });
        h.f.draw();
        h.f.contains("Out of computer hours this month");
        assert!(h.f.cx.debug_bounds("billing-confirm").is_none());
        assert_eq!(
            h.f.cx.debug_bounds("billing-compare").is_some(),
            plan == "team_v2"
        );
        assert!(h.requests("seats/quote").is_empty() && h.requests("add-ons/hours").is_empty());
        h.advance(5);
        assert_eq!(calls.get(), 0);
        assert!(h.f.cx.opened_url().is_none());
    }
}
#[test]
fn project_and_storage_limits_quote_only_for_the_matching_free_space() {
    for storage in [false, true] {
        let mut h = fixture();
        h.enqueue("summary", Ok(free()));
        let intent = if storage {
            h.enqueue("usage", Ok(json!({"runtime":{"org_id":"o1"},"storage":{"logical_bytes":1000000000,"limit_bytes":1000000000,"threshold_percent":100}})));
            BillingIntent::Storage("o1".into())
        } else {
            BillingIntent::Projects("o1".into())
        };
        let mut quote = quote_value("checkout");
        quote["target_seats"] = json!(1);
        quote["target_amount_cents"] = json!(2000);
        h.enqueue("plan/quote", Ok(quote));
        h.f.surface
            .update(&mut h.f.cx, |s, cx| s.open_billing(intent, None, cx));
        h.wait(|s| s.plan_page.controller.quote.is_some());
        h.f.draw();
        h.f.contains(if storage {
            "Cloud storage is full"
        } else {
            "Cloud project limit reached"
        });
        h.f.contains("Continue to payment");
        h.f.excludes("Out of computer hours this month");
        assert_eq!(h.requests("plan/quote").len(), 1);
        click(&mut h, "billing-cancel");
        assert!(h.requests("checkout").is_empty());
        assert!(h.requests("seats/quote").is_empty());
        assert!(h.f.cx.opened_url().is_none());
    }
}

#[test]
fn stale_capacity_and_wrong_space_never_offer_a_purchase() {
    for intent in [
        BillingIntent::Storage("o1".into()),
        BillingIntent::Projects("not-mine".into()),
    ] {
        let mut h = fixture();
        h.enqueue("summary", Ok(free()));
        h.f.surface
            .update(&mut h.f.cx, |s, cx| s.open_billing(intent, None, cx));
        h.wait(|s| {
            !s.plan_page.snapshot.loading && s.plan_page.controller.operations_loaded.is_some()
        });
        h.f.draw();
        h.f.excludes("Continue to payment");
        assert!(h.requests("plan/quote").is_empty());
    }
}

#[test]
fn member_capacity_request_and_overdue_owner_are_not_a_checkout() {
    for member in [true, false] {
        let mut h = fixture();
        if member {
            h.server.lock().unwrap().replies.insert("/organizations/o1/access".into(), VecDeque::from([Ok(json!({"org_id":"o1","role":"member","user_id":"alice","can_manage_billing":false}))]));
        } else {
            h.enqueue("summary", Ok(json!({"org_id":"o1","plan_id":"team_v2","status":"past_due","seat_quantity":1,"portal_available":true})));
        }
        h.f.surface.update(&mut h.f.cx, |s, cx| {
            s.open_billing(BillingIntent::Projects("o1".into()), None, cx)
        });
        h.wait(|s| {
            !s.plan_page.snapshot.loading && s.plan_page.controller.operations_loaded.is_some()
        });
        h.f.draw();
        h.f.contains(if member {
            "Copy request"
        } else {
            "Renewal payment is overdue. Check your payment method instead of subscribing again."
        });
        assert!(h.f.cx.debug_bounds("billing-confirm").is_none());
        assert!(h.requests("plan/quote").is_empty());
        assert!(h.requests("checkout").is_empty());
    }
}

#[test]
fn stale_catalog_cannot_offer_a_pack_or_plan() {
    let mut h = fixture();
    let mut old = catalog();
    old["schema_version"] = json!("1.1");
    h.f.surface.update(&mut h.f.cx, |s, _| {
        s.plan_page.snapshot.catalog = Some(serde_json::from_value(old).unwrap())
    });
    open_screen(&mut h);
    h.f.draw();
    assert!(h.f.cx.debug_bounds("billing-confirm").is_none());
    assert!(h.requests("plan/quote").is_empty());
}
#[test]
fn moved_cloud_computer_cannot_charge_a_previously_selected_space() {
    let mut h = fixture();
    set_machine_space(&mut h, "o1");
    h.f.surface.update(&mut h.f.cx, |s, cx| {
        s.open_billing(BillingIntent::Hours("vm".into()), None, cx)
    });
    h.wait(|s| {
        !s.plan_page.snapshot.loading && s.plan_page.controller.operations_loaded == Some(true)
    });
    h.f.draw();
    assert!(h.f.cx.debug_bounds("billing-compare").is_some());
    set_machine_space(&mut h, "other");
    h.f.draw();
    assert!(h.f.cx.debug_bounds("billing-compare").is_none());
    assert!(h.requests("add-ons/hours").is_empty());
}
#[test]
fn retired_storage_is_cancel_only_and_rechecks_owner_before_the_second_click() {
    let mut h = fixture();
    h.f.surface.update(&mut h.f.cx,|s,cx|{
        let snap=&mut s.plan_page.snapshot;
        snap.summary.as_mut().unwrap().add_ons=Some(serde_json::from_value(json!([{"add_on_id":"storage_10gb","quantity":2,"cancel_at_period_end":false,"status":"active"}])).unwrap());
        snap.catalog_unavailable=true;
        s.stop_legacy("storage_10gb",cx);
        s.plan_page.snapshot.can_manage_billing=Some(false);
        s.stop_legacy("storage_10gb",cx);
    });
    h.f.cx.run_until_parked();
    assert!(h.requests("add-ons/storage_10gb").is_empty());
    h.enqueue("add-ons/storage_10gb",Ok(json!({"org_id":"o1","add_on_id":"storage_10gb","current_quantity":2,"target_quantity":0,"monthly_amount_cents":0,"currency":"USD","outcome":"pending_provider_confirmation","effective":"next_period"})));
    h.f.surface.update(&mut h.f.cx, |s, cx| {
        s.plan_page.snapshot.can_manage_billing = Some(true);
        s.stop_legacy("storage_10gb", cx);
    });
    h.wait(|s| !s.plan_page.controller.acting);
    assert_eq!(
        h.requests("add-ons/storage_10gb")[0].body,
        Some(json!({"quantity":0}))
    );
    assert!(h.f.cx.opened_url().is_none());
}
#[test]
fn keep_plan_never_cancels_and_stop_requires_a_second_click() {
    let mut h = fixture();
    let open = |h: &mut BillingFixture| {
        h.f.surface.update(&mut h.f.cx, |s, cx| {
            s.open_billing(BillingIntent::Stop, None, cx)
        })
    };
    open(&mut h);
    click(&mut h, "billing-keep");
    assert!(h.requests("subscription/cancel").is_empty());
    h.enqueue(
        "subscription/cancel",
        Ok(json!({"cancel_at_period_end":true})),
    );
    open(&mut h);
    click(&mut h, "billing-stop");
    h.wait(|s| !s.plan_page.controller.acting);
    assert_eq!(h.requests("subscription/cancel").len(), 1);
    assert!(h.requests("portal").is_empty());
}
