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
//! - [`cloud_hosted`]: PuppyOne Cloud's hosted Agent (`cloud-pi`);
//! - [`cloud_byo`]: a personal cloud computer running the user's own CLI Agent;
//! - [`memory`]: an in-memory reference implementation for tests.
//!
//! The contract's `session_port::conformance` suite runs against `memory`,
//! `local` and `remote_host` (in `workspace/hosts/agent_session/tests.rs`);
//! the two Cloud ports join it next, over a scripted Cloud.
// All five session ports live in po-client; desktop only keeps the two
// GPUI adapters for the local host (the process-wide AgentHost global and
// the window's UiRuntime executor).
// The engine in this process: tests and development captures only; every
// window of the App reaches the Host's engine (`hosts::connect_host_window`).
#[cfg(any(test, feature = "dev-capture"))]
#[path = "local/infrastructure/host/agent_host_global.rs"]
mod agent_host_global;
#[path = "local/infrastructure/host/window_runtime.rs"]
mod window_runtime;
use po_client::features::session_ports::{cloud_byo, cloud_hosted, local, memory, remote_host};

#[cfg(any(test, feature = "dev-capture"))]
pub use agent_host_global::{InProcessEngine, agent_host};
#[cfg(test)]
#[allow(unused_imports)]
pub use agent_host_global::install_for_test;
#[cfg(test)]
pub(crate) use cloud_byo::apply_byo_stream_update;
#[allow(unused_imports)]
pub use cloud_byo::{
    BYO_SESSION_PREFIX, ByoExecContext, ByoSessionRecord, ByoSessionSummary, ByoTurn,
    CloudByoSessionPort, PersonalByoStreamHandle, clear_memory as clear_byo_memory,
    is_byo_retained, is_byo_session_id, list as list_byo_sessions, load as load_byo_session,
    remove as remove_byo_session, remove_storage as remove_byo_storage,
    restore_record as restore_byo_session_record, save as save_byo_session,
    summary_for as byo_session_summary,
};
pub(crate) use cloud_hosted::clear_transcript_memory;
#[cfg(test)]
pub(crate) use cloud_hosted::{
    CloudAgentSessionPort, CloudAgentState, error_diagnostic_lines, error_label_key,
};
#[allow(unused_imports)]
pub use cloud_hosted::{
    CloudHostedSessionPort, HOSTED_ICON_KEY, HOSTED_RUNTIME_ID, HostedHistory, Hub, HubPool,
    INSTALLATION_ID as HOSTED_INSTALLATION_ID, LABEL as HOSTED_AGENT_LABEL,
    project_cloud_agent_runs_with_context, storage_dir as hosted_storage_dir,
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
