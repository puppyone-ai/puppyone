//! Pure view-model and presentation mapping from [`UnifiedSessionState`]
//! into [`AgentControllerState`], [`AgentChatViewModel`], [`TaskBar`], and
//! [`AgentChatTabPresentation`].
//!
//! Strictly capability-driven via [`MachineCapabilities`] — zero machine
//! conditionals.
use super::controller::UnifiedSessionState;
use super::{TaskBar, TaskBarStatus, TaskOwner, TaskVisibility};
use crate::agent::contract::dto::{
    AgentProjection, Capabilities, RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection,
    RuntimeReadiness, SessionMetadata,
};
use crate::agent::contract::session_port::DurableRunState;
use crate::features::desktop_agent::{
    AgentChatTabPresentation, AgentChatViewModel, AgentControllerPhase, AgentControllerState,
    ReplicaStatus,
};
use crate::localization::t;
use gpui::{AnyElement, IntoElement as _};

pub(super) fn controller_state_from_snapshot(
    snapshot: &UnifiedSessionState,
    projection: AgentProjection,
) -> AgentControllerState {
    let active = snapshot.active_provider();
    let runtime_id = active
        .map(|p| p.id.clone())
        .unwrap_or_else(|| "puppyone-agent".into());
    let display_name = active
        .map(|p| p.display_name.clone())
        .unwrap_or_else(|| t("agent.name").to_owned());
    let icon_key = active
        .and_then(|p| p.icon_key.clone())
        .or_else(|| Some("puppyone-agent".into()));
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
    let runtimes: Vec<RuntimeCatalogEntry> = snapshot
        .capabilities
        .providers
        .iter()
        .map(|p| RuntimeCatalogEntry {
            descriptor: RuntimeDescriptor {
                id: p.id.clone(),
                display_name: p.display_name.clone(),
                icon_key: p.icon_key.clone(),
                ..RuntimeDescriptor::default()
            },
            readiness: RuntimeReadiness {
                runtime_id: Some(p.id.clone()),
                status: "ready".into(),
                selectable: Some(true),
                ..RuntimeReadiness::default()
            },
        })
        .collect();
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
            modes: Some(Vec::new()),
            commands: Some(Vec::new()),
            providers: Some(Vec::new()),
            capabilities: Some(Capabilities {
                streaming_text: true,
                manual_approvals: snapshot.capabilities.supports_approvals,
                steer: snapshot.capabilities.supports_steer,
                structured_questions: snapshot.capabilities.supports_questions,
                ..Capabilities::default()
            }),
            ..RuntimeInspection::default()
        }),
        selected_runtime_id: Some(runtime_id.clone()),
        session: snapshot.session_id.as_ref().map(|id| SessionMetadata {
            id: id.clone(),
            runtime_id: Some(runtime_id),
            runtime: Some(descriptor),
            ..SessionMetadata::default()
        }),
        replica_status: ReplicaStatus::Live,
        projection,
        draft: snapshot.draft.clone(),
        submitting: snapshot.submitting,
        stopping: snapshot.stopping || snapshot.runs.last().is_some_and(|r| r.stop_requested),
        ..Default::default()
    }
}

pub(super) fn apply_capabilities_to_view_model(
    view: &mut AgentChatViewModel,
    snapshot: &UnifiedSessionState,
) {
    let running = snapshot.running();
    view.show_runtime_launcher = false;
    view.show_status = snapshot.error.is_some();
    view.startup_loading = snapshot.loading && snapshot.runs.is_empty();
    view.working = running;
    view.running = running;
    view.submission_pending = snapshot.submitting;
    view.composer_disabled = (snapshot.loading && snapshot.runs.is_empty()) || snapshot.submitting;
    view.configuration_disabled = !snapshot.capabilities.supports_provider_picker();
    view.show_ready_empty_state =
        !snapshot.loading && snapshot.runs.is_empty() && !snapshot.submitting;
    view.composer_placeholder = t("agent.composer.placeholder.default").into();
    view.approval_resolving = snapshot.resolving;
    view.steer_available = snapshot.capabilities.supports_steer;
    view.read_only = snapshot.is_teammate_readonly();
    view.panel_error = None;
}

pub(super) fn build_task_bar(snapshot: &UnifiedSessionState) -> Option<AnyElement> {
    if !snapshot.capabilities.collaboration.team_visibility
        || (snapshot.session_id.is_none() && snapshot.runs.is_empty())
    {
        return None;
    }
    let status = match snapshot.runs.last().map(|r| r.state) {
        None => TaskBarStatus::Draft,
        Some(DurableRunState::WaitingApproval) => TaskBarStatus::WaitingApproval,
        Some(s) if s.is_active() => TaskBarStatus::Running,
        Some(
            DurableRunState::Failed | DurableRunState::Conflict | DurableRunState::OutcomeUnknown,
        ) => TaskBarStatus::Failed,
        Some(_) => TaskBarStatus::Done,
    };
    let visibility = if snapshot.shared {
        TaskVisibility::TeamVisible
    } else {
        TaskVisibility::Private
    };
    let owner = snapshot.is_teammate_readonly().then(|| TaskOwner {
        display_name: snapshot
            .owner_name
            .clone()
            .unwrap_or_else(|| t("cloud.agent.sender.teammate").to_owned()),
        tone_key: snapshot
            .owner_user_id
            .clone()
            .unwrap_or_else(|| "teammate".into()),
    });
    Some(
        TaskBar::new(status, visibility)
            .owner(owner)
            .into_any_element(),
    )
}

pub(super) fn build_presentation(snapshot: &UnifiedSessionState) -> AgentChatTabPresentation {
    let provider = snapshot.active_provider();
    let title = snapshot
        .runs
        .first()
        .map(|r| r.prompt.chars().take(80).collect::<String>())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| provider.map(|p| p.display_name.clone()))
        .unwrap_or_else(|| t("agent.header.newChat").to_owned());
    let status = if snapshot.error.is_some() {
        "error"
    } else if snapshot.loading {
        "starting"
    } else if snapshot.waiting_approval() {
        "waiting"
    } else if snapshot.running() || snapshot.submitting {
        "running"
    } else {
        "idle"
    };
    AgentChatTabPresentation {
        session_id: snapshot.session_id.clone(),
        title,
        runtime_label: provider.map(|p| p.display_name.clone()),
        runtime_icon_key: provider.and_then(|p| p.icon_key.clone()),
        status_code: status.into(),
        running: snapshot.running() || snapshot.submitting,
        waiting: snapshot.waiting_approval(),
    }
}
