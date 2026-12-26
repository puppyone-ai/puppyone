//! JSON-line wire protocol for Channel 1 (`puppyone-agent-session`) shared
//! identically across Local Unix sockets and Remote SSH tunnels.
//!
//! Every payload type comes directly from [`crate::agent::contract::session_port`]
//! and [`crate::agent::contract::dto`] so Local, Remote Host, and Cloud share
//! one identical Channel 1 vocabulary.
use crate::agent::contract::chat_directory::{
    ChatKey, DirectoryChanges, ProjectDirectory, ProjectEdit,
};
use crate::agent::contract::dto::DraftReference;
use crate::agent::contract::session_port::{
    BackgroundProcessInfo, BackgroundProcessOutput, CHANNEL1_PROTOCOL_VERSION, DurableRun,
    MachineCapabilities, ModelConnectionsRead, ProviderAccountStatus, RunEvent,
    SessionControlAction, SessionPortError, SessionSummary, StageReferenceInput, SubmitTurn,
};
use serde::{Deserialize, Serialize};

/// SSH subsystem name for Channel 1 on PuppyOne Server (peer of `puppyone-files`).
pub const AGENT_SESSION_SUBSYSTEM: &str = super::super::protocol::AGENT_SESSION_SUBSYSTEM;

/// Current Channel 1 wire protocol version advertised by this Host.
pub const AGENT_SESSION_PROTOCOL_VERSION: u32 = CHANNEL1_PROTOCOL_VERSION;

/// Original Channel 1 v1 operation names (supported by all v1 and v2 ServerConnections).
pub const AGENT_SESSION_V1_OPS: &[&str] = &[
    "capabilities",
    "list_sessions",
    "get_runs",
    "submit",
    "receipt",
    "poll_events",
    "control",
];

/// Common Channel 1 v2 catalog (including Cloud). Personal directory operations
/// are opt-in extensions. An exact guest grant gets only a read-only folder
/// projection, never local_directory or the owner's computer-wide directory.
pub const PERSONAL_DIRECTORY_OPS: &[&str] = &[
    "project_directory",
    "local_directory",
    "chat_computer",
    "chat_computers",
];

/// Common Channel 1 v2 operation catalog advertised in
/// [`MachineCapabilities::supported_ops`].
pub const AGENT_SESSION_V2_OPS: &[&str] = &[
    "capabilities",
    "list_sessions",
    "get_runs",
    "submit",
    "receipt",
    "poll_events",
    "control",
    "fork_session",
    "rename_session",
    "archive_session",
    "delete_session",
    "compact_session",
    "stage_references",
    "revoke_references",
    "resolve_workspace_references",
    "list_model_connections",
    "read_account",
    "list_background_processes",
    "read_background_process_output",
    "stop_background_process",
    "subscribe_events",
    "unsubscribe_events",
];

/// Maximum single JSON-line frame size (32 MiB — accommodates up to 4 × 10 MiB
/// base64 image attachments plus prompt/tool metadata).
pub const MAX_AGENT_SESSION_LINE_BYTES: usize = 32 * 1024 * 1024;

/// Maximum concurrent in-flight requests on one `puppyone-agent-session` channel.
pub const MAX_SESSION_REQUESTS_IN_FLIGHT: usize = 16;

fn default_true() -> bool {
    true
}

