//! What the chat shows for a session, the same for every machine: the
//! Agent state it renders ([`agent_state`]), its view model ([`chat_view`]),
//! the team task bar and the tab's presentation.
//!
//! A machine that reports its Agent state
//! ([`MachineCapabilities::reports_session_state`]) decides readiness,
//! loading, the composer and the tab's status through it; for any other the
//! session's status decides them. That is the one place the two differ, and
//! it is a capability, never a machine kind.
//!
//! [`MachineCapabilities::reports_session_state`]: crate::agent::contract::session_port::MachineCapabilities::reports_session_state
use super::session::UnifiedSessionState;
use super::{TaskBar, TaskBarStatus, TaskOwner, TaskVisibility};
use crate::agent::contract::dto::{
    AgentProjection, Capabilities, RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection,
    RuntimeReadiness, SessionMetadata,
};
use crate::agent::contract::session_port::{
    AgentControllerPhase, AgentControllerState, ReplicaStatus, SessionBindingMode,
};
use crate::features::chat_session::{AgentChatViewModel, ChatPolicy, chat_view_model};
use crate::localization::t;
use gpui::{AnyElement, IntoElement as _};

/// `AgentChatTabPresentation`: what the Workbench item shows for any chat tab.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentChatTabPresentation {
    pub title: String,
    pub runtime_label: Option<String>,
    pub runtime_icon_key: Option<String>,
    pub session_id: Option<String>,
    pub status_code: String,
    pub running: bool,
    /// An approval or a question waits for the user.
    pub waiting: bool,
}

/// The Agent state the chat renders `snapshot` from: the machine's own when
/// it reports one, otherwise one derived from the session's status over the
/// display `display` gives.
pub(crate) fn agent_state(
    snapshot: &UnifiedSessionState,
    display: impl FnOnce() -> AgentProjection,
) -> AgentControllerState {
    match snapshot.agent.as_deref() {
        Some(agent) => agent.clone(),
        None => agent_state_from_status(snapshot, display()),
    }
}

/// The Agent state of a machine that does not report one: its providers,
/// ready; the session; the draft and what is going out.
fn agent_state_from_status(
    snapshot: &UnifiedSessionState,
    projection: AgentProjection,
) -> AgentControllerState {
    let active = snapshot.active_provider();
    let runtime_id = snapshot
        .selected_provider_id
        .clone()
        .or_else(|| active.map(|p| p.id.clone()))
        .unwrap_or_default();
    let display_name = snapshot
        .runtime_label_override
        .clone()
        .or_else(|| active.map(|p| p.display_name.clone()))
        .unwrap_or_else(|| t("agent.name").to_owned());
    let icon_key = snapshot
        .runtime_icon_override
        .clone()
        .or_else(|| active.and_then(|p| p.icon_key.clone()))
        .or_else(|| snapshot.selected_provider_id.clone());
    let descriptor = RuntimeDescriptor {
        id: runtime_id.clone(),
        display_name,
        icon_key,
        ..RuntimeDescriptor::default()
    };
    let readiness = RuntimeReadiness {
        runtime_id: Some(runtime_id.clone()),
        status: "ready".into(),
        selectable: Some(true),
        ..RuntimeReadiness::default()
    };
    // Reuse the same Server projection as the launcher's picker so a bound
    // chat keeps the selected runtime's models, reasoning levels and modes.
    let advertised = super::domain::runtime_inventory::runtime_inventory(
        &snapshot.capabilities,
        Some(&runtime_id),
    );
    let runtimes = advertised.runtimes.unwrap_or_default();
    let models = advertised.models;
    let modes = advertised.modes.unwrap_or_default();
    let mode_selection = !modes.is_empty();
    let selected_mode = snapshot.selected_mode_id.clone().or_else(|| {
        modes
            .iter()
            .find(|mode| mode.is_default)
            .map(|mode| mode.id.clone())
    });
    let model_selection = !models.is_empty();
    let selected_model = snapshot.selected_model_id.clone().or_else(|| {
        models
            .iter()
            .find(|m| m.is_default)
            .or_else(|| models.first())
            .map(|m| m.model.clone())
    });
    let selected_effort = snapshot.selected_effort.clone().or_else(|| {
        selected_model.as_deref().and_then(|mid| {
            models
                .iter()
                .find(|m| m.model == mid || m.id == mid)
                .and_then(|m| m.default_variant.clone())
        })
    });
    AgentControllerState {
        phase: if snapshot.running() {
            AgentControllerPhase::Running
        } else {
            AgentControllerPhase::Ready
        },
        initialized: true,
        inspection: Some(RuntimeInspection {
            selected_runtime_id: Some(runtime_id.clone()),
            runtime: Some(descriptor.clone()),
            runtimes: Some(if runtimes.is_empty() {
                vec![RuntimeCatalogEntry {
                    descriptor: descriptor.clone(),
                    readiness: readiness.clone(),
                }]
            } else {
                runtimes
            }),
            readiness: Some(readiness),
            models,
            modes: Some(modes),
            commands: Some(Vec::new()),
            providers: Some(Vec::new()),
            capabilities: Some(Capabilities {
                streaming_text: true,
                manual_approvals: snapshot.capabilities.supports_approvals,
                steer: snapshot.capabilities.supports_steer,
                queue: snapshot.capabilities.supports_queue,
                structured_questions: snapshot.capabilities.supports_questions,
                model_selection,
                mode_selection,
                ..Capabilities::default()
            }),
            ..RuntimeInspection::default()
        }),
        selected_runtime_id: Some(runtime_id.clone()),
        selected_model,
        selected_effort,
        selected_mode,
        session: snapshot.session_id.as_ref().map(|id| SessionMetadata {
            id: id.clone(),
            runtime_id: Some(runtime_id),
            runtime: Some(descriptor),
            ..SessionMetadata::default()
        }),
        replica_status: ReplicaStatus::Live,
        projection,
        draft: snapshot.draft.clone(),
        draft_mentions: snapshot.draft_mentions.clone(),
        references: snapshot.references.clone(),
        pending_prompt: snapshot.pending_prompt.clone(),
        submitting: snapshot.submitting,
        stopping: snapshot.stopping,
        ..Default::default()
    }
}

