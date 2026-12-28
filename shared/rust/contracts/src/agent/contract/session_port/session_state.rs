//! The whole state of one Agent session as its client sees it
//! (`application/agent-controller-state.ts`): the machine's runtimes, the
//! session, its controls, the draft and its references, and the typed display
//! ([`AgentProjection`]).
//!
//! A machine that reports its Agent state hands it over in
//! [`super::SessionStatus::agent`]; for any other machine the chat derives
//! it from the session's status. The chat renders every session from it.
use crate::agent::contract::dto::{
    AgentProjection, Capability, DraftReference, ErrorParams, OperationFailure, PromptMention,
    RuntimeInspection, SessionControl, SessionMetadata, SubmissionIntent,
};
use std::sync::Arc;

/// `AgentErrorDescriptor`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ErrorDescriptor {
    pub code: String,
    pub params: ErrorParams,
    pub detail: Option<String>,
    /// The operation failure an unknown error came from.
    pub operation: Option<OperationFailure>,
}

/// A state the product spells as a string (`"idle"`, `"live"`).
pub trait StateName: Sized {
    fn as_str(&self) -> &'static str;
    fn parse(value: &str) -> Option<Self>;
}

macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),* }
        impl StateName for $name {
            fn as_str(&self) -> &'static str {
                match self { $(Self::$variant => $text),* }
            }
            fn parse(value: &str) -> Option<Self> {
                match value { $($text => Some(Self::$variant),)* _ => None }
            }
        }
    };
}

string_enum!(
    /// `AgentControllerPhase`.
    AgentControllerPhase {
        Idle = "idle",
        Discovering = "discovering",
        Restoring = "restoring",
        Ready = "ready",
        Creating = "creating",
        Running = "running",
        Waiting = "waiting",
        RuntimeExited = "runtime-exited",
        Failed = "failed",
    }
);

string_enum!(
    /// `AgentSessionPreparation`.
    AgentSessionPreparation { Idle = "idle", Preparing = "preparing", Ready = "ready", Failed = "failed" }
);

string_enum!(
    /// `AgentSubmissionStage` (without `null`).
    AgentSubmissionStage { PreparingSession = "preparing-session", StartingTurn = "starting-turn" }
);

string_enum!(
    /// `AgentDisplayRecoveryCause`.
    AgentDisplayRecoveryCause {
        AttachTimeout = "attach-timeout",
        AttachFailed = "attach-failed",
        AckTimeout = "ack-timeout",
        AckFailed = "ack-failed",
        WatermarkTimeout = "watermark-timeout",
        WatermarkFailed = "watermark-failed",
        RevisionGap = "revision-gap",
        StreamReset = "stream-reset",
        SchemaInvalid = "schema-invalid",
        BackpressureOverflow = "backpressure-overflow",
    }
);

string_enum!(
    /// `AgentDisplayRecoveryStage`.
    AgentDisplayRecoveryStage {
        Silent = "silent",
        Reconnecting = "reconnecting",
        Degraded = "degraded",
        ActionRequired = "action-required",
    }
);

string_enum!(
    /// `AgentDisplayRecovery["policy"]`.
    AgentDisplayRecoveryPolicy { Automatic = "automatic", Paused = "paused", Exhausted = "exhausted" }
);

string_enum!(
    /// `AgentControllerState["replicaStatus"]`.
    ReplicaStatus { Detached = "detached", Subscribing = "subscribing", Live = "live", Stale = "stale" }
);

string_enum!(
    /// `stopRequest.status`.
    StopRequestStatus { Sending = "sending", Accepted = "accepted", Unconfirmed = "unconfirmed" }
);

/// `AgentDisplayRecovery`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentDisplayRecovery {
    pub policy: AgentDisplayRecoveryPolicy,
    pub stage: AgentDisplayRecoveryStage,
    pub cause: AgentDisplayRecoveryCause,
    pub attempt: u32,
    pub max_attempts: u32,
}

/// `AgentControllerState["stopRequest"]`. Its identity (`Arc`) is the
/// product's object identity (`state.stopRequest !== request`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StopRequest {
    pub command_id: String,
    pub session_id: String,
    pub instance_id: Option<String>,
    pub turn_id: String,
    pub status: StopRequestStatus,
}

