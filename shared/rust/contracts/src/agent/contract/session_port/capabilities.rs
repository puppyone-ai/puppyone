//! Capability advertisement for Channel 1 (`AgentSessionPort`).
//!
//! The shared chat UI (`features/chat_session`) adapts strictly from
//! [`MachineCapabilities`] rather than branching on machine-type conditionals.
use super::controls::{
    SessionClosePolicy, SessionControlChoice, SessionControlKind, SessionControlSpec,
};
use crate::agent::contract::dto::{Model as RuntimeModel, RuntimeReadiness};
use crate::agent::contract::provider_catalog::{
    ProviderBillingMode, lookup_provider, provider_billing_mode,
};
use serde::{Deserialize, Serialize};

/// Legacy Channel 1 wire protocol version (original 7 RPCs, polling only).
pub const CHANNEL1_PROTOCOL_VERSION_V1: u32 = 1;
/// Current Channel 1 wire protocol version (per-model reasoning efforts,
/// session management, file references, model connections & account reads,
/// background process management, and live push event subscriptions).
pub const CHANNEL1_PROTOCOL_VERSION: u32 = 2;

const V1_PROTOCOL_OPS: &[&str] = &[
    "capabilities",
    "list_sessions",
    "get_runs",
    "submit",
    "receipt",
    "poll_events",
    "control",
];

fn default_protocol_version() -> u32 {
    CHANNEL1_PROTOCOL_VERSION_V1
}

/// Default per-turn image attachment count cap across all machines.
pub const DEFAULT_MAX_IMAGES_PER_TURN: usize = 4;
/// Default single-image payload limit (10 MiB decoded).
pub const DEFAULT_MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

/// Which peer machine hosts the Agent runtime behind an [`super::AgentSessionPort`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineKind {
    Local,
    // Existing clients and Server versions exchange this spelling.
    #[serde(rename = "remote_host")]
    RemoteComputer,
    Cloud,
}

impl MachineKind {
    /// The submitting client owns this turn's local IPC lease. Remote runtimes
    /// must acquire independent access on their own machine; never forward it.
    pub const fn accepts_client_lease(self, shared: bool) -> bool {
        matches!(self, Self::Local) && !shared
    }
}

/// Rich per-model metadata advertised by a Server's [`ProviderCapability`],
/// including supported reasoning effort levels and the model's default effort.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderModelInfo {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub is_default: bool,
    /// Supported reasoning effort levels (e.g. `["low", "medium", "high"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_efforts: Vec<String>,
    /// Default reasoning effort level when [`Self::reasoning_efforts`] is non-empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reasoning_effort: Option<String>,
}

impl ProviderModelInfo {
    /// Projects an engine [`RuntimeModel`] (from `RuntimeInspection::models`)
    /// into a Channel 1 [`ProviderModelInfo`], preserving per-model reasoning
    /// effort variants and default effort.
    pub fn from_runtime_model(model: &RuntimeModel) -> Self {
        let id = if !model.id.trim().is_empty() {
            model.id.clone()
        } else {
            model.model.clone()
        };
        let reasoning_efforts = model.variants.clone().unwrap_or_default();
        let default_reasoning_effort = model
            .default_variant
            .clone()
            .filter(|v| reasoning_efforts.iter().any(|e| e == v))
            .or_else(|| reasoning_efforts.first().cloned());
        Self {
            id,
            display_name: (!model.display_name.trim().is_empty())
                .then(|| model.display_name.clone()),
            description: (!model.description.trim().is_empty()).then(|| model.description.clone()),
            is_default: model.is_default,
            reasoning_efforts,
            default_reasoning_effort,
        }
    }

