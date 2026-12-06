//! Pure chat policy helpers shared between the L1 launcher and
//! [`crate::features::chat_session::UnifiedChatConversation`]:
//! routing preference resolution, model-connection compute derivation, and
//! [`AgentChatViewModel`] policy assembly.
use super::agent_chat_view_model::{
    AgentChatViewModel, AgentChatViewOptions, derive_agent_chat_runtime,
    derive_agent_chat_view_model,
};
use crate::agent::contract::dto::{Capability, Model, RuntimeInspection};
use crate::features::desktop_agent::application::agent_controller_state::AgentControllerState;
pub(crate) use crate::features::desktop_agent::infrastructure::compute::{
    ComputeSnapshot, ManagedCompute, current_compute_snapshot,
};
use crate::features::settings::AgentRoutePreference;
use gpui::App;

/// What the Workbench item passes in (`preferredRuntimeId`, `preferredRoute`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentRouting {
    pub preferred_runtime_id: Option<String>,
    pub preferred_route: AgentRoutePreference,
}

/// The preferences not yet applied to a session-less controller.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PendingPreferences {
    pub preferred_model_id: Option<String>,
    pub preferred_effort: Option<String>,
    pub model: bool,
    pub mode: bool,
    pub effort: bool,
}

impl PendingPreferences {
    /// `preferencesReady`.
    pub fn ready(&self) -> bool {
        !self.model && !self.mode && !self.effort
    }
}

fn some(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|v| !v.is_empty())
}

/// The pending flags (`modelPreferencePending`, …).
pub fn pending_preferences(
    state: &AgentControllerState,
    runtime_models: &[Model],
    routing: &AgentRouting,
) -> PendingPreferences {
    let route = &routing.preferred_route;
    let preferred_runtime = routing.preferred_runtime_id.as_deref();
    let selected_runtime = state.selected_runtime_id.as_deref();
    let inspection = state.inspection.as_ref();
    let same_runtime = selected_runtime.is_some() && selected_runtime == preferred_runtime;
    let preferred_model_id = some(&route.model_id).map(str::to_string);
    let model_available = preferred_model_id.as_deref().is_some_and(|model| {
        same_runtime
            && inspection.is_some_and(|i| {
                i.selected_runtime_id.as_deref() == selected_runtime
                    && i.models.iter().any(|m| m.model == model)
            })
    });
    let model = state.session.is_none()
        && model_available
        && state.selected_model.as_deref() != preferred_model_id.as_deref();
    let mode_available = some(&route.mode).is_some_and(|mode| {
        same_runtime && inspection.is_some_and(|i| i.mode_list().iter().any(|m| m.id == mode))
    });
    let mode = state.session.is_none()
        && mode_available
        && state.selected_mode.as_deref() != some(&route.mode);
    let selected_profile = runtime_models
        .iter()
        .find(|m| state.selected_model.as_deref() == Some(m.model.as_str()));
    let preferred_effort = some(&route.effort)
        .or(some(&route.variant))
        .map(str::to_string);
    let effort_available = preferred_effort.as_deref().is_some_and(|effort| {
        selected_profile.is_some_and(|profile| {
            profile
                .variants
                .as_deref()
                .is_some_and(|variants| variants.iter().any(|v| v == effort))
        })
    });
    let effort = state.session.is_none()
        && effort_available
        && state.selected_effort.as_deref() != preferred_effort.as_deref();
    PendingPreferences {
        preferred_model_id,
        preferred_effort,
        model,
        mode,
        effort,
    }
}

/// The compute dock's derived state.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputeView {
    pub ready: bool,
    /// `ComputeAccessRequired`.
    pub access_required: Option<&'static str>,
    pub offered: Vec<Model>,
    pub source: &'static str,
    pub own_compute_only: bool,
    pub show_picker: bool,
    pub setup_prompt: bool,
    pub paid_prompt: bool,
    pub connecting: bool,
    pub managed: Option<ManagedCompute>,
}

