//! Capability advertisement for Channel 1 (`AgentSessionPort`).
//!
//! The shared chat UI (`features/chat_session`) adapts strictly from
//! [`MachineCapabilities`] rather than branching on machine-type conditionals.
use super::controls::SessionClosePolicy;
use crate::agent::contract::provider_catalog::{ProviderBillingMode, provider_billing_mode};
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
    /// Billing ownership follows the Provider (Built-in = `ManagedBilled`,
    /// third-party CLIs = `BringOwn`), orthogonal to Local/Remote/Cloud host.
    #[serde(default)]
    pub billing: ProviderBillingMode,
    /// Whether this Provider exposes client-side `ModelConnections` wallet /
    /// custom-route selection.
    #[serde(default)]
    pub supports_model_connections: bool,
}

impl ProviderCapability {
    /// Builds a [`ProviderCapability`] whose billing mode and client-side
    /// `ModelConnections` support follow the canonical provider catalog
    /// (`ManagedBilled` for PuppyOne Built-in, `BringOwn` for third-party CLIs).
    pub fn from_catalog(
        id: impl Into<String>,
        display_name: impl Into<String>,
        icon_key: Option<String>,
        models: Vec<String>,
        modes: Vec<String>,
    ) -> Self {
        let id = id.into();
        let billing = provider_billing_mode(&id);
        Self {
            id,
            display_name: display_name.into(),
            icon_key,
            models,
            modes,
            billing,
            supports_model_connections: billing.is_billed(),
        }
    }

    /// Derives billing mode from the canonical provider catalog when not
    /// explicitly set.
    pub fn resolved_billing(&self) -> ProviderBillingMode {
        if self.billing.is_billed() {
            ProviderBillingMode::ManagedBilled
        } else {
            provider_billing_mode(&self.id)
        }
    }
}

/// Attachment affordances advertised by a machine's Channel 1 adapter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AttachmentCapabilities {
    pub images: bool,
    pub files: bool,
    pub max_images: usize,
    pub max_image_bytes: u64,
    /// The machine stages dropped, pasted and picked files itself and keeps
    /// them as the draft's references ([`super::SessionCommand::StageFiles`]);
    /// otherwise the client sends images inline with the turn.
    #[serde(default)]
    pub staging: bool,
}

impl Default for AttachmentCapabilities {
    fn default() -> Self {
        Self {
            images: true,
            files: false,
            max_images: DEFAULT_MAX_IMAGES_PER_TURN,
            max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
            staging: false,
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
    #[serde(default)]
    pub supports_compute_wake: bool,
    #[serde(default)]
    pub supports_model_connections: bool,
    #[serde(default)]
    pub supports_slash_commands: bool,
    #[serde(default)]
    pub delayed_loading_reveal_ms: u64,
    #[serde(default)]
    pub close_policy: SessionClosePolicy,
    /// The machine reports its Agent state ([`super::SessionStatus::agent`])
    /// and takes [`super::SessionCommand`]s: the chat drives its runtime
    /// discovery, session preparation and routing, and the Agent state
    /// decides readiness, loading and the composer.
    #[serde(default)]
    pub reports_session_state: bool,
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
            supports_compute_wake: false,
            supports_model_connections: false,
            supports_slash_commands: false,
            delayed_loading_reveal_ms: 0,
            close_policy: SessionClosePolicy::AlwaysAllow,
            reports_session_state: false,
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
                staging: false,
            },
            collaboration: CollaborationCapabilities::default(),
            supports_steer,
            supports_questions,
            supports_approvals: true,
            supports_durable_cursor: false,
            supports_compute_wake: false,
            supports_model_connections: true,
            supports_slash_commands: true,
            delayed_loading_reveal_ms: 0,
            close_policy: SessionClosePolicy::ConfirmWhileRunning,
            reports_session_state: false,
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
                staging: false,
            },
            collaboration: CollaborationCapabilities::default(),
            supports_steer: false,
            supports_questions: true,
            supports_approvals: true,
            supports_durable_cursor: true,
            supports_compute_wake: false,
            supports_model_connections: false,
            supports_slash_commands: false,
            delayed_loading_reveal_ms: 0,
            close_policy: SessionClosePolicy::AlwaysAllow,
            reports_session_state: false,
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
                billing: ProviderBillingMode::ManagedBilled,
                supports_model_connections: false,
            }],
            attachments: AttachmentCapabilities {
                images: true,
                files: false,
                max_images: DEFAULT_MAX_IMAGES_PER_TURN,
                max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
                staging: false,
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
            supports_compute_wake: true,
            supports_model_connections: false,
            supports_slash_commands: false,
            delayed_loading_reveal_ms: 150,
            close_policy: SessionClosePolicy::BlockWhileUnconfirmed,
            reports_session_state: false,
        }
    }

    /// Standard capability profile for a Cloud Personal BYO Agent running
    /// inside the caller's own Personal Agent VM over `execd`.
    pub fn cloud_byo(provider: ProviderCapability) -> Self {
        Self {
            machine_kind: MachineKind::Cloud,
            providers: vec![provider],
            attachments: AttachmentCapabilities {
                images: true,
                files: false,
                max_images: DEFAULT_MAX_IMAGES_PER_TURN,
                max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
                staging: false,
            },
            collaboration: CollaborationCapabilities::default(),
            supports_steer: false,
            supports_questions: false,
            supports_approvals: false,
            supports_durable_cursor: false,
            supports_compute_wake: false,
            supports_model_connections: false,
            supports_slash_commands: false,
            delayed_loading_reveal_ms: 0,
            close_policy: SessionClosePolicy::ConfirmWhileRunning,
            reports_session_state: false,
        }
    }

    /// Whether this machine exposes more than one selectable Agent provider.
    pub fn supports_provider_picker(&self) -> bool {
        self.providers.len() > 1
    }

    /// Whether the active Provider (or any advertised Provider when unset) is
    /// PuppyOne's managed-billed Built-in Provider.
    pub fn active_provider_is_billed(&self, selected_provider_id: Option<&str>) -> bool {
        if let Some(id) = selected_provider_id {
            if let Some(p) = self.providers.iter().find(|p| p.id == id) {
                return p.resolved_billing().is_billed();
            }
            return provider_billing_mode(id).is_billed();
        }
        self.providers
            .first()
            .is_some_and(|p| p.resolved_billing().is_billed())
    }

    /// Whether the active Provider enables the client-side `ModelConnections`
    /// compute & wallet dock.
    pub fn active_provider_supports_model_connections(
        &self,
        selected_provider_id: Option<&str>,
    ) -> bool {
        if let Some(id) = selected_provider_id
            && let Some(p) = self.providers.iter().find(|p| p.id == id)
        {
            return p.supports_model_connections;
        }
        self.providers
            .first()
            .map(|p| p.supports_model_connections)
            .unwrap_or(self.supports_model_connections)
    }
}