/// `AgentControllerState`.
#[derive(Clone, Debug)]
pub struct AgentControllerState {
    pub phase: AgentControllerPhase,
    pub inspection: Option<RuntimeInspection>,
    pub session: Option<SessionMetadata>,
    /// Main-owned business state. Renderer-only fields are derived from
    /// this checkpoint.
    pub control: Option<SessionControl>,
    pub replica_status: ReplicaStatus,
    pub projection: AgentProjection,
    pub selected_runtime_id: Option<String>,
    pub selected_provider_id: Option<String>,
    pub selected_model: Option<String>,
    pub selected_effort: Option<String>,
    pub selected_mode: Option<String>,
    pub draft: String,
    /// Atomic file-reference spans inside draft. Images remain media
    /// references.
    pub draft_mentions: Vec<PromptMention>,
    /// Optimistic prompt shown while the native backend accepts the turn.
    pub pending_prompt: Option<String>,
    /// Immutable prompt/config/reference capture while native turn
    /// acceptance is pending.
    pub pending_intent: Option<SubmissionIntent>,
    /// Lifecycle of the reusable native session prepared for the selected
    /// runtime.
    pub session_preparation: AgentSessionPreparation,
    pub references: Vec<DraftReference>,
    /// An `AgentErrorDescriptor`.
    pub error: Option<ErrorDescriptor>,
    pub submitting: bool,
    pub stopping: bool,
    pub stop_request: Option<Arc<StopRequest>>,
    pub display_recovery: Option<AgentDisplayRecovery>,
    pub initialized: bool,
}

impl Default for AgentControllerState {
    fn default() -> Self {
        Self {
            phase: AgentControllerPhase::Idle,
            inspection: None,
            session: None,
            control: None,
            replica_status: ReplicaStatus::Detached,
            projection: AgentProjection::default(),
            selected_runtime_id: None,
            selected_provider_id: None,
            selected_model: None,
            selected_effort: None,
            selected_mode: None,
            draft: String::new(),
            draft_mentions: Vec::new(),
            pending_prompt: None,
            pending_intent: None,
            session_preparation: AgentSessionPreparation::Idle,
            references: Vec::new(),
            error: None,
            submitting: false,
            stopping: false,
            stop_request: None,
            display_recovery: None,
            initialized: false,
        }
    }
}

impl AgentControllerState {
    /// `state.session?.id`.
    pub fn session_id(&self) -> Option<&str> {
        self.session.as_ref().map(|s| s.id.as_str())
    }
    /// `state.session?.instanceId`.
    pub fn session_instance_id(&self) -> Option<&str> {
        self.session.as_ref().and_then(|s| s.instance_id.as_deref())
    }
    /// `state.inspection?.capabilities?.[name]` is truthy.
    pub fn capability(&self, capability: Capability) -> bool {
        self.inspection
            .as_ref()
            .is_some_and(|i| i.capability(capability))
    }
    /// `state.projection.runningTurnId` when truthy.
    pub fn running_turn_id(&self) -> Option<&str> {
        self.projection.running_turn()
    }
    /// `state.error?.code`.
    pub fn error_code(&self) -> Option<&str> {
        self.error.as_ref().map(|e| e.code.as_str())
    }
    /// The conversation is under way: a turn ran, runs or is going out.
    pub fn conversation_started(&self) -> bool {
        !self.projection.turns.is_empty()
            || !self.projection.messages.is_empty()
            || self.running_turn_id().is_some()
            || self
                .pending_prompt
                .as_deref()
                .is_some_and(|p| !p.is_empty())
    }
    /// The provider a conversation under way stays on: each provider runs
    /// its own harness, so the conversation goes on with it to the end and
    /// only its models remain to choose. `None` before the first message.
    pub fn locked_provider(&self) -> Option<&str> {
        if !self.conversation_started() {
            return None;
        }
        self.selected_provider_id
            .as_deref()
            .filter(|p| !p.is_empty())
    }

    /// Choosing `model` needs a new session: the session runs on another
    /// model connection than `model`'s, and connections cannot be switched
    /// inside one session.
    pub fn requires_new_model_connection_session(&self, model: Option<&str>) -> bool {
        let Some(model) = model.filter(|m| !m.is_empty()) else {
            return false;
        };
        if self.session.is_none() || !self.capability(Capability::ModelConnections) {
            return false;
        }
        let session_model = self
            .session
            .as_ref()
            .and_then(|s| s.selected_model.clone())
            .or_else(|| self.selected_model.clone());
        session_model.as_deref().and_then(provider_of_selection) != provider_of_selection(model)
    }
}

/// The provider of a `provider/model` selection.
fn provider_of_selection(selection: &str) -> Option<&str> {
    match selection.find('/') {
        Some(slash) if slash > 0 => Some(&selection[..slash]),
        _ => None,
    }
}