    /// Human-friendly model label falling back to [`Self::id`].
    pub fn display_label(&self) -> &str {
        self.display_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.id)
    }

    /// Validated default reasoning effort when reasoning efforts are advertised.
    pub fn effective_default_effort(&self) -> Option<&str> {
        if self.reasoning_efforts.is_empty() {
            return None;
        }
        self.default_reasoning_effort
            .as_deref()
            .filter(|d| self.reasoning_efforts.iter().any(|e| e == d))
            .or_else(|| self.reasoning_efforts.first().map(String::as_str))
    }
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
    /// Rich per-model metadata (including reasoning effort levels and defaults).
    /// Omitted by legacy v1 ServerConnections; callers should read via [`Self::resolved_models`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub model_infos: Vec<ProviderModelInfo>,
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
    /// Optional external account name advertised for cloud-CLI sign-in hints
    /// (e.g. `"ChatGPT"`, `"Claude"`, `"GitHub"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_name: Option<String>,
    /// Optional subscription / plan display name advertised for cloud-CLI
    /// cards (e.g. `"ChatGPT"`, `"Claude"`, `"GitHub Copilot"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_name: Option<String>,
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
        let cloud = lookup_provider(&id).and_then(|spec| spec.cloud);
        Self {
            id,
            display_name: display_name.into(),
            icon_key,
            models,
            model_infos: Vec::new(),
            modes,
            billing,
            supports_model_connections: billing.is_billed(),
            account_name: cloud.as_ref().map(|c| c.account_name.to_string()),
            plan_name: cloud.as_ref().map(|c| c.plan_name.to_string()),
        }
    }

    /// Builds a [`ProviderCapability`] carrying rich [`ProviderModelInfo`]
    /// entries (populating legacy `models` IDs in lockstep for v1 callers).
    pub fn from_catalog_with_models(
        id: impl Into<String>,
        display_name: impl Into<String>,
        icon_key: Option<String>,
        model_infos: Vec<ProviderModelInfo>,
        modes: Vec<String>,
    ) -> Self {
        let models = model_infos.iter().map(|m| m.id.clone()).collect();
        let mut cap = Self::from_catalog(id, display_name, icon_key, models, modes);
        cap.model_infos = model_infos;
        cap
    }

    /// Returns rich model entries when advertised, falling back cleanly to
    /// plain [`Self::models`] IDs for legacy v1 ServerConnections.
    pub fn resolved_models(&self) -> Vec<ProviderModelInfo> {
        if !self.model_infos.is_empty() {
            return self.model_infos.clone();
        }
        self.models
            .iter()
            .enumerate()
            .map(|(index, id)| ProviderModelInfo {
                id: id.clone(),
                display_name: None,
                description: None,
                is_default: index == 0,
                reasoning_efforts: Vec::new(),
                default_reasoning_effort: None,
            })
            .collect()
    }

    /// Looks up rich metadata for `model_id` (falling back to plain `models`).
    pub fn model_info(&self, model_id: &str) -> Option<ProviderModelInfo> {
        self.resolved_models()
            .into_iter()
            .find(|m| m.id == model_id)
    }

    /// Supported reasoning effort levels for `model_id` (empty if none).
    pub fn efforts_for_model(&self, model_id: &str) -> Vec<String> {
        self.model_info(model_id)
            .map(|m| m.reasoning_efforts)
            .unwrap_or_default()
    }

    /// Default reasoning effort for `model_id` when supported.
    pub fn default_effort_for_model(&self, model_id: &str) -> Option<String> {
        self.model_info(model_id)
            .and_then(|m| m.effective_default_effort().map(str::to_owned))
    }

    /// Projects this provider's models, active model's reasoning efforts, and
    /// modes into unified [`SessionControlSpec`]s for `SessionStatus::controls`.
    pub fn session_controls(
        &self,
        selected_model: Option<&str>,
        selected_effort: Option<&str>,
        selected_mode: Option<&str>,
    ) -> Vec<SessionControlSpec> {
        let mut controls = Vec::new();
        let resolved = self.resolved_models();
        let chosen_model = if !resolved.is_empty() {
            let active = selected_model
                .and_then(|id| resolved.iter().find(|m| m.id == id))
                .or_else(|| resolved.iter().find(|m| m.is_default))
                .or_else(|| resolved.first());
            controls.push(SessionControlSpec {
                kind: SessionControlKind::Model,
                label: "Model".into(),
                selected: active.map(|m| m.id.clone()),
                options: resolved
                    .iter()
                    .map(|m| SessionControlChoice {
                        value: m.id.clone(),
                        label: m.display_label().to_owned(),
                        description: m.description.clone(),
                        unavailable: false,
                    })
                    .collect(),
            });
            active
        } else {
            None
        };
        if let Some(model) = chosen_model
            && !model.reasoning_efforts.is_empty()
        {
            let selected = selected_effort
                .filter(|e| model.reasoning_efforts.iter().any(|opt| opt == e))
                .map(str::to_owned)
                .or_else(|| model.effective_default_effort().map(str::to_owned));
            controls.push(SessionControlSpec {
                kind: SessionControlKind::Effort,
                label: "Reasoning".into(),
                selected,
                options: model
                    .reasoning_efforts
                    .iter()
                    .map(|effort| SessionControlChoice {
                        value: effort.clone(),
                        label: effort.clone(),
                        description: None,
                        unavailable: false,
                    })
                    .collect(),
            });
        }
        if !self.modes.is_empty() {
            let selected = selected_mode
                .filter(|m| self.modes.iter().any(|opt| opt == m))
                .or_else(|| self.modes.first().map(String::as_str))
                .map(str::to_owned);
            controls.push(SessionControlSpec {
                kind: SessionControlKind::Mode,
                label: "Mode".into(),
                selected,
                options: self
                    .modes
                    .iter()
                    .map(|mode| SessionControlChoice {
                        value: mode.clone(),
                        label: mode.clone(),
                        description: None,
                        unavailable: false,
                    })
                    .collect(),
            });
        }
        controls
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

/// Summary discovery never starts runtime adapters. Detailed discovery
/// additionally checks sign-in and resolves each runnable Agent's models.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentCatalogMode {
    Summary,
    Detailed,
}

