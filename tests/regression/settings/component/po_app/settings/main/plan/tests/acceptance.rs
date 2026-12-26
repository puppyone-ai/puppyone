//! Plan as redesigned on 2026-11-19 (the frozen TS planSubscription cases
//! where the redesign keeps their meaning), through actual GPUI rendering
//! and pointer dispatch, without a browser or live billing service.
use super::*;
use crate::features::settings::{Page, PreferencesStore};
use crate::test_support::RecordingText;
use po_client::cloud_access::{
    billing::{Summary, Usage},
    pricing::PlanHolding,
};
use core::prelude::v1::test;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone)]
enum Content {
    Page,
    Current(PlanHolding),
    Scheduled(PlanHolding, std::rc::Rc<std::cell::Cell<u32>>),
}
struct PageHarness {
    surface: Entity<SettingsWorkspaceSurface>,
    content: Content,
}
impl Render for PageHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::ui::appearance::ActiveAppearance;
        let content = self.content.clone();
        div()
            .w_full()
            .h_full()
            .child(self.surface.update(cx, |s, cx| {
                let t = cx.palette();
                match content {
                    Content::Page if s.billing_prompt.is_some() => s.billing_dialog(window, cx),
                    Content::Page => s.plan(t, cx),
                    Content::Current(ref holding) | Content::Scheduled(ref holding, _) => {
                        let catalog = pricing::resolve_catalog(None);
                        let plan = catalog
                            .plans
                            .iter()
                            .find(|p| p.id.key() == holding.plan_id)
                            .unwrap();
                        let notices = if let Content::Scheduled(_, ref calls) = content {
                            let calls = calls.clone();
                            let keep = Button::new("keep-plan-fixture")
                                .label("Keep current plan")
                                .on_click(move |_, _, _| calls.set(calls.get() + 1))
                                .into_any_element();
                            vec![s.scheduled_notice(holding, Some(keep), t)]
                        } else {
                            vec![]
                        };
                        s.current_plan(plan, holding, false, vec![], notices, None, t)
                    }
                }
            }))
    }
}
struct Fixture {
    cx: VisualTestContext,
    surface: Entity<SettingsWorkspaceSurface>,
    text: Arc<RecordingText>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.cx.cx.quit();
    }
}
impl Fixture {
    fn mount(
        content: Content,
        usage: Option<Usage>,
        signed_in: bool,
        error: bool,
        restoring: bool,
    ) -> Self {
        Self::mount_responding(content, usage, signed_in, error, restoring, None)
    }
    fn mount_responding(
        content: Content,
        usage: Option<Usage>,
        signed_in: bool,
        error: bool,
        restoring: bool,
        responder: Option<po_client::cloud_access::account::Responder>,
    ) -> Self {
        let text = Arc::new(RecordingText::default());
        let mut app =
            TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text.clone());
        app.executor().allow_parking();
        crate::localization::set_current("en");
        let (broker, browser) = if signed_in {
            po_client::cloud_access::account::responding_account_fixture(responder.unwrap_or_else(||Arc::new(|request| {
                if request.path.ends_with("/organizations/") {
                    Ok(
                        json!([{"id":"o1","name":"Space","is_default":true,"can_create_projects":true,"role":"owner"}]),
                    )
                } else {
                    Err(po_client::cloud_access::account::Error::Unavailable)
                }
            })))
        } else {
            let (broker, browser, _control) = po_client::cloud_access::account::sign_in_fixture();
            (broker, browser)
        };
        let account = app.update(|cx| {
            gpui_kit::init(cx);
            crate::features::cloud::account::install_fixture(broker, browser, cx)
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            app.run_until_parked();
            let ready = app.update(|cx| {
                crate::features::cloud::account::status(cx)
                    == Some(if signed_in {
                        po_client::cloud_access::account::Status::Authenticated
                    } else {
                        po_client::cloud_access::account::Status::SignedOut
                    })
            });
            if ready {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "fixture authentication did not settle"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        if signed_in {
            let spaces = app.update(crate::features::cloud::global_machines);
            spaces.update(&mut app, |s, cx| s.ensure(true, true, false, cx));
            loop {
                app.run_until_parked();
                if spaces.read_with(&app, |s, _| s.organizations().len()) == 1 {
                    break;
                }
                assert!(Instant::now() < deadline, "fixture space did not settle");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        if restoring {
            account.update(&mut app, |a, _| {
                a.snapshot.as_mut().unwrap().status =
                    po_client::cloud_access::account::Status::Restoring
            });
        }
        let (window, surface) = app.update(|cx| {
            let mut surface = None;
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds {
                            origin: Point::default(),
                            size: size(px(1200.), px(1800.)),
                        })),
                        ..Default::default()
                    },
                    |w, cx| {
                        let prefs = cx.new(|_| {
                            let mut p = PreferencesStore::memory();
                            p.state.experimental.payments = true;
                            p.state.experimental.cloud_workspace = true;
                            p
                        });
                        let s = cx.new(|cx| {
                            let mut s = SettingsWorkspaceSurface::new(prefs, w, cx);
                            s.page = Page::Plan;
                            s.plan_page.snapshot.usage = usage;
                            s.plan_page.snapshot.error = error;
                            s.plan_page.snapshot.loading = false;
                            s
                        });
                        surface = Some(s.clone());
                        let view = cx.new(|cx| {
                            cx.observe(&s, |_, _, cx| cx.notify()).detach();
                            PageHarness {
                                surface: s,
                                content,
                            }
                        });
                        cx.new(|cx| gpui_kit::base::Root::new(view, w, cx))
                    },
                )
                .unwrap();
            (window, surface.unwrap())
        });
        let mut f = Self {
            cx: VisualTestContext::from_window(window.into(), &app),
            surface,
            text,
        };
        f.draw();
        f
    }
    fn draw(&mut self) {
        self.cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    }
    fn strings(&self) -> Vec<String> {
        self.text.0.lock().unwrap().clone()
    }
    fn contains(&self, expected: &str) {
        let actual = self.strings();
        assert!(
            actual.iter().any(|s| s == expected),
            "missing {expected:?}: {actual:?}"
        );
    }
    fn excludes(&self, forbidden: &str) {
        assert!(
            !self.strings().iter().any(|s| s.contains(forbidden)),
            "unexpected {forbidden}"
        );
    }
    fn buttons(&mut self) -> Vec<String> {
        self.cx.update(|w, _| {
            w.find_all_by_role(Role::Button)
                .iter()
                .filter_map(|n| n.label().map(str::to_owned))
                .collect()
        })
    }
    /// Only the leading run represents time still available.
    fn cells(&mut self, id: &'static str, remaining: usize) {
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        assert!(self.cx.debug_bounds(id).is_some(), "{id}");
        for i in 0..f::CELLS {
            let lit = leak(format!("{id}-remaining-{i}"));
            let empty = leak(format!("{id}-cell-{i}"));
            assert_eq!(self.cx.debug_bounds(lit).is_some(), i < remaining, "{lit}");
            assert_eq!(
                self.cx.debug_bounds(empty).is_some(),
                i >= remaining,
                "{empty}"
            );
        }
    }
    /// The plans listed, by their rows' names.
    fn rows(&mut self) -> Vec<String> {
        self.cx.update(|w, _| {
            ["plan-row-free", "plan-row-pro", "plan-row-team"]
                .into_iter()
                .filter(|id| w.try_find(*id).is_some())
                .map(|id| {
                    let row = w.find(id);
                    assert_eq!(row.role(), Some(Role::Group));
                    row.label().unwrap().to_owned()
                })
                .collect()
        })
    }
    // Headless TestWindow has no OS accessibility adapter. Kit observes the
    // actual painted elements' native write_a11y_info output; it supplies no
    // test-only labels or values and is a no-op in shipping builds.
    fn accessibility(&mut self) -> Vec<Value> {
        self.cx.update(|w, _| {
            w.elements().into_iter().map(|n| json!({
            "role":n.role().map(|r|format!("{r:?}")), "label":n.label(),
            "numeric_value":n.numeric_value(), "min_numeric_value":n.min_numeric_value(),
            "max_numeric_value":n.max_numeric_value()
        })).collect()
        })
    }
    fn meters(&mut self) -> Vec<Value> {
        self.accessibility()
            .into_iter()
            .filter(|n| n["role"] == "ProgressIndicator")
            .collect()
    }
}
fn usage(used: u64, total: u64, reserved: u64, storage: u64) -> Usage {
    serde_json::from_value(json!({"runtime":{"org_id":"o1","allowance":{"granted_units":total,"consumed_units":used,"reserved_units":reserved,"unit_seconds":60}},"storage":{"logical_bytes":storage,"limit_bytes":10000000000u64}})).unwrap()
}
fn holding() -> PlanHolding {
    let summary: Summary = serde_json::from_value(
        json!({"org_id":"o1","plan_id":"team_v2","seat_quantity":1,"status":"active"}),
    )
    .unwrap();
    pricing::resolve_holding(Some(&summary), None)
}
#[test]
fn signed_out_plan_renders_comparable_prices_and_routes_every_offer_to_account() {
    let forbidden = regex::Regex::new(
        r"(?i)\bvCPU\b|\bGPU\b|\bRAM\b|\bcores?\b|\bVM\b|virtual machine|\binstance\b|\bunits?\b",
    )
    .unwrap();
    for plan in ["free", "pro", "team"] {
        let mut f = Fixture::mount(Content::Page, None, false, false, false);
        // Every plan with one price, saying what it gives; the two paid
        // plans side by side as tiles, Team only by what it adds to
        // Pro, and Free as a row.
        for expected in [
            "All plans",
            "Free",
            "Pro",
            "Team",
            "$0",
            "$20",
            "$40",
            "per person / month",
            "5 h a month, 1 cloud computer",
            "40 computer hours a month",
            "5 cloud computers",
            "1 GB per file",
            "20 cloud computers each",
            "100 computer hours per person a month",
            "Members and roles",
            "Everything in Pro",
            "1 year of history",
            "Activity log",
        ] {
            f.contains(expected);
        }
        assert_eq!(f.rows(), ["Free", "Pro", "Team"]);
        assert_eq!(f.buttons(), ["Sign in to choose"; 3]);
        assert!(f.strings().iter().any(|s| {
            s.contains("Computer hours count the time your cloud computers are on")
                && s.contains("AI model costs are separate")
        }));
        assert!(!forbidden.is_match(&f.strings().join("\n")));
        f.excludes("Current plan");
        f.cx.update(|w, cx| w.click(SharedString::from(format!("plan-sign-in-{plan}")), cx));
        assert_eq!(f.surface.read_with(&f.cx, |s, _| s.page), Page::Account);
    }
}
#[test]
fn signed_in_and_restoring_pages_keep_loading_without_offering_sign_in_or_free() {
    for (signed_in, restoring) in [(true, false), (false, true)] {
        let mut f = Fixture::mount(Content::Page, None, signed_in, false, restoring);
        assert!(f.cx.debug_bounds("plan-loading").is_some());
        f.cells("plan-hours-meter", 0);
        assert!(f.cx.debug_bounds("plan-storage-meter").is_none());
        f.contains("Cloud computer hours");
        f.excludes("Storage");
        f.excludes("Free");
        f.excludes("Sign in to choose");
        assert!(f.buttons().is_empty());
        assert!(f.accessibility().iter().any(|n| n["role"] == "Status"
            && n["label"] == crate::localization::t("common.status.loading")));
        assert!(f.meters().is_empty());
    }
}
#[test]
fn failed_signed_in_read_offers_retry_and_prices_without_inventing_current_plan() {
    let mut f = Fixture::mount(Content::Page, None, true, true, false);
    assert!(f.cx.debug_bounds("plan-loading").is_none());
    f.contains("$20");
    f.contains("per person / month");
    assert_eq!(f.rows(), ["Free", "Pro", "Team"]);
    f.excludes("Sign in to choose");
    assert_eq!(f.buttons(), ["Retry"]);
    f.excludes("Current plan");
    assert!(f.accessibility().iter().any(|n| n["role"] == "Alert"));
    assert!(!f.accessibility().iter().any(|n| n["role"] == "Status"));
    assert!(
        f.surface
            .read_with(&f.cx, |s, _| s.plan_page.snapshot.summary.is_none())
    );
    let epoch = f.surface.read_with(&f.cx, |s, _| s.plan_page.epoch);
    f.cx.update(|w, cx| w.click("plan-load-retry", cx));
    assert_eq!(
        f.surface.read_with(&f.cx, |s, _| s.plan_page.epoch),
        epoch + 1
    );
}
#[test]
fn current_plan_shows_remaining_hours_even_when_storage_is_full() {
    for (used, left, count, percent) in [
        (0, "40 h left", 40, 100.),
        (1920, "8 h left", 8, 20.),
        (2399, "<0.1 h left", 1, 1. / 60. / 40. * 100.),
        (2400, "0 h left", 0, 0.),
        (2401, "0 h left", 0, 0.),
    ] {
        let mut f = Fixture::mount(
            Content::Current(holding()),
            Some(usage(used, 2400, 0, 10000000000)),
            false,
            false,
            false,
        );
        f.contains("Pro");
        f.contains("40 h total");
        f.contains(left);
        f.cells("plan-hours-meter", count);
        let value = f.cx.debug_bounds("plan-hours-meter-left").unwrap();
        let meter = f.cx.debug_bounds("plan-hours-meter").unwrap();
        assert!(value.size.width > px(0.) && value.bottom() <= meter.top());
        assert!((value.right() - meter.right()).abs() <= px(1.));
        assert!(f.cx.debug_bounds("plan-storage-meter").is_none());
        f.excludes("Storage");
        f.excludes("Free up space");
        let meters = f.meters();
        assert_eq!(meters.len(), 1);
        assert_eq!(meters[0]["label"], "Cloud computer hours");
        assert_eq!(meters[0]["numeric_value"], percent);
        assert_eq!(meters[0]["min_numeric_value"], 0.0);
        assert_eq!(meters[0]["max_numeric_value"], 100.0);
    }
}
#[test]
fn actual_usage_text_distinguishes_reserved_legacy_empty_and_missing_readings() {
    let legacy = |used, total, available, reserved| {
        serde_json::from_value(json!({"runtime":{"org_id":"o1","granted_units":total,"consumed_units":used,"available_units":available,"reserved_units":reserved,"postpaid_available_units":0,"postpaid_consumed_units":0,"buckets":[]},"storage":{"logical_bytes":0,"limit_bytes":1000000000}})).unwrap()
    };
    for (reading, value, left, note, cells, percent) in [
        (
            Some(usage(1200, 2400, 60, 1000000000)),
            "40 h total",
            "19 h left",
            Some("1 h in progress"),
            19,
            Some(47.5),
        ),
        (Some(legacy(0, 0, 0, 0)), "—", "—", None, 0, None),
        (
            Some(legacy(120, 300, 150, 30)),
            "5 h total",
            "2.5 h left",
            Some("0.5 h in progress"),
            20,
            Some(50.),
        ),
        (None, "—", "—", None, 0, None),
    ] {
        let mut f = Fixture::mount(Content::Current(holding()), reading, false, false, false);
        f.contains(value);
        f.contains(left);
        match note {
            Some(note) => f.contains(note),
            None => f.excludes("in progress"),
        }
        f.cells("plan-hours-meter", cells);
        let meters: Vec<_> = f
            .meters()
            .into_iter()
            .filter(|n| n["label"] == "Cloud computer hours")
            .collect();
        if let Some(percent) = percent {
            assert_eq!(meters.len(), 1);
            assert_eq!(meters[0]["numeric_value"], percent);
        } else {
            assert!(meters.is_empty());
        }
    }
}

