//! The user's own CLIs on a cloud computer, as the picker and the chat name
//! them: which ones there are, installation ids, labels, brand marks and the
//! effort wire strings. Names come from po-agent's provider catalog, which
//! registers itself on first use.
use crate::agent::contract::provider_catalog;
use crate::agent::host::provider_registry::ensure_builtin_providers_registered;
use crate::workspace::cloud::agent_compute_api::{CliAgentId, ReasoningEffort};

/// The CLIs a member can bring to a cloud computer, in picker order: every
/// registered cloud-capable provider. Each one is installed on the member's
/// own computer the first time it is chosen there.
pub fn default_cloud_byo_agents() -> Vec<CliAgentId> {
    ensure_builtin_providers_registered();
    provider_catalog::cloud_providers()
        .iter()
        .filter_map(|spec| CliAgentId::parse(spec.id.as_str()))
        .collect()
}

/// The CLI a cloud chat falls back to when its record names none: the first
/// in picker order.
pub fn default_cloud_byo_agent() -> CliAgentId {
    default_cloud_byo_agents()
        .first()
        .copied()
        .expect("a cloud-capable provider is registered")
}

/// Installation id for a Personal BYO CLI inside the Cloud Computer model
/// picker: PuppyOne's own provider id (no `cloud-byo-` host prefix; the host
/// is a separate parameter).
pub const fn cloud_byo_installation_id(cli: CliAgentId) -> &'static str {
    cli.provider_id()
}

/// Parses a Cloud Computer picker agent id (canonical or legacy `cloud-byo-*`
/// alias) into a [`CliAgentId`]. Returns `None` for the Hosted `Puppyone Agent`
/// installation id.
pub fn cloud_byo_agent_from_installation_id(id: &str) -> Option<CliAgentId> {
    ensure_builtin_providers_registered();
    CliAgentId::parse(id)
}

/// Human-facing label for a Personal BYO CLI, read from the provider catalog.
pub fn cli_label(cli: CliAgentId) -> String {
    ensure_builtin_providers_registered();
    provider_catalog::canonical_display_name(cli.as_str())
        .unwrap_or_else(|| cli.as_str().to_owned())
}

/// Brand mark icon key (the desktop's `ui::agent_brand_mark`), read from the
/// provider catalog.
pub fn cli_icon_key(cli: CliAgentId) -> String {
    ensure_builtin_providers_registered();
    provider_catalog::canonical_icon_key(cli.as_str()).unwrap_or_else(|| cli.as_str().to_owned())
}

/// Parses a lowercase effort wire string into [`ReasoningEffort`].
pub fn reasoning_effort_from_str(value: &str) -> Option<ReasoningEffort> {
    match value.trim().to_ascii_lowercase().as_str() {
        "none" => Some(ReasoningEffort::None),
        "minimal" => Some(ReasoningEffort::Minimal),
        "low" => Some(ReasoningEffort::Low),
        "medium" => Some(ReasoningEffort::Medium),
        "high" => Some(ReasoningEffort::High),
        "xhigh" | "extra_high" | "extra-high" => Some(ReasoningEffort::Xhigh),
        "max" => Some(ReasoningEffort::Max),
        _ => None,
    }
}

/// Wire string for a [`ReasoningEffort`].
pub const fn reasoning_effort_as_str(effort: ReasoningEffort) -> &'static str {
    match effort {
        ReasoningEffort::None => "none",
        ReasoningEffort::Minimal => "minimal",
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
        ReasoningEffort::Xhigh => "xhigh",
        ReasoningEffort::Max => "max",
    }
}
