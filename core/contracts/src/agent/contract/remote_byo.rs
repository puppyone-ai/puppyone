//! The live updates of one Personal BYO turn: the user's own CLI Agent on
//! their cloud computer. po-agent's remote runner emits them; the Cloud BYO
//! session port (po-session) turns them into the chat's runs.
use serde_json::Value;

/// Live streaming update emitted during a remote Personal BYO Agent turn.
#[derive(Clone, Debug, PartialEq)]
pub enum RemoteByoUpdate {
    SessionReady {
        provider_session_id: String,
    },
    AssistantDelta(String),
    AssistantCompleted(String),
    ToolStarted {
        call_id: String,
        name: String,
        input: Value,
    },
    ToolCompleted {
        call_id: String,
        name: String,
        output: Option<String>,
        is_error: bool,
    },
    Completed {
        text: String,
        provider_session_id: Option<String>,
    },
    Stopped {
        text: String,
        provider_session_id: Option<String>,
    },
    Failed {
        message: String,
        partial_text: String,
        provider_session_id: Option<String>,
    },
}
