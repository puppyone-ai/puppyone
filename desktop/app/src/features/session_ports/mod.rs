//! Session ports: every way a chat reaches a machine, behind the one
//! [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort)
//! interface.
//!
//! The chat's single session client (`features/chat_session/session`) only
//! talks to that interface; each module here implements it for one kind of
//! machine and owns nothing but the way there and back:
//! - [`local`]: this computer's in-process `po-agent` engine (the window's
//!   client of the Agent host, moved here from `desktop_agent`);
//! - [`remote_host`]: another computer over SSH;
//! - [`cloud_computer`]: the person's cloud computer (built-in PuppyOne Agent
//!   and pinned CLIs), through the computer's PuppyOne Host;
//! - [`memory`]: an in-memory reference implementation for tests.
//!
//! The contract's `session_port::conformance` suite runs against `memory`,
//! `local` and `remote_host` (in `workspace/hosts/agent_session/tests.rs`).
// All four session ports live in po-client; desktop only keeps the two
// GPUI adapters for the local host (the process-wide AgentHost global and
// the window's UiRuntime executor).
// The engine in this process: tests and development captures only; every
// window of the App reaches the Host's engine (`hosts::connect_host_window`).
#[cfg(any(test, feature = "dev-capture"))]
#[path = "local/infrastructure/host/agent_host_global.rs"]
mod agent_host_global;
#[path = "local/infrastructure/host/window_runtime.rs"]
mod window_runtime;
#[allow(unused_imports)]
pub use po_client::features::session_ports::cloud_computer;
use po_client::features::session_ports::{local, memory, remote_host};

#[cfg(test)]
#[allow(unused_imports)]
pub use agent_host_global::install_for_test;
#[cfg(any(test, feature = "dev-capture"))]
#[allow(unused_imports)]
pub use agent_host_global::{InProcessEngine, agent_host, in_process_channel1_service};
#[allow(unused_imports)]
pub use po_client::features::session_ports::host::{
    HostClient, HostHistorySource, inspection_from_capabilities,
};
#[cfg(test)]
#[allow(unused_imports)]
pub use local::{
    AGENT_HISTORY_CATALOG_TIMEOUT_MS, AGENT_HISTORY_RUNTIME_TIMEOUT_MS, Deferred, FakeClient,
    JsonEdit, TokioUiRuntime, edit_projection, test_host, typed,
};
#[allow(unused_imports)]
pub use local::{
    AgentClient, AgentClientPort, AgentControllerRegistry, AgentFile, AgentFileSource,
    AgentHostClient, AgentReferenceVisualPreview, AgentSessionController, Cleanup,
    ConversationHistoryController, LocalHostSessionPort, UiRuntime,
    create_agent_file_visual_preview, create_project_agent_client_provider, object_url_bytes,
    resolve_agent_workspace_provider_path,
};
#[cfg(feature = "dev-capture")]
pub use local::{DisplayDraft, JsonAgent, JsonAnswer, JsonPort};
#[cfg(any(test, feature = "dev-capture"))]
#[allow(unused_imports)]
pub use local::{StatePatch, create_agent_error};
#[allow(unused_imports)]
pub use memory::{
    MemoryBackend, MemoryExecutionMode, MemoryRunSink, MemorySessionPort, MemoryTurnPayload,
};
#[allow(unused_imports)]
pub use remote_host::{LazyRemoteAgentSessionPort, RemoteAgentSessionPort};
#[allow(unused_imports)]
pub use window_runtime::WindowUiRuntime;
