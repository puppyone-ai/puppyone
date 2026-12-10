//! GitHub Copilot CLI (`copilot --acp`) over the shared ACP runtime core.
//!
//! Only Cloud Computers offer Copilot today: the member's Personal Agent VM
//! downloads the pinned CLI and keeps its sign-in in `~/.copilot`, and
//! [`crate::agent::runtimes::remote_byo_runner`] drives it through `execd`.
pub mod bundle;
pub mod copilot_acp_adapter;
pub mod spec;
