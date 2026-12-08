//! `application/agent-controller-state.ts`: the controller's state patches
//! and its phase graph. The state itself is the contract's session state
//! ([`AgentControllerState`]).
//!
//! `patch(Partial<AgentControllerState>)` is [`StatePatch`]: a field that
//! is `None` is absent from the patch, `Some(None)` sets a nullable field
//! to `null`/`undefined`.
use super::agent_error::ErrorDescriptor;
use crate::agent::contract::dto::{
    AgentProjection, DraftReference, PromptMention, RuntimeInspection, SessionControl,
    SessionMetadata, SubmissionIntent,
};
pub use crate::agent::contract::session_port::{
    AgentControllerPhase, AgentControllerState, AgentDisplayRecovery, AgentDisplayRecoveryCause,
    AgentDisplayRecoveryPolicy, AgentDisplayRecoveryStage, AgentSessionPreparation,
    AgentSubmissionStage, ReplicaStatus, StateName, StopRequest, StopRequestStatus,
};
use std::sync::Arc;

macro_rules! state_patch {
    ($($field:ident : $ty:ty),* $(,)?) => {
        /// `Partial<AgentControllerState>`.
        #[derive(Clone, Debug, Default)]
        pub struct StatePatch { $(pub $field: Option<$ty>,)* }

        impl StatePatch {
            pub fn new() -> Self {
                Self::default()
            }
            $(
                pub fn $field(mut self, value: $ty) -> Self {
                    self.$field = Some(value);
                    self
                }
            )*
            /// `{ ...state, ...patch }`.
            pub fn apply_to(self, state: &mut AgentControllerState) {
                $(if let Some(value) = self.$field { state.$field = value; })*
            }
        }
    };
}

state_patch!(
    phase: AgentControllerPhase,
    inspection: Option<RuntimeInspection>,
    session: Option<SessionMetadata>,
    control: Option<SessionControl>,
    replica_status: ReplicaStatus,
    projection: AgentProjection,
    selected_runtime_id: Option<String>,
    selected_provider_id: Option<String>,
    selected_model: Option<String>,
    selected_effort: Option<String>,
    selected_mode: Option<String>,
    draft: String,
    draft_mentions: Vec<PromptMention>,
    pending_prompt: Option<String>,
    pending_intent: Option<SubmissionIntent>,
    session_preparation: AgentSessionPreparation,
    references: Vec<DraftReference>,
    error: Option<ErrorDescriptor>,
    submitting: bool,
    stopping: bool,
    stop_request: Option<Arc<StopRequest>>,
    display_recovery: Option<AgentDisplayRecovery>,
    initialized: bool,
);

/// `agentControllerTransitions[phase]`.
pub fn agent_controller_transitions(
    phase: AgentControllerPhase,
) -> &'static [AgentControllerPhase] {
    use AgentControllerPhase::*;
    match phase {
        Idle => &[Discovering, Restoring, Creating, Ready, Failed],
        Discovering => &[Restoring, Ready, Failed],
        Restoring => &[Ready, Running, Failed, RuntimeExited],
        Ready => &[
            Discovering,
            Restoring,
            Creating,
            Running,
            Waiting,
            Failed,
            RuntimeExited,
        ],
        Creating => &[Ready, Running, Failed, RuntimeExited],
        Running => &[Running, Waiting, Ready, Failed, RuntimeExited],
        Waiting => &[Waiting, Running, Ready, Failed, RuntimeExited],
        RuntimeExited => &[Discovering, Restoring, Creating, Ready, Failed],
        Failed => &[Discovering, Restoring, Creating, Ready, RuntimeExited],
    }
}