/// Public Server evidence. An installation alone does not imply a valid login.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentAvailability {
    Detected,
    Ready,
    SignInRequired,
    NotInstalled,
    #[serde(other)]
    Unavailable,
}

/// Deliberately excludes local executable paths, accounts and diagnostics.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentListing {
    pub id: String,
    pub display_name: String,
    pub icon_key: Option<String>,
    pub availability: AgentAvailability,
    /// The target Server has an allowlisted interactive sign-in launcher.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_sign_in: bool,
}

/// Complete Channel 1 capability manifest returned by `AgentSessionPort::capabilities()`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MachineCapabilities {
    pub machine_kind: MachineKind,
    #[serde(default)]
    pub providers: Vec<ProviderCapability>,
    /// None for legacy manifests and single-runtime inspections. Some([])
    /// means this Server knows there are no Agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_list: Option<Vec<AgentListing>>,
    /// The readiness of the one runtime asked about (`capabilities` with a
    /// `runtime_id`): it says why that runtime has no provider here (not
    /// signed in, not installed). Absent for the whole manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_readiness: Option<Box<RuntimeReadiness>>,
    #[serde(default)]
    pub attachments: AttachmentCapabilities,
    #[serde(default)]
    pub collaboration: CollaborationCapabilities,
    pub supports_steer: bool,
    /// Ordinary Submit while busy is a new queued turn, not a Steer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub supports_queue: bool,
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
    /// Channel 1 wire protocol version advertised by the Server (`1` when omitted
    /// by older v1 ServerConnections).
    #[serde(default = "default_protocol_version")]
    pub protocol_version: u32,
    /// Explicit Channel 1 wire operation names supported by this Server (empty
    /// when omitted by older v1 ServerConnections).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supported_ops: Vec<String>,
}

impl Default for MachineCapabilities {
    fn default() -> Self {
        Self {
            machine_kind: MachineKind::Local,
            providers: Vec::new(),
            agent_list: None,
            runtime_readiness: None,
            attachments: AttachmentCapabilities::default(),
            collaboration: CollaborationCapabilities::default(),
            supports_steer: false,
            supports_queue: false,
            supports_questions: false,
            supports_approvals: true,
            supports_durable_cursor: true,
            supports_compute_wake: false,
            supports_model_connections: false,
            supports_slash_commands: false,
            delayed_loading_reveal_ms: 0,
            close_policy: SessionClosePolicy::AlwaysAllow,
            reports_session_state: false,
            protocol_version: CHANNEL1_PROTOCOL_VERSION_V1,
            supported_ops: Vec::new(),
        }
    }
}

impl MachineCapabilities {
    /// This extension is opt-in. An empty v2 operation list can only imply
    /// the baseline operations, never support for persisting a choice.
    pub fn supports_chat_computer(&self) -> bool {
        self.machine_kind == MachineKind::Local
            && self.supported_ops.iter().any(|op| op == "chat_computer")
    }

