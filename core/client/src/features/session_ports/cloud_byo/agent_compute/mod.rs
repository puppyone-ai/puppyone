//! The person's own CLIs (Claude Code, Codex, GitHub Copilot, …) on their
//! cloud computer, around and inside a turn:
//! - [`agents`]: [`PersonalAgents`], every computer's CLIs and the one place
//!   that decides the next step (wake, list, install, sign in or out); hosts
//!   run its [`Job`]s off their UI thread;
//! - [`lifecycle`]: the blocking calls those jobs make (wake and wait, list
//!   CLIs with live models over execd, the execd ticket, the older HTTP runs);
//! - [`runner`]: one streamed turn through po-agent's adapters over execd —
//!   the [`starter`] every BYO session starts its turns with;
//! - [`loopback_relay`]: the browser sign-in's `127.0.0.1` redirect relay and
//!   the device-code poller;
//! - [`state`], [`readiness`], [`status`]: where a CLI stands and the one
//!   status line that says so;
//! - [`errors`]: plain-language error copy and diagnostics.
//!
//! Desktop wraps [`PersonalAgents`] in a GPUI entity; the phone bridge drives
//! it from threads.
mod agents;
pub mod errors;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
mod lifecycle;
pub mod loopback_relay;
pub mod readiness;
mod runner;
mod state;
pub mod status;

pub use agents::{Access, Done, Job, PersonalAgents, Step, UrlOpener};
pub use lifecycle::{
    Pace, discover_and_inspect_all, issue_exec_ticket_with_wake, open_and_wait_until_running,
    open_and_wait_until_running_detailed, run_personal_byo_turn,
};
pub use loopback_relay::{
    LoopbackOAuthRelay, LoopbackRelayError, OAuthFlowError, complete_oauth_via_loopback,
    poll_device_code_auth,
};
pub use readiness::{
    CloudCliReadiness, cli_account_name, cli_plan_name, cloud_cli_readiness, preferred_auth_method,
};
pub use runner::{spawn_personal_byo_stream_turn, starter};
pub use state::{ActiveOAuthFlow, PersonalAgentSelection, PersonalVmState, ProjectPersonalAgent};
pub use status::{
    CloudStatusRow, StatusAction, StatusTone, cloud_status_row_for, cloud_status_row_model,
};
