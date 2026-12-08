//! [`UnifiedSessionState`]: what the session client shows the chat at one
//! moment.
use crate::agent::contract::dto::{DraftReference, PromptMention};
use crate::agent::contract::session_port::{
    AgentControllerState, ComputeWakeState, DurableRun, DurableRunState, MachineCapabilities,
    ProviderCapability, SessionBindingMode, SessionControlSpec, SessionDiagnostic,
    SessionPortError, SlashCommandSpec, TeamSessionMeta,
};

/// Immutable UI snapshot projected from [`UnifiedSessionController`].
#[derive(Clone, Debug, Default)]
pub struct UnifiedSessionState {
    pub capabilities: MachineCapabilities,
    pub session_id: Option<String>,
    pub title_hint: Option<String>,
    pub selected_provider_id: Option<String>,
    pub runtime_label_override: Option<String>,
    pub runtime_icon_override: Option<String>,
    pub binding_mode: SessionBindingMode,
    pub selected_model_id: Option<String>,
    pub selected_effort: Option<String>,
    pub selected_mode_id: Option<String>,
    pub runs: Vec<DurableRun>,
    pub runs_empty: bool,
    pub draft: String,
    /// Reference spans inside [`Self::draft`], in UTF-16 units.
    pub draft_mentions: Vec<PromptMention>,
    pub pending_request_id: Option<String>,
    pub pending_prompt: Option<String>,
    pub shared: bool,
    pub current_user_id: Option<String>,
    pub owner_user_id: Option<String>,
    pub owner_name: Option<String>,
    pub team: TeamSessionMeta,
    pub submitting: bool,
    pub loading: bool,
    pub running_live: bool,
    pub stopping: bool,
    pub resolving: bool,
    pub taking_over: bool,
    pub reconnecting: bool,
    pub wake_state: ComputeWakeState,
    pub can_release: bool,
    pub waiting_approval_live: bool,
    pub waiting_question_live: bool,
    pub controls: Vec<SessionControlSpec>,
    pub commands: Vec<SlashCommandSpec>,
    pub diagnostic: Option<SessionDiagnostic>,
    pub exceptional_state: Option<String>,
    pub exceptional_code: Option<String>,
    pub error: Option<SessionPortError>,
    pub has_live_snapshot: bool,
    /// The whole session state, when the machine's Agent engine reports it
    /// (see [`SessionBackendSnapshot::engine`]); its draft is this client's.
    pub engine: Option<Box<AgentControllerState>>,
    /// The draft's references: the machine's own when it stages them,
    /// otherwise the ones this client keeps for the turn.
    pub references: Vec<DraftReference>,
    /// Preview URLs of the draft's references, by reference id.
    pub reference_previews: Vec<(String, String)>,
}

impl UnifiedSessionState {
    pub fn running(&self) -> bool {
        if self.has_live_snapshot {
            self.running_live
        } else {
            self.runs.last().is_some_and(|r| r.state.is_active())
        }
    }

    pub fn waiting_approval(&self) -> bool {
        if self.has_live_snapshot {
            self.waiting_approval_live
        } else {
            self.runs
                .last()
                .is_some_and(|r| r.state == DurableRunState::WaitingApproval)
        }
    }

    pub fn waiting_question(&self) -> bool {
        if self.has_live_snapshot {
            self.waiting_question_live
        } else {
            self.runs
                .last()
                .is_some_and(|r| r.state.is_active() && !r.questions.is_empty())
        }
    }

    /// The session is bound to one runtime or saved session.
    pub fn binding_locked(&self) -> bool {
        self.binding_mode != SessionBindingMode::Unbound
    }

    pub fn is_empty_conversation(&self) -> bool {
        if self.has_live_snapshot {
            self.runs_empty
        } else {
            self.runs.is_empty()
        }
    }

    /// True only when the target machine supports collaborative takeover and
    /// another teammate currently owns the session.
    pub fn is_teammate_readonly(&self) -> bool {
        if !self.capabilities.collaboration.takeover {
            return false;
        }
        if self.session_id.is_none() && self.is_empty_conversation() {
            return false;
        }
        let owner = self
            .team
            .owner_user_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| self.owner_user_id.as_deref().filter(|s| !s.is_empty()));
        owner
            .zip(self.current_user_id.as_deref().filter(|s| !s.is_empty()))
            .is_some_and(|(owner, me)| owner != me)
    }

    /// True when this session participates in a Team machine or shared channel.
    pub fn is_team_context(&self) -> bool {
        if !self.capabilities.collaboration.team_visibility {
            return false;
        }
        if self.has_live_snapshot {
            self.team.is_team_context(self.current_user_id.as_deref())
        } else {
            true
        }
    }

    /// Active provider descriptor from `capabilities.providers`.
    pub fn active_provider(&self) -> Option<&ProviderCapability> {
        if let Some(selected) = self.selected_provider_id.as_deref()
            && let Some(found) = self
                .capabilities
                .providers
                .iter()
                .find(|p| p.id == selected)
        {
            return Some(found);
        }
        self.capabilities.providers.first()
    }

    /// Effective display name of the current owner (for `TaskBar` / `ReadOnlyTaskDock`).
    pub fn effective_owner_name(&self) -> Option<String> {
        self.team
            .owner_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.owner_name.clone().filter(|s| !s.trim().is_empty()))
    }

    /// Effective owner user ID (for tone key / ownership comparison).
    pub fn effective_owner_id(&self) -> Option<String> {
        self.team
            .owner_user_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.owner_user_id.clone().filter(|s| !s.trim().is_empty()))
    }
}
