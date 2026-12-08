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
// The Cloud, remote-host and memory ports live in po-session; the local
// host's port drives po-agent and stays here.
mod local;
use po_session::features::session_ports::{cloud_byo, cloud_hosted, memory, remote_host};

#[cfg(test)]
pub(crate) use cloud_byo::apply_byo_stream_update;
#[allow(unused_imports)]
pub use cloud_byo::{
    BYO_SESSION_PREFIX, ByoExecContext, ByoSessionRecord, ByoSessionSummary, ByoTurn,
    CloudByoSessionPort, PersonalByoStreamHandle, clear_memory as clear_byo_memory,
    is_byo_retained, is_byo_session_id, list as list_byo_sessions, load as load_byo_session,
    remove as remove_byo_session, remove_storage as remove_byo_storage, save as save_byo_session,
    summary_for as byo_session_summary,
};
pub(crate) use cloud_hosted::clear_transcript_memory;
#[cfg(test)]
pub(crate) use cloud_hosted::{
    CloudAgentSessionPort, CloudAgentState, error_diagnostic_lines, error_label_key,
};
#[allow(unused_imports)]
pub use cloud_hosted::{
    CloudHostedSessionPort, HOSTED_ICON_KEY, HOSTED_RUNTIME_ID, HostedHistory, Hub,
    INSTALLATION_ID as HOSTED_INSTALLATION_ID, LABEL as HOSTED_AGENT_LABEL,
    project_cloud_agent_runs_with_context, storage_dir as hosted_storage_dir,
};
#[cfg(test)]
#[allow(unused_imports)]
pub use local::{
    AGENT_HISTORY_CATALOG_TIMEOUT_MS, AGENT_HISTORY_RUNTIME_TIMEOUT_MS, Deferred, FakeClient,
    JsonEdit, TokioUiRuntime, edit_projection, install_for_test, test_host, typed,
};
#[allow(unused_imports)]
pub use local::{
    AgentClient, AgentClientPort, AgentControllerRegistry, AgentFile, AgentFileSource,
    AgentHostClient, AgentReferenceVisualPreview, AgentSessionController, Cleanup,
    ConversationHistoryController, LocalHostSessionPort, UiRuntime, WindowUiRuntime, agent_host,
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
