//! The user's own CLIs on a cloud computer, as the picker and the chat name
//! them: installation ids, labels, brand marks and the effort wire strings.
use crate::workspace::cloud::agent_compute_api::{CliAgentId, ReasoningEffort};

/// Installation id for a Personal BYO CLI inside the Cloud Computer model picker.
pub const fn cloud_byo_installation_id(cli: CliAgentId) -> &'static str {
    match cli {
        CliAgentId::Codex => "cloud-byo-codex",
        CliAgentId::Claude => "cloud-byo-claude",
        CliAgentId::Copilot => "cloud-byo-copilot",
    }
}

/// Parses a Cloud Computer picker agent id into a [`CliAgentId`].
/// Returns `None` for the Hosted `Puppyone Agent` installation id.
pub fn cloud_byo_agent_from_installation_id(id: &str) -> Option<CliAgentId> {
    match id {
        "cloud-byo-codex" | "codex" => Some(CliAgentId::Codex),
        "cloud-byo-claude" | "claude" => Some(CliAgentId::Claude),
        "cloud-byo-copilot" | "copilot" | "github-copilot" => Some(CliAgentId::Copilot),
        _ => None,
    }
}

/// Human-facing label for a Personal BYO CLI.
pub const fn cli_label(cli: CliAgentId) -> &'static str {
    match cli {
        CliAgentId::Codex => "Codex",
        CliAgentId::Claude => "Claude Code",
        CliAgentId::Copilot => "GitHub Copilot",
    }
}

/// Brand mark icon key (the desktop's `ui::agent_brand_mark`).
pub const fn cli_icon_key(cli: CliAgentId) -> &'static str {
    match cli {
        CliAgentId::Codex => "codex",
        CliAgentId::Claude => "claude",
        CliAgentId::Copilot => "github-copilot",
    }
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
