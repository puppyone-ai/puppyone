//! The user's own CLIs on a cloud computer, as the picker and the chat name
//! them: installation ids, labels, brand marks and the effort wire strings.
use crate::workspace::cloud::agent_compute_api::{CliAgentId, ReasoningEffort};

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
    CliAgentId::parse(id)
}

/// Human-facing label for a Personal BYO CLI, read from the provider catalog
/// (the app registers it at start); its raw id when nothing is registered.
pub fn cli_label(cli: CliAgentId) -> String {
    po_contracts::agent::contract::provider_catalog::canonical_display_name(cli.as_str())
        .unwrap_or_else(|| cli.as_str().to_owned())
}

/// Brand mark icon key (the desktop's `ui::agent_brand_mark`), read from the
/// provider catalog; its raw id when nothing is registered.
pub fn cli_icon_key(cli: CliAgentId) -> String {
    po_contracts::agent::contract::provider_catalog::canonical_icon_key(cli.as_str())
        .unwrap_or_else(|| cli.as_str().to_owned())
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
