//! Cloud Agent Compute in the window: the person's own CLIs on their cloud
//! computers. What they are and how they get ready lives in core
//! (`po_session::…::cloud_byo::agent_compute`); here are the window's parts:
//! - [`store`]: the GPUI entity that drives core's [`PersonalAgents`];
//! - [`status_row`]: draws the one status line under the composer;
//! - [`picker_rows`]: the Cloud model picker's rows, trigger summaries and the
//!   first-use sign-in card.

#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
pub mod picker_rows;
pub mod status_row;
pub mod store;

pub use picker_rows::{
    cloud_active_installation, cloud_pinned_byo_session_menu, cloud_pinned_byo_trigger_summary,
    cloud_session_menu, cloud_trigger_summary, cloud_visible_installations,
};
#[allow(unused_imports)]
pub use po_session::features::session_ports::cloud_byo::agent_compute::{
    ActiveOAuthFlow, CloudCliReadiness, CloudStatusRow, LoopbackOAuthRelay, LoopbackRelayError,
    OAuthFlowError, PersonalAgentSelection, PersonalAgents, PersonalVmState, ProjectPersonalAgent,
    StatusAction, StatusTone, cli_account_name, cli_plan_name, cloud_cli_readiness,
    cloud_status_row_for, cloud_status_row_model, complete_oauth_via_loopback,
    issue_exec_ticket_with_wake, open_and_wait_until_running, poll_device_code_auth,
    preferred_auth_method, run_personal_byo_turn, spawn_personal_byo_stream_turn, starter,
};
#[allow(unused_imports)]
pub use status_row::{cloud_computer_name, render_cloud_status_row};
#[allow(unused_imports)]
pub use store::{PersonalAgentStore, global_personal_agent, try_is_vm_running, try_selected_agent};

use crate::agent::connections::legacy_local_agent_inventory::Installation;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::workspace::cloud::agent_compute_api::CliAgentId;
use std::path::PathBuf;

// How the chat names the CLIs: core names them from po-agent's provider
// catalog (the same names the session port records).
pub use po_session::features::session_ports::cloud_byo::{
    cli_icon_key, cli_label, cloud_byo_agent_from_installation_id, cloud_byo_installation_id,
    default_cloud_byo_agent, default_cloud_byo_agents, reasoning_effort_as_str,
    reasoning_effort_from_str,
};

/// The provider handle of a Personal BYO CLI.
pub fn cli_runtime(cli: CliAgentId) -> Runtime {
    Runtime::from_icon_key(cli.provider_id()).expect("cloud CLIs are registered providers")
}

/// Synthetic [`Installation`] entry representing one Personal BYO CLI in a
/// Cloud Computer's model picker.
pub fn cloud_byo_installation(cli: CliAgentId) -> Installation {
    Installation {
        runtime: cli_runtime(cli),
        id: cloud_byo_installation_id(cli),
        label: cli_label(cli),
        executable: PathBuf::new(),
        chat: true,
    }
}
