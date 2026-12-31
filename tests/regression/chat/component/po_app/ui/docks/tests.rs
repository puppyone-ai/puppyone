//! Controls for pending approvals and questions.
use super::*;
use core::prelude::v1::test;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

fn approval(fields: Value) -> Approval {
    let mut value = json!({"requestId": "req-1", "turnId": "turn-1", "itemId": "item-1", "kind": "command",
        "title": "Run npm test", "command": null, "cwd": null, "commandActions": [], "networkApprovalContext": null,
        "grantRoot": null, "policyChangeRequested": false, "reason": null,
        "availableDecisions": ["accept", "decline", "cancel"], "sequence": 1});
    for (key, field) in fields.as_object().unwrap() {
        value[key] = field.clone();
    }
    serde_json::from_value(value).unwrap()
}

#[path = "question_tests.rs"]
mod questions;

type Decisions = Rc<RefCell<Vec<&'static str>>>;

fn setup(cx: &mut TestAppContext) -> (Entity<DocksView>, Decisions, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let (view, cx) = cx.add_window_view(|_, _| DocksView::new(super::super::CHAT_COLUMN_MAX));
    let decisions: Decisions = Rc::default();
    let log = decisions.clone();
    view.update(cx, |_, cx| {
        cx.subscribe(&cx.entity(), move |view, _, event: &DockEvent, _| {
            if let DockEvent::Approve { seen, decision } = event {
                assert!(seen.matches_approval(&view.data.approvals[view.approval_index]));
                log.borrow_mut().push(decision);
            }
        })
        .detach()
    });
    (view, decisions, cx)
}

