//! This computer (`This Mac`): in production the Agent engine runs in the
//! local PuppyOne Host process (`puppyone --puppyone-host`) reached over the
//! local socket (`HostConnection`); [`LocalHostSessionPort`] hands its session
//! to the chat through [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort).
//! An in-process engine (`InProcessEngine`) is compiled only for tests and
//! `dev-capture` fixtures.
//!
//! - `engine/`: the window's client of the local Host for one tab — the
//!   session controller, the display replica, session preparation, turn
//!   submission, draft references, History and the controller registry.
//! - `infrastructure/`: the Host protocol socket client (`HostConnection`)
//!   and the window's executor.
//! - `domain/`: pure rules (provider routing, session-open errors, workspace paths).
//! - `port.rs`, `snapshot.rs`, `capabilities.rs`: the port.
//!
//! All windows on this computer share the same local Host process and its
//! sessions; the port keeps a copy of its latest state so the chat reaches it
//! through the same `AgentSessionPort` boundary as every other machine.
mod capabilities;
pub(crate) mod domain;
pub(crate) mod engine;
#[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
pub(crate) mod fixtures;
pub(crate) mod infrastructure;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;
mod port;
mod snapshot;

pub use domain::agent_workspace_path::resolve_agent_workspace_provider_path;
pub use engine::agent_client_port::{
    AgentClient, AgentClientPort, AgentFile, AgentFileSource, Cleanup,
};
pub use engine::agent_controller_registry::AgentControllerRegistry;
#[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
pub use engine::agent_controller_state::StatePatch;
#[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
pub use engine::agent_error::create_agent_error;
pub use engine::agent_reference_preview_store::{
    AgentReferenceVisualPreview, create_agent_file_visual_preview, object_url_bytes,
};
pub use engine::agent_session_controller::AgentSessionController;
#[cfg(feature = "dev-capture")]
pub use engine::agent_session_controller::DisplayDraft;
pub use engine::conversation_history_controller::ConversationHistoryController;
#[cfg(any(test, feature = "test-support"))]
pub use engine::conversation_history_controller::{
    AGENT_HISTORY_CATALOG_TIMEOUT_MS, AGENT_HISTORY_RUNTIME_TIMEOUT_MS,
};
#[cfg(any(test, feature = "test-support"))]
pub use engine::tests::{fake_client::FakeClient, support::Deferred};
#[cfg(any(test, feature = "test-support"))]
pub use engine::ui_runtime::TokioUiRuntime;
pub use engine::ui_runtime::UiRuntime;
#[cfg(feature = "dev-capture")]
pub use fixtures::{JsonAgent, JsonAnswer, JsonPort};
#[cfg(any(test, feature = "test-support"))]
pub use fixtures::{JsonEdit, edit_projection, typed};
pub use infrastructure::host::agent_host_client::{AgentHostClient, AgentHostLink, PendingReply};
pub use infrastructure::host::host_connection::{HostConnectError, HostConnection};
pub use infrastructure::host::project_agent_client::create_project_agent_client_provider;
#[cfg(any(test, feature = "test-support"))]
pub use infrastructure::host::test_host;
pub use port::LocalHostSessionPort;
