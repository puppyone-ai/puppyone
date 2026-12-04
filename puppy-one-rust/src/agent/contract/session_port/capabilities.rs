//! Capability advertisement for Channel 1 (`AgentSessionPort`).
//!
//! The shared chat UI (`features/chat_session`) adapts strictly from
//! [`MachineCapabilities`] rather than branching on machine-type conditionals.
use serde::{Deserialize, Serialize};

/// Default per-turn image attachment count cap across all machines.
pub const DEFAULT_MAX_IMAGES_PER_TURN: usize = 4;
/// Default single-image payload limit (10 MiB decoded).
pub const DEFAULT_MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

/// Which peer machine hosts the Agent runtime behind an [`super::AgentSessionPort`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineKind {
    Local,
    RemoteHost,
    Cloud,
}

/// One concrete Agent provider available on a machine (e.g. `claude-code`,
/// `codex`, `opencode`, `puppyone-agent`, `cloud-pi`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderCapability {
    pub id: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<String>,
}

/// Attachment affordances advertised by a machine's Channel 1 adapter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AttachmentCapabilities {
    pub images: bool,
    pub files: bool,
    pub max_images: usize,
    pub max_image_bytes: u64,
}

impl Default for AttachmentCapabilities {
    fn default() -> Self {
        Self {
            images: true,
            files: false,
            max_images: DEFAULT_MAX_IMAGES_PER_TURN,
            max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
        }
    }
}

/// Team collaboration affordances (project-shared channels, takeover, sender attribution).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CollaborationCapabilities {
    pub team_visibility: bool,
    pub takeover: bool,
    pub multi_sender: bool,
}

/// Complete Channel 1 capability manifest returned by `AgentSessionPort::capabilities()`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MachineCapabilities {
    pub machine_kind: MachineKind,
    #[serde(default)]
    pub providers: Vec<ProviderCapability>,
    #[serde(default)]
    pub attachments: AttachmentCapabilities,
    #[serde(default)]
    pub collaboration: CollaborationCapabilities,
    pub supports_steer: bool,
    pub supports_questions: bool,
    pub supports_approvals: bool,
    pub supports_durable_cursor: bool,
}

impl Default for MachineCapabilities {
    fn default() -> Self {
        Self {
            machine_kind: MachineKind::Local,
            providers: Vec::new(),
            attachments: AttachmentCapabilities::default(),
            collaboration: CollaborationCapabilities::default(),
            supports_steer: false,
            supports_questions: false,
            supports_approvals: true,
            supports_durable_cursor: true,
        }
    }
}

impl MachineCapabilities {
    /// Standard capability profile for Local (`This Computer`) runtimes.
    pub fn local(providers: Vec<ProviderCapability>, supports_steer: bool, supports_questions: bool) -> Self {
        Self {
            machine_kind: MachineKind::Local,
            providers,
            attachments: AttachmentCapabilities {
                images: true,
                files: true,
                max_images: DEFAULT_MAX_IMAGES_PER_TURN,
                max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
            },
            collaboration: CollaborationCapabilities::default(),
            supports_steer,
            supports_questions,
            supports_approvals: true,
            supports_durable_cursor: false,
        }
    }

    /// Standard capability profile for a Remote Host (`Other Computer` / self-hosted VPS)
    /// connected over `russh` `puppyone-agent-session`.
    pub fn remote_host(providers: Vec<ProviderCapability>) -> Self {
        Self {
            machine_kind: MachineKind::RemoteHost,
            providers,
            attachments: AttachmentCapabilities {
                images: true,
                files: true,
                max_images: DEFAULT_MAX_IMAGES_PER_TURN,
                max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
            },
            collaboration: CollaborationCapabilities::default(),
            supports_steer: true,
            supports_questions: false,
            supports_approvals: true,
            supports_durable_cursor: true,
        }
    }

    /// Standard capability profile for PuppyOne Cloud hosted sandboxes (`cloud-pi`).
    pub fn cloud_hosted() -> Self {
        Self {
            machine_kind: MachineKind::Cloud,
            providers: vec![ProviderCapability {
                id: "cloud-pi".into(),
                display_name: "PuppyOne Agent".into(),
                icon_key: Some("puppyone-agent".into()),
                models: Vec::new(),
                modes: Vec::new(),
            }],
            attachments: AttachmentCapabilities {
                images: true,
                files: false,
                max_images: DEFAULT_MAX_IMAGES_PER_TURN,
                max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
            },
            collaboration: CollaborationCapabilities {
                team_visibility: true,
                takeover: true,
                multi_sender: true,
            },
            supports_steer: false,
            supports_questions: false,
            supports_approvals: true,
            supports_durable_cursor: true,
        }
    }

    /// Whether this machine exposes more than one selectable Agent provider.
    pub fn supports_provider_picker(&self) -> bool {
        self.providers.len() > 1
    }
}
