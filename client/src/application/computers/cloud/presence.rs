//! Derive a compact device summary. Never treat a screenshot, a draft,
//! a remembered connection or an unfinished chat as proof of reachability.
use super::{ComputeStatus, Computer, ComputerState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceState {
    Idle,
    Opening,
    Live,
    Failed(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Online,
    Offline,
    Asleep,
    Paused,
    Unknown,
    Checking,
    Creating,
    Connecting,
    Failed,
    Running,
    Starting,
    Pausing,
    NotCreated,
    Recovery,
    Partial,
    Restricted,
    Hours,
    Plan,
    BillingCheck,
    BillingProblem,
    Denied,
}

impl Presence {
    pub fn label_key(self) -> &'static str {
        match self {
            Presence::Online => "hosts.catalog.online",
            Presence::Offline => "hosts.catalog.offline",
            Presence::Asleep => "ade.overview.glass.asleep",
            Presence::Paused => "hosts.sharing.paused",
            Presence::Unknown => "cloud.status.unknown",
            Presence::Checking => "cloud.common.checking",
            Presence::Creating => "ade.newMachine.creatingBadge",
            Presence::Connecting => "hosts.sharing.connecting",
            Presence::Failed => "cloud.placeMenu.link.unreachable",
            Presence::Running => "cloud.device.running",
            Presence::Starting => "ade.overview.glass.starting",
            Presence::Pausing => "cloud.device.pausing",
            Presence::NotCreated => "cloud.device.notCreated",
            Presence::Recovery => "cloud.device.recovery",
            Presence::Partial => "cloud.device.partial",
            Presence::Restricted => "cloud.device.restricted",
            Presence::Hours => "cloud.recovery.hoursTitle",
            Presence::Plan => "cloud.device.plan",
            Presence::BillingCheck => "cloud.device.checkingHours",
            Presence::BillingProblem => "cloud.device.billing",
            Presence::Denied => "cloud.device.denied",
        }
    }

    /// Do not expose billing details from a different space or stale login.
    pub fn refusal(code: &str, billing: bool) -> Self {
        match code {
            "workspace-hours-exhausted" if billing => Self::Hours,
            "workspace-plan-required" if billing => Self::Plan,
            "workspace-billing-pending" if billing => Self::BillingCheck,
            "workspace-billing-conflict" | "workspace-billing-unavailable" if billing => {
                Self::BillingProblem
            }
            "workspace-hours-exhausted"
            | "workspace-plan-required"
            | "workspace-billing-pending"
            | "workspace-billing-conflict"
            | "workspace-billing-unavailable" => Self::Restricted,
            "workspace-access-denied" | "project-access-denied" | "project-sign-in-required" => {
                Self::Denied
            }
            "workspace-recovery-required" => Self::Recovery,
            _ => Self::Failed,
        }
    }
}

/// File readiness belongs to this window. Agent lifecycle and Server evidence
/// are shared across windows. Screen failures belong to the screen alone.
pub fn resolve_presence(
    workspace: WorkspaceState,
    agent: Option<&Computer>,
    registered_online: Option<bool>,
    billing: bool,
) -> Presence {
    use Presence::*;
    let registered = match registered_online {
        Some(true) => Online,
        Some(false) => Offline,
        None => Unknown,
    };
    let state = agent.map(|a| &a.state);
    let reached = matches!(state, Some(ComputerState::Reached(_)));
    let observed = match state {
        Some(ComputerState::Observed(row)) if !agent.is_some_and(Computer::observation_stale) => {
            Some(row)
        }
        _ => None,
    };
    match workspace {
        WorkspaceState::Live => {
            return if observed.is_some_and(|r| {
                matches!(
                    r.power,
                    ComputeStatus::Asleep | ComputeStatus::Retained | ComputeStatus::NotCreated
                ) && r
                    .host_instance
                    .as_ref()
                    .is_some_and(|host| Some(host) != r.instance.as_ref())
            }) || matches!(state, Some(ComputerState::Failed(_)))
            {
                Partial
            } else {
                Online
            };
        }
        WorkspaceState::Failed(_) if reached => return Partial,
        WorkspaceState::Failed(code) => return Presence::refusal(code, billing),
        WorkspaceState::Opening if !reached && registered != Online => return Connecting,
        _ => {}
    }
    match state {
        Some(ComputerState::Reached(_)) => Online,
        Some(ComputerState::Observed(_)) => {
            let Some(row) = observed else {
                return registered;
            };
            if row.power == ComputeStatus::Running {
                return if registered == Online {
                    Online
                } else {
                    Running
                };
            }
            if let Some(reason) = row.failure {
                if reason.code == "workspace-open-failed" && reason.reason.is_none() {
                    return registered;
                }
                return Presence::refusal(reason.code, billing);
            }
            match row.power {
                ComputeStatus::Asleep => Asleep,
                ComputeStatus::Waking => Starting,
                ComputeStatus::Pausing => Pausing,
                ComputeStatus::NotCreated => NotCreated,
                ComputeStatus::Retained => Recovery,
                ComputeStatus::Running => Running,
                ComputeStatus::Unknown => Unknown,
            }
        }
        Some(ComputerState::Failed(_)) => agent
            .and_then(|a| a.refusal)
            .map_or(Failed, |f| Presence::refusal(f.code, billing)),
        // A shared Agent job is not another window's file connection.
        Some(ComputerState::Checking) if registered == Unknown => Checking,
        _ => registered,
    }
}
