//! Connection lights for the combined computer and chat sidebar.
use super::model::MachineDescriptor;
use super::*;
use crate::features::cloud::agent_compute::store::computer_state;
use po_client::application::computers::{DeviceId, cloud::ComputerState};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DevicePresence {
    Online,
    Offline,
    Asleep,
    Paused,
    Unknown,
    Checking,
    Creating,
    Connecting,
    Failed,
}

impl MachineDescriptor {
    /// Browsing a cloud chat can open the workspace UI without waking the
    /// computer. Neither that navigation nor a chat's activity is reachability.
    pub(super) fn presence(&self, sessions: &Sessions, cx: &App) -> DevicePresence {
        use DevicePresence::*;
        match &self.machine {
            Machine::Local => Online,
            Machine::Remote(id) => {
                let Some(directory) = crate::features::computers::current(cx) else {
                    return Unknown;
                };
                if directory.error() {
                    Unknown
                } else if directory.other_device(id).is_some_and(|dev| dev.paused()) {
                    Paused
                } else if self.remote_online == Some(true) {
                    Online
                } else {
                    Offline
                }
            }
            Machine::Cloud(_) if self.creating => Creating,
            Machine::Cloud(id) => match sessions.cloud_state(id, cx) {
                CloudConnectionState::Live => Online,
                CloudConnectionState::Connecting { .. } => Connecting,
                CloudConnectionState::Failed(_) => Failed,
                // A server can answer even before the file workspace opens.
                CloudConnectionState::Cold => match computer_state(cx, id) {
                    Some(ComputerState::Reached(_)) => Online,
                    Some(ComputerState::Reaching) => Connecting,
                    Some(ComputerState::Checking) => Checking,
                    Some(ComputerState::Asleep) => Asleep,
                    Some(ComputerState::Failed(_)) => Failed,
                    Some(
                        ComputerState::NoServer
                        | ComputerState::Unsupported
                        | ComputerState::Unknown,
                    )
                    | None => DevicePresence::registered_vm(id, cx),
                },
            },
        }
    }
}

impl DevicePresence {
    // A VM can be in the signed-in device catalog before it has ever
    // been opened in this window. Never infer reachability from its chats.
    fn registered_vm(project: &str, cx: &App) -> Self {
        let Some(directory) = crate::features::computers::current(cx).filter(|d| !d.error()) else {
            return Self::Unknown;
        };
        let id = DeviceId::cloud(project);
        let Some(device) = directory
            .registry()
            .devices()
            .iter()
            .find(|d| d.id == id.as_str())
        else {
            return Self::Unknown;
        };
        if directory.reachable(device, cx) {
            Self::Online
        } else {
            Self::Offline
        }
    }

    /// Why the computer cannot be looked at now, though it is still there.
    pub(super) fn away(self) -> Option<&'static str> {
        matches!(self, Self::Asleep | Self::Paused | Self::Failed).then(|| self.key())
    }

    pub(super) fn label(self) -> &'static str {
        tr(self.key())
    }

    fn key(self) -> &'static str {
        match self {
            Self::Online => "hosts.catalog.online",
            Self::Offline => "hosts.catalog.offline",
            Self::Asleep => "ade.overview.glass.asleep",
            Self::Paused => "hosts.sharing.paused",
            Self::Unknown => "cloud.status.unknown",
            Self::Checking => "cloud.common.checking",
            Self::Creating => "ade.newMachine.creatingBadge",
            Self::Connecting => "hosts.sharing.connecting",
            Self::Failed => "cloud.placeMenu.link.unreachable",
        }
    }

    pub(super) fn light(self, key: &str, t: &Theme) -> Div {
        let ink = match self {
            Self::Online => t.success,
            Self::Creating | Self::Connecting => theme::sidebar_status_waiting(t.dark),
            Self::Failed => theme::sidebar_status_failed(t.dark),
            _ => t.ink_tertiary(),
        };
        let status = format!("agent-sidebar-device-status-{key}");
        let state = format!(
            "agent-sidebar-presence-{}-{key}",
            match self {
                Self::Online => "online",
                Self::Offline => "offline",
                Self::Asleep => "asleep",
                Self::Paused => "paused",
                Self::Unknown => "unknown",
                Self::Checking => "checking",
                Self::Creating => "creating",
                Self::Connecting => "connecting",
                Self::Failed => "failed",
            }
        );
        let hollow = matches!(self, Self::Unknown | Self::Checking);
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
