//! JSON-line wire protocol for the `puppyone-agent-session` SSH subsystem.
//!
//! Every payload type comes directly from [`crate::agent::contract::session_port`]
//! so Local, Remote Host, and Cloud share one identical Channel 1 vocabulary.
use crate::agent::contract::session_port::{
    DurableRun, MachineCapabilities, RunEvent, SessionControlAction, SessionPortError,
    SessionSummary, SubmitTurn,
};
use serde::{Deserialize, Serialize};

/// SSH subsystem name for Channel 1 on PuppyOne Host (peer of `puppyone-files`).
pub const AGENT_SESSION_SUBSYSTEM: &str = super::super::protocol::AGENT_SESSION_SUBSYSTEM;

/// Maximum single JSON-line frame size (32 MiB — accommodates up to 4 × 10 MiB
/// base64 image attachments plus prompt/tool metadata).
pub const MAX_AGENT_SESSION_LINE_BYTES: usize = 32 * 1024 * 1024;

/// Maximum concurrent in-flight requests on one `puppyone-agent-session` channel.
pub const MAX_SESSION_REQUESTS_IN_FLIGHT: usize = 16;

/// Client -> Host Channel 1 RPC payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AgentSessionRequest {
    Capabilities,
    ListSessions {
        #[serde(default)]
        limit: usize,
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
}

/// Host -> Client Channel 1 RPC result payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentSessionResponse {
    Capabilities { capabilities: MachineCapabilities },
    Sessions { sessions: Vec<SessionSummary> },
    Runs { runs: Vec<DurableRun> },
    Run { run: DurableRun },
    Receipt { run: Option<DurableRun> },
    Events { events: Vec<RunEvent> },
}

/// Numbered wire envelope sent by the client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireRequest {
    pub id: u64,
    pub request: AgentSessionRequest,
}

/// Numbered wire envelope returned by the host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireResponse {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<AgentSessionResponse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<SessionPortError>,
}
