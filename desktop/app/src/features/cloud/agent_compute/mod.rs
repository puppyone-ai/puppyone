//! A cloud computer's own Agent CLIs in the window. What they are and how
//! they get ready lives in core (`po_client::…::cloud_computer`): every new
//! cloud computer runs a PuppyOne Host that keeps them installed, and each
//! one signs in there in a terminal. Here are the window's parts:
//! - [`store`]: the GPUI entity that drives core's [`ComputerAgents`];
//! - [`status_row`]: draws the one status line under the composer;
//! - [`picker_rows`]: the Cloud model picker's rows, trigger summaries and the
//!   first-use sign-in card.

#[cfg(test)]
#[path = "../../../../../../tests/regression/cloud/integration/po_app/cloud/agent_compute/tests.rs"]
mod integration_tests;
pub mod picker_rows;
pub mod status_row;
pub mod store;
#[cfg(test)]
pub(crate) mod testing;

pub use picker_rows::{
    cloud_active_installation, cloud_pinned_session_menu, cloud_pinned_trigger_summary,
    cloud_session_menu, cloud_trigger_summary, cloud_visible_installations,
};
#[allow(unused_imports)]
pub use po_client::features::session_ports::cloud_computer::{
    AgentChoice, CloudComputerSessionPort, ComputerAgents, Readiness, SignIn, StatusAction,
    StatusRow, StatusTone, account_name, agent_icon_key, agent_label, built_in_agent, cloud_agent,
    cloud_agents, cloud_computer_agent, is_built_in_agent, plan_name,
    status_row as cloud_status_row_model, status_row_for,
};
#[allow(unused_imports)]
pub use status_row::{cloud_computer_name, render_cloud_status_row};
#[allow(unused_imports)]
pub use store::{ComputerAgentStore, OpenSignIn, global_computer_agents, try_selected_agent};

use crate::agent::contract::local_installation::Installation;
use crate::agent::contract::runtime::Runtime;
use std::path::PathBuf;

/// The picker's id for one of the computer's CLIs: its canonical provider
/// id (`None` for anything not registered).
pub fn cloud_agent_installation_id(agent: &str) -> Option<&'static str> {
    agent_runtime(agent).map(Runtime::canonical_id)
}

/// The provider handle of one of the computer's CLIs.
pub fn agent_runtime(agent: &str) -> Option<Runtime> {
    Runtime::from_icon_key(agent)
}

/// Synthetic [`Installation`] entry for one of the computer's CLIs in a
/// Cloud Computer's model picker.
pub fn cloud_agent_installation(agent: &str) -> Option<Installation> {
    let runtime = agent_runtime(agent)?;
    Some(Installation {
        runtime,
        id: runtime.canonical_id(),
        label: agent_label(agent),
        executable: PathBuf::new(),
        chat: true,
    })
}

/// What a chat tab saved before it was cloud computers' Host chats names
/// (a session of the computer's own record, now gone).
const BEFORE_HOST_SESSION_PREFIX: &str = "byo-session-";

/// A saved chat tab of one of a cloud computer's Agents (built-in PuppyOne
/// Agent or pinned CLI): its Agent and the Host session to restore (`None` for
/// chats saved before cloud computers ran a Host — legacy `cloud-pi` and
/// `byo-session-*` — which reopen as fresh built-in/CLI chats on Host).
pub fn retained_computer_chat(
    runtime_id: Option<&str>,
    runtime: &str,
    thread: Option<&str>,
) -> Option<(String, Option<String>)> {
    if let Some(agent) = runtime_id
        .and_then(cloud_agent)
        .or_else(|| cloud_agent(runtime))
    {
        let thread = thread
            .filter(|t| !t.starts_with(BEFORE_HOST_SESSION_PREFIX))
            .map(str::to_owned);
        return Some((agent, thread));
    }
    if runtime_id.is_some_and(is_built_in_agent) || is_built_in_agent(runtime) {
        let legacy_cloud_pi = runtime_id == Some("cloud-pi");
        let thread = (!legacy_cloud_pi)
            .then(|| thread.map(str::to_owned))
            .flatten();
        return Some((built_in_agent(), thread));
    }
    None
}
