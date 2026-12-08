//! Cloud Agent Compute feature modules:
//! - [`store`]: global store, lazy wake/discovery/install, and turn streaming
//! - [`login`]: browser PKCE and device-code OAuth login + logout
//! - [`loopback_relay`]: local `127.0.0.1` OAuth callback listener & device poller
//! - [`readiness`]: where one CLI stands on one computer (shared by menu and row)
//! - [`setup_flow`]: one sign-in request that wakes, installs, then signs in
//! - [`status_row`]: the one status line under the composer
//! - [`picker_rows`]: Cloud model picker rows, trigger summaries, and the
//!   first-use sign-in card
//! - [`errors`]: localized plain-language error copy and diagnostics logging

pub mod errors;
pub mod login;
pub mod loopback_relay;
pub mod picker_rows;
pub mod readiness;
mod setup_flow;
pub mod status_row;
pub mod store;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;

#[allow(unused_imports)]
pub use login::ActiveOAuthFlow;
#[allow(unused_imports)]
pub use loopback_relay::{
    LoopbackOAuthRelay, LoopbackRelayError, OAuthFlowError, complete_oauth_via_loopback,
    poll_device_code_auth,
};
pub use picker_rows::{
    cloud_active_installation, cloud_pinned_byo_session_menu, cloud_pinned_byo_trigger_summary,
    cloud_session_menu, cloud_trigger_summary, cloud_visible_installations,
};
#[allow(unused_imports)]
pub use readiness::{
    CloudCliReadiness, cli_account_name, cli_plan_name, cloud_cli_readiness, preferred_auth_method,
};
#[allow(unused_imports)]
pub use status_row::{
    CloudStatusRow, StatusAction, StatusTone, cloud_computer_name, cloud_status_row_model,
    render_cloud_status_row,
};
#[allow(unused_imports)]
pub use store::{
    PersonalAgentSelection, PersonalAgentStore, PersonalByoStreamHandle, PersonalVmState,
    ProjectPersonalAgent, global_personal_agent, issue_exec_ticket_with_wake,
    open_and_wait_until_running, run_personal_byo_turn, spawn_personal_byo_stream_turn,
    try_is_vm_running, try_selected_agent,
};

use crate::agent::connections::legacy_local_agent_inventory::Installation;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::workspace::cloud::agent_compute_api::{CliAgentId, ReasoningEffort};
use std::path::PathBuf;

/// The CLIs a member can bring to a Cloud Computer. Each one is downloaded
/// into the member's own VM the first time it is chosen there.
pub const DEFAULT_CLOUD_BYO_AGENTS: &[CliAgentId] =
    &[CliAgentId::Codex, CliAgentId::Claude, CliAgentId::Copilot];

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

/// Brand mark icon key matching [`crate::ui::agent_brand_mark`].
pub const fn cli_icon_key(cli: CliAgentId) -> &'static str {
    match cli {
        CliAgentId::Codex => "codex",
        CliAgentId::Claude => "claude",
        CliAgentId::Copilot => "github-copilot",
    }
}

/// Runtime enum matching a Personal BYO CLI.
pub const fn cli_runtime(cli: CliAgentId) -> Runtime {
    match cli {
        CliAgentId::Codex => Runtime::Codex,
        CliAgentId::Claude => Runtime::Claude,
        CliAgentId::Copilot => Runtime::Copilot,
    }
}

/// Synthetic [`Installation`] entry representing one Personal BYO CLI in a
/// Cloud Computer's model picker.
pub fn cloud_byo_installation(cli: CliAgentId) -> Installation {
    Installation {
        runtime: cli_runtime(cli),
        id: cloud_byo_installation_id(cli),
        label: cli_label(cli).into(),
        executable: PathBuf::new(),
        chat: true,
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
