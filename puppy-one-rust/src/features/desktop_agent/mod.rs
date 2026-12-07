//! `desktop-agent`: pure Local Host (`po-agent`) backend driver — zero UI.
//!
//! Symmetric with `features/cloud/agent` (Cloud Host) and `workspace/hosts`
//! (Remote Host via `russh`). All chat UI, presentation domain, pickers,
//! markdown, transcript, composer, docks, history browser, and the Provider-
//! scoped compute dock live in `features/chat_session`.
mod application;
mod domain;
#[cfg(any(test, feature = "dev-capture"))]
mod fixtures;
mod infrastructure;
mod workbench;

pub use application::agent_client_port::{AgentFile, AgentFileSource};
#[cfg(feature = "dev-capture")]
pub use application::agent_client_port::{AgentClientPort, Cleanup};
pub use application::agent_controller_state::{
    AgentControllerPhase, AgentControllerState, AgentDisplayRecoveryPolicy,
    AgentDisplayRecoveryStage, AgentSessionPreparation, AgentSubmissionStage, ReplicaStatus,
};
#[cfg(any(test, feature = "dev-capture"))]
pub use application::agent_controller_state::{
    AgentDisplayRecovery, AgentDisplayRecoveryCause, StatePatch,
};
pub use application::agent_error::ErrorDescriptor;
#[cfg(any(test, feature = "dev-capture"))]
pub use application::agent_error::create_agent_error;
pub use application::agent_reference_preview_store::{
    create_agent_file_visual_preview, object_url_bytes,
};
pub use application::agent_session_controller::AgentSessionController;
#[cfg(feature = "dev-capture")]
pub use application::agent_session_controller::DisplayDraft;
#[allow(unused_imports)]
pub use application::session_port_adapter::{
    LocalAgentSessionPort, LocalExecutionMode, LocalRunSink, LocalSessionBackend, LocalTurnPayload,
    derive_local_machine_capabilities,
};
pub use application::ui_runtime::UiRuntime;
pub use domain::agent_workspace_path::resolve_agent_workspace_provider_path;
#[cfg(feature = "dev-capture")]
pub use fixtures::{JsonAgent, JsonAnswer, JsonPort};
#[cfg(test)]
pub use fixtures::{JsonEdit, edit_projection, typed};
#[cfg(feature = "dev-capture")]
pub use infrastructure::host::window_runtime::WindowUiRuntime;
pub use infrastructure::host::agent_host_global::agent_host;
#[cfg(feature = "dev-capture")]
pub use workbench::lab_history_browser;
pub use workbench::{AgentChats, OpenFailure};