    pub fn supports_chat_directory(&self) -> bool {
        self.supports_chat_computers() && self.supported_ops.iter().any(|op| op == "chat_directory")
    }

    pub fn supports_chat_computers(&self) -> bool {
        self.machine_kind == MachineKind::Local
            && self.supported_ops.iter().any(|op| op == "chat_computers")
    }

    /// Standard capability profile for Local (`This Computer`) runtimes.
    pub fn local(providers: Vec<ProviderCapability>, supports_steer: bool, supports_questions: bool) -> Self {
        Self {
            machine_kind: MachineKind::Local,
            providers,
            agent_list: None,
            runtime_readiness: None,
            attachments: AttachmentCapabilities {
                images: true,
                files: true,
                max_images: DEFAULT_MAX_IMAGES_PER_TURN,
                max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
                staging: false,
            },
            collaboration: CollaborationCapabilities::default(),
            supports_steer,
            supports_queue: false,
            supports_questions,
            supports_approvals: true,
            supports_durable_cursor: false,
            supports_compute_wake: false,
            supports_model_connections: true,
            supports_slash_commands: true,
            delayed_loading_reveal_ms: 0,
            close_policy: SessionClosePolicy::ConfirmWhileRunning,
            reports_session_state: false,
            protocol_version: CHANNEL1_PROTOCOL_VERSION_V1,
            supported_ops: Vec::new(),
        }
    }

    /// Standard capability profile for a remote computer (`Other Computer` / self-hosted VPS)
    /// connected over `russh` `puppyone-agent-session`.
    pub fn remote_computer(providers: Vec<ProviderCapability>) -> Self {
        Self {
            machine_kind: MachineKind::RemoteComputer,
            providers,
            agent_list: None,
            runtime_readiness: None,
            attachments: AttachmentCapabilities {
                images: true,
                files: true,
                max_images: DEFAULT_MAX_IMAGES_PER_TURN,
                max_image_bytes: DEFAULT_MAX_IMAGE_BYTES,
                staging: false,
            },
            collaboration: CollaborationCapabilities::default(),
            supports_steer: false,
            supports_queue: false,
            supports_questions: true,
            supports_approvals: true,
            supports_durable_cursor: true,
            supports_compute_wake: false,
            supports_model_connections: false,
            supports_slash_commands: false,
            delayed_loading_reveal_ms: 0,
            close_policy: SessionClosePolicy::AlwaysAllow,
            reports_session_state: false,
            protocol_version: CHANNEL1_PROTOCOL_VERSION_V1,
            supported_ops: Vec::new(),
        }
    }

    /// Standard capability profile for a Cloud Computer running PuppyOne Server.
    pub fn cloud_computer(providers: Vec<ProviderCapability>) -> Self {
        Self {
            machine_kind: MachineKind::Cloud,
            providers,
            agent_list: None,
            runtime_readiness: None,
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
            supports_queue: false,
            supports_questions: true,
            supports_approvals: true,
            supports_durable_cursor: true,
            supports_compute_wake: true,
            supports_model_connections: false,
            supports_slash_commands: false,
            delayed_loading_reveal_ms: 150,
            close_policy: SessionClosePolicy::AlwaysAllow,
            reports_session_state: false,
            protocol_version: CHANNEL1_PROTOCOL_VERSION_V1,
            supported_ops: Vec::new(),
        }
    }

    /// Whether the Server advertises Channel 1 protocol v2 or newer.
    pub fn supports_protocol_v2(&self) -> bool {
        self.protocol_version >= CHANNEL1_PROTOCOL_VERSION
    }

    /// Whether the Server supports Channel 1 wire operation `op`.
    ///
    /// Legacy v1 servers omit `supported_ops` and advertise `protocol_version == 1`,
    /// so only the 7 original v1 ops return `true`.
    pub fn supports_op(&self, op: &str) -> bool {
        if !self.supported_ops.is_empty() {
            return self.supported_ops.iter().any(|known| known == op);
        }
        if self.protocol_version >= CHANNEL1_PROTOCOL_VERSION {
            return true;
        }
        V1_PROTOCOL_OPS.contains(&op)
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