fn show(
    view: &Entity<DocksView>,
    cx: &mut VisualTestContext,
    approval: Approval,
    approvals: usize,
    resolving: bool,
) {
    view.update(cx, |v, cx| {
        v.set_input(
            DocksInput {
                approvals: (0..approvals)
                    .map(|i| {
                        let mut request = approval.clone();
                        if i > 0 {
                            request.request_id = format!("queued-{i}");
                        }
                        Arc::new(request)
                    })
                    .collect(),
                approval_resolving: resolving,
                runtime_label: "Codex".into(),
                ..Default::default()
            },
            cx,
        )
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui::test]
fn advancing_the_queue_starts_at_the_new_scope_not_the_previous_scroll_offset(
    cx: &mut TestAppContext,
) {
    let (view, _, cx) = setup(cx);
    let first = approval(json!({"command": "review\n".repeat(60)}));
    show(&view, cx, first.clone(), 2, false);
    toggle(cx);
    view.update(cx, |v, _| {
        v.approval_scroll.set_offset(point(px(0.), px(-80.)))
    });
    show(&view, cx, first, 2, true);
    view.update(cx, |v, _| assert!(v.approval_scroll.offset().y < px(0.)));
    let next = approval(json!({"requestId": "next", "command": "another scope\n".repeat(60)}));
    show(&view, cx, next, 1, false);
    view.update(cx, |v, _| assert_eq!(v.approval_scroll.offset().y, px(0.)));
}

#[gpui::test]
fn reissuing_an_approval_collapses_and_resets_its_predecessors_details(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let first = approval(json!({"command": "review\n".repeat(60)}));
    show(&view, cx, first, 1, false);
    toggle(cx);
    view.update(cx, |v, cx| {
        assert!(v.approval_expanded);
        v.approval_scroll.set_offset(point(px(0.), px(-80.)));
        assert!(v.approval_scroll.offset().y < px(0.));
        let mut next = v.data.clone();
        Arc::make_mut(&mut next.approvals[0]).sequence += 1;
        v.set_input(next, cx);
        assert!(!v.approval_expanded);
        assert_eq!(v.approval_scroll.offset().y, px(0.));
    });
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn toggle(cx: &mut VisualTestContext) {
    let at = cx.debug_bounds("agent-approval-toggle").unwrap().center();
    cx.simulate_click(at, Modifiers::default());
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn press(cx: &mut VisualTestContext, decision: &str) {
    let at = cx
        .debug_bounds(leak(format!("agent-approval:{decision}")))
        .unwrap()
        .center();
    cx.simulate_click(at, Modifiers::default());
}

/// `disables approval actions while a decision is resolving`; `keeps
/// approval copy concise and preserves every provider decision`; `shows the
/// queue count instead of a redundant waiting label`; `renders material
/// network and filesystem approval scope`.
#[gpui::test]
fn the_approval_dock_offers_every_decision_once_and_states_its_scope(cx: &mut TestAppContext) {
    let (view, decisions, cx) = setup(cx);
    show(
        &view,
        cx,
        approval(json!({"command": "npm test", "cwd": "/workspace"})),
        1,
        true,
    );
    assert!(
        cx.debug_bounds("agent-approval-status:Submitting…")
            .is_some()
    );
    for decision in ["decline", "accept"] {
        press(cx, decision);
    }
    assert!(decisions.borrow().is_empty(), "nothing while resolving");
    let repeated = "Web search: early collaborative editor launch history";
    show(
        &view,
        cx,
        approval(
            json!({"requestId": "req-search", "title": repeated, "reason": format!("  {repeated}  "),
            "availableDecisions": ["accept", "acceptForSession", "decline", "cancel"]}),
        ),
        1,
        false,
    );
    assert!(
        cx.debug_bounds(leak(format!("agent-approval-title:{repeated}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(leak(format!("agent-approval-detail:{repeated}")))
            .is_none(),
        "a reason that repeats the title is not shown twice"
    );
    assert!(
        cx.debug_bounds("agent-approval-status:Needs your approval")
            .is_none()
    );
    for decision in ["decline", "acceptForSession", "accept"] {
        press(cx, decision);
    }
    assert_eq!(
        *decisions.borrow(),
        ["decline", "acceptForSession", "accept"]
    );
    show(
        &view,
        cx,
        approval(json!({"requestId": "req-queue", "title": "Search the web"})),
        3,
        false,
    );
    assert!(cx.debug_bounds("agent-approval-status:1 / 3").is_some());
    assert!(cx.debug_bounds("agent-approval:acceptForSession").is_none());
    show(
        &view,
        cx,
        approval(
            json!({"requestId": "req-network", "title": "Allow network access", "cwd": "/workspace",
            "networkApprovalContext": {"host": "registry.npmjs.org:443", "protocol": "https"},
            "grantRoot": "/workspace/generated", "policyChangeRequested": true, "reason": "Download a package"}),
        ),
        1,
        false,
    );
    for detail in [
        "https://registry.npmjs.org:443",
        "/workspace/generated",
        "Download a package",
    ] {
        assert!(
            cx.debug_bounds(leak(format!("agent-approval-detail:{detail}")))
                .is_some(),
            "{detail}"
        );
    }
    let policy = crate::localization::tf(
        "agent.approval.policyNote",
        &[(
            "agent",
            crate::localization::Arg::Text(crate::localization::bidi_isolate("Codex")),
        )],
    );
    assert!(policy.contains("reusable policy change"));
    assert!(
        cx.debug_bounds(leak(format!("agent-approval-detail:{policy}")))
            .is_some()
    );
}

#[gpui::test]
fn title_only_script_stays_compact_and_copies_verbatim_at_narrow_width(cx: &mut TestAppContext) {
    let (view, decisions, cx) = setup(cx);
    view.update(cx, |v, cx| v.set_column(330., cx));
    let script = format!(
        "python3 - <<'EOF'\n{}EOF\n",
        "    print('例子')\n".repeat(60)
    );
    for fields in [
        json!({"title": script, "cwd": "/projects/calendar"}),
        json!({"title": &script[..script.find("例子").unwrap()], "reason": script, "cwd": "/projects/calendar"}),
        json!({"title": "Bash", "reason": script, "command": script, "cwd": "/projects/calendar"}),
    ] {
        show(&view, cx, approval(fields), 3, false);
        let compact = cx.debug_bounds("agent-approval-dock").unwrap();
        assert!(compact.size.height < px(190.), "{compact:?}");
        assert!(
            cx.debug_bounds("agent-approval-title:Run this Python script?")
                .is_some()
        );
        assert!(cx.debug_bounds("agent-approval-content").is_none());
        assert!(compact.contains(&cx.debug_bounds("agent-approval:accept").unwrap().center()));
        toggle(cx);
        let card = cx.debug_bounds("agent-approval-dock").unwrap();
        let content = cx.debug_bounds("agent-approval-content").unwrap();
        assert!(
            content.size.height > px(50.) && card.size.height < px(360.),
            "{card:?} {content:?}"
        );
        let copy = cx.debug_bounds("agent-approval-copy").unwrap().center();
        cx.simulate_click(copy, Modifiers::default());
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some(script.as_str())
        );
        toggle(cx);
        assert_eq!(cx.debug_bounds("agent-approval-dock").unwrap(), compact);
    }
    assert!(decisions.borrow().is_empty());
}

#[gpui::test]
fn approval_selection_follows_the_request_through_reordering_and_changed_content(
    cx: &mut TestAppContext,
) {
    let (view, decisions, cx) = setup(cx);
    let first = Arc::new(approval(json!({"command":"first"})));
    let second = Arc::new(approval(json!({"requestId":"req-2", "command":"second"})));
    let draw = |cx: &mut VisualTestContext, approvals| {
        view.update(cx, |v, cx| {
            v.set_input(
                DocksInput {
                    approvals,
                    ..Default::default()
                },
                cx,
            )
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
    };
    draw(cx, vec![first.clone(), second.clone()]);
    let next = cx.debug_bounds("agent-approval-next").unwrap().center();
    cx.simulate_click(next, Modifiers::default());
    toggle(cx);
    draw(cx, vec![second.clone(), first.clone()]);
    assert!(cx.debug_bounds("agent-approval-status:1 / 2").is_some());
    assert!(cx.debug_bounds("agent-approval-content").is_some());
    let changed = Arc::new(approval(
        json!({"requestId":"req-2", "command":"updated", "replyStatus":"dispatching"}),
    ));
    draw(cx, vec![first, changed]);
    assert!(
        cx.debug_bounds("agent-approval-status:Submitting…")
            .is_some()
    );
    assert!(cx.debug_bounds("agent-approval-content").is_none());
    press(cx, "accept");
    assert!(decisions.borrow().is_empty());
}

#[gpui::test]
fn oversized_single_line_and_distinct_reason_do_not_change_the_collapsed_height(
    cx: &mut TestAppContext,
) {
    let (view, _, cx) = setup(cx);
    view.update(cx, |v, cx| v.set_column(320., cx));
    let reason = "Read the first 12 rows";
    let mut height = None;
    for cmd in ["head -n 12 data.csv".to_string(), "x".repeat(6000)] {
        show(
            &view,
            cx,
            approval(
                json!({"command":cmd,"reason":reason,"title":"Run command","cwd":"/projects/calendar"}),
            ),
            1,
            false,
        );
        assert!(
            cx.debug_bounds("agent-approval-detail:Read the first 12 rows")
                .is_some()
        );
        let collapsed = cx.debug_bounds("agent-approval-dock").unwrap();
        assert_eq!(
            *height.get_or_insert(collapsed.size.height),
            collapsed.size.height
        );
        toggle(cx);
        let card = cx.debug_bounds("agent-approval-dock").unwrap();
        assert!(card.contains(&cx.debug_bounds("agent-approval:accept").unwrap().center()));
        assert!(card.size.height <= px(360.));
        let copy = cx.debug_bounds("agent-approval-copy").unwrap().center();
        cx.simulate_click(copy, Modifiers::default());
        assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some(cmd));
        toggle(cx);
    }
}

#[gpui::test]
fn a_large_scope_cannot_push_the_decisions_off_the_card(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    view.update(cx, |v, cx| v.set_column(330., cx));
    let actions: Vec<_> = (0..40)
        .map(|i| json!({"type":"read","path":format!("file-{i}")}))
        .collect();
    show(
        &view,
        cx,
        approval(json!({
            "commandActions":actions, "policyChangeRequested":true, "title":"Read project files",
            "grantRoot":"/workspace/generated", "cwd":"/workspace",
            "availableDecisions":["accept","acceptForSession","decline"]
        })),
        1,
        false,
    );
    let card = cx.debug_bounds("agent-approval-dock").unwrap();
    assert!(card.size.height <= px(360.), "{card:?}");
    for action in [
        "agent-approval:decline",
        "agent-approval:acceptForSession",
        "agent-approval:accept",
    ] {
        let button = cx.debug_bounds(action).unwrap();
        assert!(card.contains(&button.center()), "{card:?} {button:?}");
    }
    let viewport = cx.debug_bounds("agent-approval-scope").unwrap();
    cx.simulate_event(gpui::ScrollWheelEvent {
        position: viewport.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-5000.))),
        ..Default::default()
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let last = cx
        .debug_bounds("agent-approval-detail:• read: file-39")
        .unwrap();
    assert!(viewport.contains(&last.center()), "{last:?} {viewport:?}");
}

#[gpui::test]
fn a_directory_wraps_before_the_approval_actions(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    view.update(cx, |v, cx| v.set_column(372., cx));
    show(
        &view,
        cx,
        approval(json!({
            "title":"Run rg -n padding src", "command":"rg -n padding src",
            "reason":"Search the project for padding declarations", "cwd":"/reference/project",
            "availableDecisions":["accept","acceptForSession","decline"]
        })),
        1,
        false,
    );
    assert!(
        cx.debug_bounds("agent-approval-title:Run this command?")
            .is_some()
    );
    let deny = cx.debug_bounds("agent-approval:decline").unwrap();
    let session = cx.debug_bounds("agent-approval:acceptForSession").unwrap();
    let once = cx.debug_bounds("agent-approval:accept").unwrap();
    assert_eq!(deny.top(), session.top());
    assert_eq!(deny.top(), once.top());
    assert!(deny.right() <= session.left() && session.right() <= once.left());
}
