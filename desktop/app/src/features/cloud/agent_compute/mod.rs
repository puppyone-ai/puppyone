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
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
pub mod login;
pub mod loopback_relay;
pub mod picker_rows;
pub mod readiness;
mod setup_flow;
pub mod status_row;
pub mod store;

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
    PersonalAgentSelection, PersonalAgentStore, PersonalVmState, ProjectPersonalAgent,
    global_personal_agent, issue_exec_ticket_with_wake, open_and_wait_until_running,
    run_personal_byo_turn, spawn_personal_byo_stream_turn, try_is_vm_running, try_selected_agent,
};

use crate::agent::connections::legacy_local_agent_inventory::Installation;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::workspace::cloud::agent_compute_api::CliAgentId;
use std::path::PathBuf;

// How the chat names the CLIs; the session port (po-session) names them the
// same way, from the provider catalog.
pub use po_session::features::session_ports::cloud_byo::{
    cloud_byo_installation_id, reasoning_effort_as_str, reasoning_effort_from_str,
};

/// The CLIs a member can bring to a Cloud Computer, in picker order: every
/// registered cloud-capable provider. Each one is downloaded into the
/// member's own VM the first time it is chosen there.
pub fn default_cloud_byo_agents() -> Vec<CliAgentId> {
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
    crate::agent::contract::provider_catalog::cloud_providers()
        .iter()
        .filter_map(|spec| CliAgentId::parse(spec.id.as_str()))
        .collect()
}
/// The CLI a Cloud chat falls back to when its record names none: the first
/// in picker order.
pub fn default_cloud_byo_agent() -> CliAgentId {
    default_cloud_byo_agents()
        .first()
        .copied()
        .expect("a cloud-capable provider is registered")
}

/// Parses a Cloud Computer picker agent id (canonical or legacy `cloud-byo-*`
/// alias) into a [`CliAgentId`]. Returns `None` for the Hosted `Puppyone Agent`
/// installation id.
pub fn cloud_byo_agent_from_installation_id(id: &str) -> Option<CliAgentId> {
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
    po_session::features::session_ports::cloud_byo::cloud_byo_agent_from_installation_id(id)
}

/// Human-facing label for a Personal BYO CLI, read from [`provider_catalog`].
pub fn cli_label(cli: CliAgentId) -> String {
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
    po_session::features::session_ports::cloud_byo::cli_label(cli)
}

/// Brand mark icon key matching [`crate::ui::agent_brand_mark`], read from
/// [`provider_catalog`].
pub fn cli_icon_key(cli: CliAgentId) -> String {
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
    po_session::features::session_ports::cloud_byo::cli_icon_key(cli)
}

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