/// The chat's view model of `snapshot`: the Agent state's, with what only
/// the session's status knows laid over it. `reveal_loading`: a machine that
/// shows loading late (`delayed_loading_reveal_ms`) has waited long enough.
pub(crate) fn chat_view(
    snapshot: &UnifiedSessionState,
    agent: &AgentControllerState,
    policy: &ChatPolicy<'_>,
    reveal_loading: bool,
) -> AgentChatViewModel {
    let mut view = chat_view_model(agent, policy);
    if snapshot.reconnecting
        || snapshot.error.is_some()
        || snapshot.diagnostic.is_some()
        || snapshot.exceptional_state.is_some()
    {
        view.show_status = true;
    }
    // A teammate's session is read here, not written.
    if snapshot.is_teammate_readonly() {
        view.read_only = true;
    }
    if let Some(label) = snapshot.runtime_label_override.as_deref() {
        view.runtime.runtime_label = label.to_owned();
    }
    if let Some(icon) = snapshot.runtime_icon_override.as_deref() {
        view.runtime.runtime_icon_key = Some(icon.to_owned());
    }
    if !snapshot.capabilities.reports_session_state {
        status_decides(&mut view, snapshot, reveal_loading);
    }
    if matches!(snapshot.binding_mode, SessionBindingMode::Restoring { .. }) {
        view.submission_pending = true;
        view.configuration_disabled = true;
        // A failed restore stays bound to this saved chat. A retry notice
        // must not share the canvas with the welcome prompt for a new chat.
        view.show_ready_empty_state = false;
    }
    // The controller has already reconciled the machine and its display.
    // Provider inspection affects configuration, not the lifetime of this turn.
    view.running = snapshot.running();
    view.queue_available = snapshot.capabilities.supports_queue;
    view.working = view.running || snapshot.submitting;
    view.presentation.running = view.running;
    if !snapshot.waiting_approval() {
        view.approval = None;
    }
    if !snapshot.waiting_question() {
        view.question = None;
    }
    view.approval_resolving |= snapshot.resolving;
    view.question_resolving |= snapshot.resolving;
    if snapshot.stopping || snapshot.is_teammate_readonly() {
        view.approval = None;
        view.question = None;
    }
    view
}

/// Retrying a saved chat is the only action until its binding is resolved.
/// A failed restore has stopped loading but still cannot accept a reply.
pub(super) fn show_chat_dock(snapshot: &UnifiedSessionState, view: &AgentChatViewModel) -> bool {
    !(matches!(snapshot.binding_mode, SessionBindingMode::Restoring { .. })
        || (view.startup_loading && view.composer_disabled))
}

