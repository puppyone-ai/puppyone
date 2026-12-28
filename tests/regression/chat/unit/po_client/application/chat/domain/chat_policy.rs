use super::*;
use crate::agent::contract::dto::{RuntimeInspection, SessionMetadata};
use core::prelude::v1::test;
use serde_json::json;
use std::collections::HashMap;

#[test]
fn permission_picker_does_not_restore_an_approval_override_from_preferences() {
    use crate::agent::contract::session_port::permission;
    let state = AgentControllerState {
        selected_runtime_id: Some("agent".into()),
        inspection: Some(
            serde_json::from_value(json!({
                "selectedRuntimeId": "agent",
                "modes": [{"id": permission::ACCEPT_EDITS}]
            }))
            .unwrap(),
        ),
        ..Default::default()
    };
    let routing = AgentRouting {
        preferred_runtime_id: state.selected_runtime_id.clone(),
        preferred_route: AgentRoutePreference {
            mode: Some(permission::ACCEPT_EDITS.into()),
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(pending_preferences(&state, &[], &routing).ready());
}

#[test]
fn a_preference_applies_only_to_its_session_less_runtime() {
    let mut state = AgentControllerState {
            selected_runtime_id: Some("codex".into()),
            selected_model: Some("codex/a".into()),
            inspection: Some(
                serde_json::from_value::<RuntimeInspection>(json!({
                    "selectedRuntimeId": "codex",
                    "models": [{ "model": "codex/a" }, { "model": "codex/b", "variants": ["low", "high"] }],
                    "modes": [{ "id": "plan" }],
                }))
                .unwrap(),
            ),
            ..Default::default()
        };
    let models = state.inspection.as_ref().unwrap().models.clone();
    let mut routing = AgentRouting {
        preferred_runtime_id: Some("codex".into()),
        restore_session_id: None,
        preferred_route: AgentRoutePreference {
            model_id: Some("codex/b".into()),
            effort: Some("high".into()),
            mode: Some("plan".into()),
            ..Default::default()
        },
    };
    let pending = pending_preferences(&state, &models, &routing);
    assert!(pending.model && pending.mode && !pending.effort);
    state.selected_model = Some("codex/b".into());
    let pending = pending_preferences(&state, &models, &routing);
    assert!(!pending.model && pending.effort);
    let other = AgentRouting {
        preferred_runtime_id: Some("claude".into()),
        ..routing.clone()
    };
    let elsewhere = pending_preferences(&state, &models, &other);
    assert!(elsewhere.ready(), "another runtime's route is not applied");
    state.session = Some(SessionMetadata {
        id: "s".into(),
        ..Default::default()
    });
    assert!(pending_preferences(&state, &models, &routing).ready());
    routing.restore_session_id = Some("other".into());
    assert!(pending_preferences(&state, &models, &routing).ready());
    routing.restore_session_id = Some("s".into());
    let restored = pending_preferences(&state, &models, &routing);
    assert!(restored.mode && restored.effort);
}

fn model(connection: &str, id: &str) -> Model {
    Model {
        model: format!("{connection}/{id}"),
        id: id.into(),
        connection_id: Some(connection.into()),
        display_name: id.into(),
        ..Model::default()
    }
}

fn snapshot(managed: Option<ManagedCompute>) -> ComputeSnapshot {
    ComputeSnapshot {
        revision: "r1".into(),
        sources: HashMap::from([
            ("mc_own".to_string(), "local"),
            ("mc_paid".to_string(), "managed"),
        ]),
        managed,
    }
}

fn managed(signed_in: bool, available: bool, reason: &'static str) -> Option<ManagedCompute> {
    Some(ManagedCompute {
        signed_in,
        available,
        reason,
        ..Default::default()
    })
}

#[test]
fn without_payments_only_own_connections_are_routes() {
    let models = [model("mc_own", "qwen"), model("mc_paid", "gpt")];
    let snapshot = snapshot(None);
    let ready = derive_compute(Some(&snapshot), &models, false, Some("mc_own/qwen"), false);
    assert!(ready.ready);
    assert_eq!(ready.offered.len(), 1);
    assert_eq!(ready.source, "local");
    assert_eq!(ready.access_required, None);
    let paid = derive_compute(Some(&snapshot), &models, false, Some("mc_paid/gpt"), false);
    assert!(paid.own_compute_only);
    let none = derive_compute(Some(&snapshot), &[], false, None, true);
    assert_eq!(none.access_required, Some("compute-setup-required"));
    assert!(none.setup_prompt);
    assert!(!none.ready);
}

#[test]
fn paid_compute_needs_a_signed_in_account_with_credit() {
    let models = [model("mc_paid", "gpt")];
    let signed_out = snapshot(managed(false, false, "sign-in-required"));
    let view = derive_compute(Some(&signed_out), &models, true, Some("mc_paid/gpt"), true);
    assert!(!view.ready);
    assert_eq!(view.access_required, Some("sign-in-required"));
    assert!(view.paid_prompt);
    let ready = snapshot(managed(true, true, "ready"));
    let view = derive_compute(Some(&ready), &models, true, Some("mc_paid/gpt"), false);
    assert!(view.ready);
    assert!(!view.show_picker);
    let loading = derive_compute(None, &models, true, None, false);
    assert_eq!(loading.access_required, Some("loading"));
}

#[test]
fn the_first_summary_asks_for_nothing() {
    let snapshot = snapshot(managed(false, false, "sign-in-required"));
    let view = derive_compute(Some(&snapshot), &[], true, None, false);
    assert_eq!(view.source, "managed");
    assert!(!view.ready && !view.show_picker && !view.paid_prompt && !view.setup_prompt);
}

#[test]
fn every_ready_own_route_is_offered_and_a_chosen_one_is_ready() {
    let models = [model("mc_own", "llama"), model("mc_api", "cloud-model")];
    let mut snapshot = snapshot(managed(false, false, "sign-in-required"));
    snapshot.sources.insert("mc_api".into(), "api");
    let choosing = derive_compute(Some(&snapshot), &models, true, None, false);
    assert_eq!(choosing.offered.len(), 2);
    assert!(choosing.show_picker && !choosing.ready && !choosing.paid_prompt);
    let restored = derive_compute(Some(&snapshot), &models, true, Some("mc_own/llama"), false);
    assert!(restored.ready);
    assert_eq!(restored.source, "local");
    assert_eq!(restored.access_required, None);
}

#[test]
fn a_signed_in_account_awaiting_its_model_is_connecting() {
    for (reason, available) in [("loading", false), ("ready", true)] {
        let snapshot = snapshot(managed(true, available, reason));
        let view = derive_compute(Some(&snapshot), &[], true, None, true);
        assert!(
            view.connecting && view.paid_prompt && !view.ready,
            "{reason}"
        );
        assert_eq!(view.access_required, Some("loading"), "{reason}");
    }
}

#[test]
fn paid_compute_is_blocked_without_credit_and_never_offers_a_choice() {
    let models = [model("mc_paid", "gpt")];
    let empty = snapshot(managed(true, false, "insufficient-credit"));
    let blocked = derive_compute(Some(&empty), &models, true, Some("mc_paid/gpt"), true);
    assert!(!blocked.ready && blocked.paid_prompt && !blocked.connecting);
    assert_eq!(blocked.access_required, Some("insufficient-credit"));
    let funded = snapshot(managed(true, true, "ready"));
    for selected in [None, Some("mc_paid/gpt")] {
        let view = derive_compute(Some(&funded), &models, true, selected, false);
        assert!(!view.show_picker && !view.paid_prompt);
        assert_eq!(view.ready, selected.is_some());
    }
}
