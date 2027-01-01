//! Pure chat policy helpers shared between the L1 launcher and
//! [`crate::application::chat::UnifiedChatConversation`]:
//! routing preference resolution, model-connection compute derivation, and
//! [`AgentChatViewModel`] policy assembly.
use super::view_model::{
    AgentChatViewModel, AgentChatViewOptions, derive_agent_chat_runtime, derive_with_interactions,
};
use crate::agent::contract::dto::Model;
use crate::agent::contract::session_port::AgentControllerState;
use crate::application::settings::AgentRoutePreference;
use std::collections::HashMap;

/// `snapshot.managed`: PuppyOne compute wallet state for the signed-in account.
/// The desktop projects its wallet into it (`compute_dock`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManagedCompute {
    pub signed_in: bool,
    pub available: bool,
    /// `"ready"`, `"loading"`, `"gateway-unavailable"`,
    /// `"sign-in-required"` or `"insufficient-credit"`.
    pub reason: &'static str,
    /// `errorCode`: why the last refresh failed.
    pub error_code: Option<&'static str>,
    /// `trialCreditMicroUsd`: the server's one-time credit per account.
    pub trial_credit_micro_usd: i64,
    /// A refresh is in flight (`state.pending.managed`).
    pub pending: bool,
    /// The last browser sign-in could not start (`AUTHENTICATION_FAILED`).
    pub sign_in_failed: bool,
}

/// Model-connections snapshot read by Chat (`useModelConnections`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComputeSnapshot {
    pub revision: String,
    /// Each ready connection's source kind (`managed`, `api` or `local`).
    pub sources: HashMap<String, &'static str>,
    pub managed: Option<ManagedCompute>,
}

/// What the Workbench item passes in (`preferredRuntimeId`, `preferredRoute`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentRouting {
    pub preferred_runtime_id: Option<String>,
    pub preferred_route: AgentRoutePreference,
    /// Only a route saved with this exact conversation may be restored on
    /// it. Ordinary new-chat defaults never override an existing session.
    pub restore_session_id: Option<String>,
}

/// The preferences not yet applied to the controller.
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
    let applies = same_runtime
        && state
            .session
            .as_ref()
            .is_none_or(|session| some(&routing.restore_session_id) == Some(session.id.as_str()));
    let preferred_model_id = some(&route.model_id).map(str::to_string);
    let model_available = preferred_model_id.as_deref().is_some_and(|model| {
        inspection.is_some_and(|i| {
            i.selected_runtime_id.as_deref() == selected_runtime
                && i.models.iter().any(|m| m.model == model)
        })
    });
    let model = applies
        && model_available
        && state.selected_model.as_deref() != preferred_model_id.as_deref();
    // Approval overrides are never restored from account or workbench preferences.
    let mode_available = some(&route.mode).is_some_and(|mode| {
        !crate::agent::contract::session_port::permission::is_permission(mode)
            && inspection.is_some_and(|i| i.mode_list().iter().any(|m| m.id == mode))
    });
    let mode = applies && mode_available && state.selected_mode.as_deref() != some(&route.mode);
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
    let effort = applies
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

/// What a local chat adds to its view-model derivation.
pub struct ChatPolicy<'a> {
    pub hidden_runtime_ids: &'a [String],
    pub presented: bool,
    pub pending_connection_model: Option<String>,
    pub compute: Option<&'a ComputeSnapshot>,
    pub payments: bool,
    pub compute_access_prompt: bool,
    pub routing: &'a AgentRouting,
}

pub fn chat_view_model(
    state: &AgentControllerState,
    policy: &ChatPolicy<'_>,
    interactions: super::interactions::Interactions,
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
    derive_with_interactions(
        state,
        runtime,
        &AgentChatViewOptions {
            presented: policy.presented,
            pending_connection_model: policy.pending_connection_model.clone(),
            compute_ready: compute.ready,
            compute_access_required: compute.access_required.map(str::to_string),
            preferences_ready,
        },
        interactions,
    )
}

#[cfg(test)]
#[path = "../../../../../tests/regression/chat/unit/po_client/application/chat/domain/chat_policy.rs"]
mod unit_tests;