/// Client -> Host Channel 1 RPC payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AgentSessionRequest {
    /// The sole personal directory API. The authenticated grant selects a
    /// whole computer or one read-only workspace. No client-supplied root.
    ProjectDirectory {
        edits: Vec<ProjectEdit>,
        offset: usize,
        revision: String,
    },
    /// IPC only. SSH never has access to unscoped chat keys.
    LocalDirectory {
        edits: Vec<(ChatKey, bool)>,
        after: i64,
    },
    /// Local IPC only. The folder comes from the channel, never this payload.
    ChatComputer {
        session_id: String,
        remove: Option<crate::agent::contract::session_port::ChatComputer>,
    },
    ChatComputers {
        session_id: String,
        update: Option<crate::agent::contract::session_port::ChatComputerUpdate>,
    },
    // --- v1 operations ---
    /// The machine's manifest. With `runtime_id`, only that runtime is
    /// inspected (and `refresh` rereads it past the Host's caches); its
    /// readiness comes back in `runtime_readiness`. A Host that predates
    /// these fields ignores them and answers with every runtime.
    Capabilities {
        /// Opt into Host catalog metadata and change notifications. Omitted
        /// by older readers that cannot decode the new push frame.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        catalog: Option<crate::agent::contract::session_port::AgentCatalogMode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        runtime_id: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        refresh: bool,
    },
    /// Exact workspace history (including archives), not a sidebar snapshot.
    ListSessions {
        #[serde(default)]
        limit: usize,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_archived: bool,
    },
    GetRuns {
        session_id: String,
    },
    Submit {
        turn: SubmitTurn,
    },
    Receipt {
        request_id: String,
    },
    PollEvents {
        run_id: String,
        #[serde(default)]
        after_seq: u64,
    },
    Control {
        run_id: String,
        action: SessionControlAction,
    },

    // --- v2 Session management ---
    ForkSession {
        session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: Option<String>,
    },
    RenameSession {
        session_id: String,
        title: String,
    },
    ArchiveSession {
        session_id: String,
        #[serde(default = "default_true")]
        archived: bool,
        #[serde(default)]
        archive_native: bool,
    },
    DeleteSession {
        session_id: String,
        #[serde(default)]
        delete_native: bool,
    },
    CompactSession {
        session_id: String,
    },

    // --- v2 File references ---
    StageReferences {
        epoch: String,
        files: Vec<StageReferenceInput>,
    },
    RevokeReferences {
        tokens: Vec<String>,
    },
    ResolveWorkspaceReferences {
        paths: Vec<String>,
    },

    // --- v2 Model connections & account reads ---
    ListModelConnections {
        #[serde(default)]
        refresh: bool,
    },
    ReadAccount {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        runtime_id: Option<String>,
        #[serde(default)]
        refresh: bool,
    },

    // --- v2 Background process management ---
    ListBackgroundProcesses {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    ReadBackgroundProcessOutput {
        process_id: String,
        #[serde(default)]
        offset: u64,
        #[serde(default)]
        max_bytes: usize,
    },
    StopBackgroundProcess {
        process_id: String,
        #[serde(default)]
        force: bool,
    },

    // --- v2 Push event subscriptions ---
    SubscribeEvents {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        #[serde(default)]
        after_seq: u64,
        /// Session discovery only: a sequence-zero Reset for each new
        /// submission. Token deltas retain their per-run cursor and stream.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        admissions_only: bool,
    },
    UnsubscribeEvents {
        subscription_id: String,
    },
}

impl AgentSessionRequest {
    /// A new chat cannot borrow the working directory of an unrelated saved chat.
    pub(crate) fn workspace_target<'a>(
        &'a self,
        hint: Option<&'a str>,
    ) -> Option<Result<&'a str, SessionPortError>> {
        let explicit = match self {
            Self::ChatComputers { session_id, .. }
            | Self::ChatComputer { session_id, .. }
            | Self::GetRuns { session_id }
            | Self::ForkSession { session_id, .. }
            | Self::RenameSession { session_id, .. }
            | Self::ArchiveSession { session_id, .. }
            | Self::DeleteSession { session_id, .. }
            | Self::CompactSession { session_id } => Some(session_id.as_str()),
            Self::Submit { turn } => turn.session_id.as_deref(),
            Self::SubscribeEvents { session_id, .. }
            | Self::ListBackgroundProcesses { session_id } => session_id.as_deref().or(hint),
            Self::ListSessions { .. }
            | Self::Receipt { .. }
            | Self::PollEvents { .. }
            | Self::Control { .. }
            | Self::StageReferences { .. }
            | Self::RevokeReferences { .. }
            | Self::ResolveWorkspaceReferences { .. }
            | Self::ReadBackgroundProcessOutput { .. }
            | Self::StopBackgroundProcess { .. } => hint,
            _ => return None,
        };
        if hint.is_some() && hint != explicit {
            return Some(Err(SessionPortError::conflict(
                "This tab belongs to another chat.",
            )));
        }
        explicit.map(Ok)
    }

    /// Wire operation tag matching `#[serde(tag = "op", rename_all = "snake_case")]`.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::ProjectDirectory { .. } => "project_directory",
            Self::LocalDirectory { .. } => "local_directory",
            Self::ChatComputer { .. } => "chat_computer",
            Self::ChatComputers { .. } => "chat_computers",
            Self::Capabilities { .. } => "capabilities",
            Self::ListSessions { .. } => "list_sessions",
            Self::GetRuns { .. } => "get_runs",
            Self::Submit { .. } => "submit",
            Self::Receipt { .. } => "receipt",
            Self::PollEvents { .. } => "poll_events",
            Self::Control { .. } => "control",
            Self::ForkSession { .. } => "fork_session",
            Self::RenameSession { .. } => "rename_session",
            Self::ArchiveSession { .. } => "archive_session",
            Self::DeleteSession { .. } => "delete_session",
            Self::CompactSession { .. } => "compact_session",
            Self::StageReferences { .. } => "stage_references",
            Self::RevokeReferences { .. } => "revoke_references",
            Self::ResolveWorkspaceReferences { .. } => "resolve_workspace_references",
            Self::ListModelConnections { .. } => "list_model_connections",
            Self::ReadAccount { .. } => "read_account",
            Self::ListBackgroundProcesses { .. } => "list_background_processes",
            Self::ReadBackgroundProcessOutput { .. } => "read_background_process_output",
            Self::StopBackgroundProcess { .. } => "stop_background_process",
            Self::SubscribeEvents { .. } => "subscribe_events",
            Self::UnsubscribeEvents { .. } => "unsubscribe_events",
        }
    }

    /// Minimum Channel 1 protocol version required to dispatch this request.
    pub const fn min_protocol_version(&self) -> u32 {
        match self {
            Self::Capabilities { .. }
            | Self::ListSessions { .. }
            | Self::GetRuns { .. }
            | Self::Submit { .. }
            | Self::Receipt { .. }
            | Self::PollEvents { .. }
            | Self::Control { .. } => 1,
            _ => AGENT_SESSION_PROTOCOL_VERSION,
        }
    }
}