/// Loading, the running turn and the composer of a machine that does not
/// report its Agent state, as its status tells them.
fn status_decides(
    view: &mut AgentChatViewModel,
    snapshot: &UnifiedSessionState,
    reveal_loading: bool,
) {
    let running = snapshot.running();
    let empty_runs = snapshot.is_empty_conversation();
    let has_delayed_reveal = snapshot.capabilities.delayed_loading_reveal_ms > 0;
    let show_loading = if has_delayed_reveal {
        snapshot.loading && empty_runs && reveal_loading
    } else {
        snapshot.loading && empty_runs
    };
    view.startup_loading = show_loading;
    view.submission_pending = snapshot.submitting;
    // Delayed-reveal machines (Cloud Control Plane) keep the composer
    // interactive for drafting while the session's runs load.
    view.composer_disabled = if has_delayed_reveal {
        snapshot.submitting
    } else {
        (snapshot.loading && empty_runs) || snapshot.submitting
    };
    // A single runtime can still offer multiple models and reasoning levels.
    view.configuration_disabled =
        view.composer_disabled || view.read_only || view.session_controls.is_empty();
    view.show_ready_empty_state = empty_runs
        && !snapshot.loading
        && !snapshot.submitting
        && !running
        && !view.show_status
        && !snapshot.waiting_approval()
        && !snapshot.waiting_question();
    view.composer_placeholder = if running
        && snapshot.capabilities.machine_kind
            == crate::agent::contract::session_port::MachineKind::RemoteComputer
        && !snapshot.capabilities.supports_queue
    {
        t("hosts.agent.remoteRunningHint").into()
    } else {
        t("agent.composer.placeholder.default").into()
    };
    view.steer_available = snapshot.capabilities.supports_steer;
}

pub(super) fn build_task_bar(
    snapshot: &UnifiedSessionState,
    skin: &crate::features::ui_templates::Skin,
) -> Option<AnyElement> {
    if !snapshot.is_team_context() {
        return None;
    }
    let is_empty_draft =
        snapshot.session_id.is_none() && snapshot.is_empty_conversation() && !snapshot.submitting;
    if is_empty_draft {
        return None;
    }
    let status = if snapshot.is_empty_conversation() && !snapshot.submitting {
        TaskBarStatus::Draft
    } else if snapshot.waiting_approval() {
        TaskBarStatus::WaitingApproval
    } else if snapshot.running() || snapshot.submitting {
        TaskBarStatus::Running
    } else if snapshot.exceptional_state.is_some() {
        TaskBarStatus::Failed
    } else {
        TaskBarStatus::Done
    };
    let visibility = if snapshot.shared {
        TaskVisibility::TeamVisible
    } else {
        TaskVisibility::Private
    };
    let owner = snapshot.is_teammate_readonly().then(|| {
        let display_name = snapshot
            .effective_owner_name()
            .unwrap_or_else(|| t("cloud.agent.sender.teammate").to_owned());
        let tone_key = snapshot
            .effective_owner_id()
            .unwrap_or_else(|| display_name.clone());
        TaskOwner {
            display_name,
            tone_key,
        }
    });
    Some(
        TaskBar::new(status, visibility, skin.width(), skin.gutter())
            .owner(owner)
            .into_any_element(),
    )
}

/// What the Workbench shows for the chat's tab.
pub(super) fn tab_presentation(
    snapshot: &UnifiedSessionState,
    view: &AgentChatViewModel,
) -> AgentChatTabPresentation {
    if snapshot.capabilities.reports_session_state {
        let p = &view.presentation;
        return AgentChatTabPresentation {
            title: p.title.clone(),
            runtime_label: p.runtime_label.clone(),
            runtime_icon_key: p.runtime_icon_key.clone(),
            session_id: p.session_id.clone(),
            status_code: p.status_code.clone(),
            running: snapshot.running() || snapshot.submitting,
            waiting: snapshot.waiting_approval() || snapshot.waiting_question(),
        };
    }
    status_presentation(snapshot)
}

fn status_presentation(snapshot: &UnifiedSessionState) -> AgentChatTabPresentation {
    let provider = snapshot.active_provider();
    let runtime_label = snapshot
        .runtime_label_override
        .clone()
        .or_else(|| provider.map(|p| p.display_name.clone()))
        .or_else(|| snapshot.selected_provider_id.clone());
    let runtime_icon_key = snapshot
        .runtime_icon_override
        .clone()
        .or_else(|| provider.and_then(|p| p.icon_key.clone()))
        .or_else(|| snapshot.selected_provider_id.clone());
    let title = snapshot
        .record_title
        .as_deref()
        .and_then(crate::agent::contract::display_state::sanitize_session_title)
        .map(str::to_owned)
        .or_else(|| runtime_label.clone())
        .unwrap_or_else(|| t("agent.header.newChat").to_owned());
    let status = if snapshot.error.is_some() || snapshot.diagnostic.is_some() {
        "error"
    } else if snapshot.loading {
        "starting"
    } else if snapshot.waiting_approval() || snapshot.waiting_question() {
        "waiting"
    } else if snapshot.running() || snapshot.submitting {
        "running"
    } else {
        "idle"
    };
    AgentChatTabPresentation {
        session_id: snapshot.session_id.clone(),
        title,
        runtime_label,
        runtime_icon_key,
        status_code: status.into(),
        running: snapshot.running() || snapshot.submitting,
        waiting: snapshot.waiting_approval() || snapshot.waiting_question(),
    }
}