/// The compute dock's policy over `models` (the runtime's) and the snapshot.
pub fn derive_compute(
    snapshot: Option<&ComputeSnapshot>,
    models: &[Model],
    payments: bool,
    selected_model: Option<&str>,
    access_prompt: bool,
) -> ComputeView {
    let source_of = |model: &Model| {
        model
            .connection_id
            .as_deref()
            .and_then(|id| snapshot.and_then(|s| s.sources.get(id)).copied())
    };
    let ready_models: Vec<&Model> = models.iter().filter(|m| source_of(m).is_some()).collect();
    let is_managed = |model: &Model| source_of(model) == Some("managed");
    let current = ready_models
        .iter()
        .find(|m| selected_model == Some(m.model.as_str()));
    let selected = models
        .iter()
        .find(|m| selected_model == Some(m.model.as_str()));
    let current_connection = selected.and_then(source_of);
    let source = current_connection.unwrap_or(if payments { "managed" } else { "api" });
    let managed = if payments {
        snapshot.and_then(|s| s.managed.clone())
    } else {
        None
    };
    let own: Vec<Model> = ready_models
        .iter()
        .filter(|m| !is_managed(m))
        .map(|m| (*m).clone())
        .collect();
    let offered: Vec<Model> = if payments {
        ready_models.iter().map(|m| (*m).clone()).collect()
    } else {
        own
    };
    let own_compute_only = !payments && (source == "managed" || current_connection.is_none());
    let ready = current.is_some()
        && current_connection.is_some()
        && (source != "managed" || managed.as_ref().is_some_and(|m| m.available));
    let needs_managed_access = payments
        && source == "managed"
        && (selected_model.is_none() || current_connection == Some("managed"));
    let connecting = snapshot.is_none()
        || managed.as_ref().is_none_or(|m| {
            m.reason == "loading" || (m.signed_in && !ready && m.reason == "ready")
        });
    let paid_access = (needs_managed_access && !ready)
        .then(|| {
            if connecting {
                Some("loading")
            } else {
                managed
                    .as_ref()
                    .filter(|m| m.reason != "ready")
                    .map(|m| m.reason)
            }
        })
        .flatten();
    let setup_required = !payments && !ready && offered.is_empty();
    let access_required = paid_access.or(setup_required.then_some("compute-setup-required"));
    let show_picker =
        !offered.is_empty() && (source != "managed" || !offered.iter().any(is_managed));
    ComputeView {
        ready,
        access_required,
        source,
        own_compute_only,
        show_picker,
        setup_prompt: access_prompt && access_required == Some("compute-setup-required"),
        paid_prompt: access_prompt && needs_managed_access && !ready,
        connecting,
        offered,
        managed,
    }
}

/// Projects a [`RuntimeInspection`] for the L1 launcher's parameter controls:
/// for runtimes backed by `Capability::ModelConnections`, filters `models` to
/// the user's ready/allowed connections using the unified [`ComputeSnapshot`].
pub fn filter_launcher_inspection(
    inspection: &RuntimeInspection,
    payments: bool,
    selected_model: Option<&str>,
    cx: &App,
) -> RuntimeInspection {
    if !inspection.capability(Capability::ModelConnections) {
        return inspection.clone();
    }
    let snapshot = current_compute_snapshot(cx, false);
    let view = derive_compute(
        snapshot.as_ref(),
        &inspection.models,
        payments,
        selected_model,
        false,
    );
    let mut filtered = inspection.clone();
    filtered.models = view.offered;
    filtered
}

/// What a Local host chat adds to its view-model derivation.
pub struct ChatPolicy<'a> {
    pub hidden_runtime_ids: &'a [String],
    pub presented: bool,
    pub pending_connection_model: Option<String>,
    pub compute: Option<&'a ComputeSnapshot>,
    pub payments: bool,
    pub compute_access_prompt: bool,
    pub routing: &'a AgentRouting,
    pub runtime_locked: bool,
}

pub fn chat_view_model(
    state: &AgentControllerState,
    policy: &ChatPolicy<'_>,
) -> AgentChatViewModel {
    let runtime = derive_agent_chat_runtime(state, policy.hidden_runtime_ids);
    let compute = derive_compute(
        policy.compute,
        &runtime.runtime_models,
        policy.payments,
        state.selected_model.as_deref(),
        policy.compute_access_prompt,
    );
    let preferences_ready =
        pending_preferences(state, &runtime.runtime_models, policy.routing).ready();
    derive_agent_chat_view_model(
        state,
        runtime,
        &AgentChatViewOptions {
            presented: policy.presented,
            pending_connection_model: policy.pending_connection_model.clone(),
            compute_ready: compute.ready,
            compute_access_required: compute.access_required.map(str::to_string),
            preferences_ready,
            runtime_locked: policy.runtime_locked,
        },
    )
}

/// The view model under the default policy: no hidden runtime, compute
/// snapshot, Payments or routing preference.
pub fn default_chat_view_model(
    state: &AgentControllerState,
    presented: bool,
) -> AgentChatViewModel {
    chat_view_model(
        state,
        &ChatPolicy {
            hidden_runtime_ids: &[],
            presented,
            pending_connection_model: None,
            compute: None,
            payments: false,
            compute_access_prompt: false,
            routing: &AgentRouting::default(),
            runtime_locked: false,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::dto::{RuntimeInspection, SessionMetadata};
    use core::prelude::v1::test;
    use serde_json::json;
    use std::collections::HashMap;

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
        let routing = AgentRouting {
            preferred_runtime_id: Some("codex".into()),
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
        assert!(
            !elsewhere.model && !elsewhere.mode,
            "another runtime's route is not applied"
        );
        state.session = Some(SessionMetadata {
            id: "s".into(),
            ..Default::default()
        });
        assert!(pending_preferences(&state, &models, &routing).ready());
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
}