/// Host -> Client Channel 1 RPC result payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentSessionResponse {
    Projects {
        directory: ProjectDirectory,
        next: usize,
    },
    LocalDirectory {
        changes: DirectoryChanges,
    },
    ChatComputer {
        selection: Option<crate::agent::contract::session_port::ChatComputer>,
    },
    ChatComputers {
        selections: Vec<crate::agent::contract::session_port::ChatComputer>,
    },
    // --- v1 responses ---
    Capabilities {
        capabilities: MachineCapabilities,
    },
    Sessions {
        sessions: Vec<SessionSummary>,
    },
    Runs {
        /// Authoritative session identity, even when no turns are present.
        /// Older ServerConnections only sent `runs`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<SessionSummary>,
        runs: Vec<DurableRun>,
    },
    Run {
        run: DurableRun,
    },
    Receipt {
        run: Option<DurableRun>,
    },
    Events {
        events: Vec<RunEvent>,
    },

    // --- v2 responses ---
    Session {
        session: SessionSummary,
    },
    SessionArchived {
        session_id: String,
        archived: bool,
    },
    SessionDeleted {
        session_id: String,
        deleted: bool,
        #[serde(default)]
        native_deleted: bool,
    },
    SessionCompacted {
        session_id: String,
        compacted: bool,
    },
    References {
        references: Vec<DraftReference>,
    },
    Revoked {
        revoked_count: usize,
    },
    ModelConnections {
        snapshot: ModelConnectionsRead,
    },
    Account {
        status: ProviderAccountStatus,
    },
    BackgroundProcesses {
        processes: Vec<BackgroundProcessInfo>,
    },
    BackgroundProcessOutput {
        output: BackgroundProcessOutput,
    },
    BackgroundProcess {
        process: BackgroundProcessInfo,
    },
    Subscribed {
        subscription_id: String,
    },
    Unsubscribed {
        subscription_id: String,
        removed: bool,
    },
}

/// Server-initiated push frame delivered over a subscribed Channel 1 stream.
///
/// Carried inside [`WireResponse`] with `id == 0` and `push: Some(...)` so RPC
/// replies stay byte-identical to v1 and older parsers never collide with a
/// pending request id (which starts at `1`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WirePush {
    /// Sent only after an authorized personal directory subscription.
    ProjectDirectoryChanged,
    AgentCatalogChanged,
    RunEvents {
        subscription_id: String,
        events: Vec<RunEvent>,
    },
    SubscriptionClosed {
        subscription_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

/// Numbered wire envelope sent by the client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireRequest {
    pub id: u64,
    /// The saved conversation whose actual root the Host must resolve inside its grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_session: Option<String>,
    pub request: AgentSessionRequest,
}

/// Outer wire envelope parsed before decoding `request` so a v2 server can
/// answer future unknown operations with structured `Unsupported` errors
/// without dropping the stream.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct RawWireRequest {
    pub id: u64,
    #[serde(default)]
    pub workspace_session: Option<String>,
    pub request: serde_json::Value,
}

impl AgentSessionRequest {
    pub(crate) fn decode(value: serde_json::Value) -> Result<Self, SessionPortError> {
        // Serde normally ignores unknown fields. A retired directory cursor must
        // not turn into a successful (potentially truncated) history response.
        if value.get("op").and_then(|op| op.as_str()) == Some("list_sessions")
            && value
                .get("directory")
                .is_some_and(|cursor| !cursor.is_null())
        {
            return Err(SessionPortError::unsupported(
                "Use project_directory for chat groups.",
            ));
        }
        serde_json::from_value(value).map_err(|err| {
            SessionPortError::unsupported(format!(
                "Unsupported or invalid Channel 1 request: {err}"
            ))
        })
    }
}

/// Numbered wire envelope returned by the host (either an RPC reply with
/// `id > 0` and `push: None`, or a server-initiated push frame with `id == 0`
/// and `push: Some(...)`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireResponse {
    #[serde(default)]
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<AgentSessionResponse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<SessionPortError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<WirePush>,
}

impl WireResponse {
    pub fn ok(id: u64, result: AgentSessionResponse) -> Self {
        Self {
            id,
            result: Some(result),
            error: None,
            push: None,
        }
    }

    pub fn err(id: u64, error: SessionPortError) -> Self {
        Self {
            id,
            result: None,
            error: Some(error),
            push: None,
        }
    }

    pub fn push(push: WirePush) -> Self {
        Self {
            id: 0,
            result: None,
            error: None,
            push: Some(push),
        }
    }
}
