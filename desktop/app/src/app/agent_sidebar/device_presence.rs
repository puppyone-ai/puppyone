//! Connection lights for the combined computer and chat sidebar.
use super::model::MachineDescriptor;
use super::*;
use crate::features::cloud::{
    agent_compute::store::computer_observation, can_manage_project_billing,
};
use po_client::application::computers::{
    DeviceId,
    cloud::{Presence, WorkspaceState, resolve_presence},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) struct DevicePresence(pub Presence);

impl MachineDescriptor {
    pub(super) fn presence(&self, sessions: &Sessions, cx: &App) -> DevicePresence {
        use Presence::*;
        DevicePresence(match &self.machine {
            Machine::Local => Online,
            Machine::Remote(id) => {
                match crate::features::computers::current(cx).filter(|d| !d.error()) {
                    None => Unknown,
                    Some(d) if d.other_device(id).is_some_and(|dev| dev.paused()) => Paused,
                    _ if self.remote_online == Some(true) => Online,
                    _ => Offline,
                }
            }
            Machine::Cloud(_) if self.creating => Creating,
            Machine::Cloud(id) => {
                return DevicePresence::cloud(id, sessions.cloud_state(id, cx), cx);
            }
        })
    }
}

impl DevicePresence {
    pub(in crate::app) fn cloud(project: &str, files: CloudConnectionState, cx: &App) -> Self {
        let workspace = match files {
            CloudConnectionState::Cold => WorkspaceState::Idle,
            CloudConnectionState::Live => WorkspaceState::Live,
            CloudConnectionState::Connecting { .. } => WorkspaceState::Opening,
            CloudConnectionState::Failed(failure) => WorkspaceState::Failed(failure.code),
        };
        let agent = computer_observation(cx, project);
        let has_failure = matches!(workspace, WorkspaceState::Failed(_))
            || agent.is_some_and(|p| p.refusal.is_some() || matches!(
                &p.state, po_client::application::computers::cloud::ComputerState::Observed(row) if row.failure.is_some()
            ));
        Self(resolve_presence(
            workspace,
            agent,
            Self::registered_vm(project, cx),
            has_failure && can_manage_project_billing(project, cx),
        ))
    }

    fn registered_vm(project: &str, cx: &App) -> Option<bool> {
        let directory = crate::features::computers::current(cx).filter(|d| !d.error())?;
        let id = DeviceId::cloud(project);
        let device = directory
            .registry()
            .devices()
            .iter()
            .find(|d| d.id == id.as_str())?;
        Some(directory.reachable(device, cx))
    }

    /// A previous still is never evidence of current availability.
    pub(super) fn away(self) -> Option<&'static str> {
        use Presence::*;
        matches!(
            self.0,
            Asleep
                | Paused
                | Failed
                | NotCreated
                | Recovery
                | Restricted
                | Hours
                | Plan
                | BillingCheck
                | BillingProblem
                | Denied
                | Pausing
        )
        .then(|| self.key())
    }

    pub(in crate::app) fn key(self) -> &'static str {
        self.0.label_key()
    }

    pub(in crate::app) fn label(self) -> &'static str {
        tr(self.key())
    }

    pub(in crate::app) fn ink(self, t: &Theme) -> gpui::Rgba {
        use Presence::*;
        match self.0 {
            Online => t.success,
            Creating | Connecting | Running | Starting | Pausing | Partial | Restricted | Hours
            | Plan | BillingCheck => theme::sidebar_status_waiting(t.dark),
            Failed | Recovery | BillingProblem | Denied => theme::sidebar_status_failed(t.dark),
            _ => t.ink_tertiary(),
        }
    }

    pub(super) fn light(self, key: &str, t: &Theme) -> Div {
        let ink = self.ink(t);
        let status = format!("agent-sidebar-device-status-{key}");
        let state = format!(
            "agent-sidebar-presence-{}-{key}",
            format!("{:?}", self.0).to_ascii_lowercase()
        );
        let hollow = matches!(self.0, Presence::Unknown | Presence::Checking);
        div()
            .debug_selector(move || status.clone())
            .size(px(visuals::sidebar().led_core))
            .flex_none()
            .child(
                div()
                    .debug_selector(move || state.clone())
                    .size_full()
                    .rounded_full()
                    .when(hollow, |d| d.border_1().border_color(ink))
                    .when(!hollow, |d| d.bg(ink)),
            )
    }
}