#[test]
fn scheduled_changes_render_the_renewal_and_deliver_one_keep_action() {
    use po_client::cloud_access::pricing::Scheduled;
    for (current, next, seats, label) in [
        ("team", "team", 2, "2 people from Dec 8"),
        ("team", "pro", 1, "Pro from Dec 8"),
    ] {
        let mut held = holding();
        held.plan_id = current.into();
        held.seats = 3;
        held.scheduled = Some(Scheduled {
            plan_id: next.into(),
            seats,
            effective_at: "2026-12-08T12:00:00Z".into(),
        });
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut f = Fixture::mount(
            Content::Scheduled(held, calls.clone()),
            None,
            false,
            false,
            false,
        );
        f.contains("Scheduled change");
        f.contains(label);
        f.contains("3 people");
        f.cells("plan-hours-meter", 0);
        assert!(f.meters().is_empty());
        f.cx.update(|w, cx| w.click("keep-plan-fixture", cx));
        assert_eq!(calls.get(), 1);
    }
}

#[path = "controller.rs"]
mod controller_tests;
#[test]
fn computer_time_shows_by_kind_and_warns_when_a_running_computer_is_out_of_hours() {
    let mut reading = usage(1200, 2400, 0, 1000000000);
    reading.computers = serde_json::from_value(json!([
        {"computer_id": "wb-1", "kind": "computer.personal", "units": 90, "running": true, "state": "ok"},
        {"computer_id": "wb-2", "kind": "computer.project", "units": 30, "running": false}
    ]))
    .unwrap();
    let f = Fixture::mount(
        Content::Current(holding()),
        Some(reading.clone()),
        false,
        false,
        false,
    );
    f.contains("Personal computer 1.5 h · Shared computers 0.5 h");
    f.excludes("Out of computer hours");

    reading.computers[0].state = Some("exhausted".into());
    let f = Fixture::mount(
        Content::Current(holding()),
        Some(reading),
        false,
        false,
        false,
    );
    f.contains("Out of computer hours. Wait for the monthly reset.");

    // Servers that bill agents send no computers: no line.
    let f = Fixture::mount(
        Content::Current(holding()),
        Some(usage(1200, 2400, 0, 1000000000)),
        false,
        false,
        false,
    );
    f.excludes("Personal computer");
}
