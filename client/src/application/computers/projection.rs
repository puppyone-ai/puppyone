//! Non-authorizing directory rows for language bindings. A display label,
//! a last-seen time or a cached icon is never a connection capability.
use super::{Availability, Operation, PeerPresence, PeerView, directory::ComputerDirectory};
use serde::Serialize;

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ComputerSummary<'a> {
    pub device_id: &'a str,
    pub registration_id: &'a str,
    pub name: &'a str,
    pub platform: &'a str,
    pub status: PeerPresence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub screen_disabled: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub screen_control_disabled: bool,
    /// This flag describes the computer-wide grant, never a folder shell.
    /// Omit it when the device is offline or its catalogue cannot be trusted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commands_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachments: Option<&'a [super::attached_devices::Attachment]>,
    pub folders: Vec<FolderSummary<'a>>,
}

#[derive(Serialize, Debug)]
pub struct FolderSummary<'a> {
    pub id: &'a str,
    /// The grant revision is an opaque identity in JS, not a floating-point number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    pub name: &'a str,
    pub writable: bool,
    pub agent: bool,
    pub terminal: bool,
    pub home: bool,
}

impl<'a> From<PeerView<'a>> for ComputerSummary<'a> {
    fn from(peer: PeerView<'a>) -> Self {
        let device = peer.device;
        let disabled = |key: &str| device.client_disabled.iter().any(|item| item == key);
        Self {
            device_id: &device.id,
            registration_id: device.registration(),
            name: &device.name,
            platform: &device.platform,
            status: peer.presence,
            last_seen_at: device
                .last_seen_at
                .as_deref()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                .map(|time| time.timestamp_millis()),
            screen_disabled: disabled("screen"),
            screen_control_disabled: disabled("screen.control"),
            commands_enabled: match device.availability(Operation::ExecuteOnComputer) {
                Availability::Ready => Some(true),
                Availability::NotGranted | Availability::Disabled => Some(false),
                _ => None,
            },
            attachments: device.attachments.as_deref(),
            folders: peer
                .paths
                .into_iter()
                .map(|folder| {
                    let access = folder.access();
                    FolderSummary {
                        id: &folder.id,
                        revision: (folder.revision != 0).then(|| folder.revision.to_string()),
                        name: &folder.name,
                        writable: access.write,
                        agent: access.execution.agent,
                        terminal: access.execution.terminal,
                        home: folder.is_home,
                    }
                })
                .collect(),
        }
    }
}

impl ComputerDirectory {
    pub fn summaries(&self) -> Vec<ComputerSummary<'_>> {
        self.peers().map(ComputerSummary::from).collect()
    }
}
