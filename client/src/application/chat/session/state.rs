//! [`UnifiedSessionState`]: what the session client shows the chat at one
//! moment, beside the conversation itself (the display).
use crate::agent::contract::dto::{AgentProjection, Capability, DraftReference, PromptMention};
use crate::agent::contract::session_port::{
    AgentControllerState, ComputeWakeState, MachineCapabilities, ProviderCapability,
    SessionBindingMode, SessionControlSpec, SessionDiagnostic, SessionPortError, SlashCommandSpec,
    TeamSessionMeta,
};
use crate::application::chat::domain::interactions::Interactions;
use crate::application::chat::domain::transcript_rows::{
    PendingTranscriptSubmission, shows_submission,
};

/// The last unsuccessful receipt. A surface that already cleared its
/// composer can still show what failed, without offering automatic replay.
#[derive(Clone, Debug)]
pub struct FailedSubmission {
    pub id: String,
    pub prompt: String,
    pub delivery: super::Delivery,
    pub(super) error: SessionPortError,
    // Retain only text and workspace paths. Never keep image data, staged
    // handles or computer grants here.
    pub(super) retry: Option<std::sync::Arc<[crate::agent::contract::session_port::InputPart]>>,
}

/// The session at one moment: the client's own state (draft, references,
/// the person's choices, what is going out) with the machine's status laid
/// over it.
#[derive(Clone, Debug, Default)]
pub struct UnifiedSessionState {
    pub capabilities: MachineCapabilities,
    pub session_id: Option<String>,
    pub record_title: Option<String>,
    pub selected_provider_id: Option<String>,
    pub runtime_label_override: Option<String>,
    pub runtime_icon_override: Option<String>,
    pub binding_mode: SessionBindingMode,
    pub selected_model_id: Option<String>,
    pub selected_effort: Option<String>,
    pub selected_mode_id: Option<String>,
    /// The session has no turn yet, by its status and its display.
    pub runs_empty: bool,
    pub draft: String,
    /// Reference spans inside [`Self::draft`], in UTF-16 units.
    pub draft_mentions: Vec<PromptMention>,
    pub pending_request_id: Option<String>,
    pub pending_prompt: Option<String>,
    pub failed_submission: Option<FailedSubmission>,
    /// Available only after the receipt. A push can already have shown
    /// this request's user message before we learn the run id.
    pub pending_run_id: Option<String>,
    pub shared: bool,
    pub chat_computers: Vec<crate::agent::contract::session_port::ChatComputer>,
    pub active_computers: Vec<String>,
    pub computer_pending: bool,
    pub computer_failed: bool,
    pub current_user_id: Option<String>,
    pub owner_user_id: Option<String>,
    pub owner_name: Option<String>,
    pub team: TeamSessionMeta,
    pub submitting: bool,
    pub loading: bool,
    /// Resolved once against this snapshot's display, also used to address controls.
    pub active_run_id: Option<String>,
    pub is_running: bool,
    /// When this client last saw the session move: it sent a turn, or the
    /// display changed. A live turn quiet for long says what it waits on
    /// ([`quiet_turn`]).
    ///
    /// [`quiet_turn`]: crate::application::chat::domain::turn_wait::quiet_turn
    pub last_progress_at: Option<std::time::Instant>,
    pub stopping: bool,
    pub resolving: bool,
    pub reply_receipts: super::ReplyReceipts,
    pub taking_over: bool,
    pub reconnecting: bool,
    pub wake_state: ComputeWakeState,
    pub can_release: bool,
    pub is_waiting_approval: bool,
    pub is_waiting_question: bool,
    pub controls: Vec<SessionControlSpec>,
    pub commands: Vec<SlashCommandSpec>,
    pub diagnostic: Option<SessionDiagnostic>,
    pub exceptional_state: Option<String>,
    pub exceptional_code: Option<String>,
    /// Why the last turn ended that way, in words.
    pub exceptional_message: Option<String>,
    pub error: Option<SessionPortError>,
    /// The machine's Agent state, when it reports one (see
    /// [`SessionStatus::agent`]); its draft is this client's and its display
    /// the one the client follows.
    ///
    /// [`SessionStatus::agent`]: crate::agent::contract::session_port::SessionStatus::agent
    pub agent: Option<Box<AgentControllerState>>,
    /// The draft's references: the machine's own when it stages them,
    /// otherwise the ones this client keeps for the turn.
    pub references: Vec<DraftReference>,
    /// Preview URLs of the draft's references, by reference id.
    pub reference_previews: Vec<(String, String)>,
}

impl UnifiedSessionState {
    pub(super) fn clear_failure(&mut self, id: &str) {
        if self.failed_submission.as_ref().is_some_and(|f| f.id == id)
            && let Some(failed) = self.failed_submission.take()
            && self.error.as_ref() == Some(&failed.error)
        {
            self.error = None;
        }
    }

    pub(super) fn clear_submission(&mut self) {
        self.pending_request_id = None;
        self.pending_prompt = None;
        self.pending_run_id = None;
    }

    /// Resolve the preview against this exact frame. A displayed message
    /// retires the preview, but only the receipt can finish the actual send.
    pub(super) fn reconcile_submission(&mut self, display: &AgentProjection) -> Option<String> {
        if self.pending_request_id.is_none() {
            self.pending_request_id = self
                .agent
                .as_ref()
                .and_then(|a| a.pending_intent.as_ref())
                .map(|intent| intent.id.clone())
                .filter(|id| !id.is_empty());
        }
        let mut confirmed_run = None;
        if let Some(request) = self.pending_request_id.as_deref()
            && shows_submission(display, request, self.pending_run_id.as_deref())
        {
            confirmed_run = self.pending_run_id.take();
            self.clear_submission();
        }
        if let Some(agent) = self.agent.as_mut() {
            agent.pending_prompt.clone_from(&self.pending_prompt);
            if agent.pending_intent.as_ref().is_some_and(|intent| {
                self.pending_request_id.as_deref() != Some(intent.id.as_str())
            }) {
                agent.pending_intent = None;
            }
        }
        confirmed_run
    }

    /// The transcript consumes one identified preview on every machine.
    pub fn pending_transcript(&self) -> Option<PendingTranscriptSubmission> {
        let id = self
            .pending_request_id
            .as_ref()
            .filter(|id| !id.is_empty())?;
        let prompt = self.pending_prompt.as_ref()?;
        let intent = self.agent.as_ref().and_then(|a| a.pending_intent.as_ref());
        let references = intent.map(|i| i.references.clone()).unwrap_or_default();
        if prompt.is_empty() && references.is_empty() {
            return None;
        }
        Some(PendingTranscriptSubmission {
            id: id.clone(),
            prompt: prompt.clone(),
            references,
            prompt_mentions: intent
                .map(|i| i.prompt_mentions.clone())
                .unwrap_or_default(),
        })
    }

    pub fn running(&self) -> bool {
        self.is_running
    }

    pub fn waiting_approval(&self) -> bool {
        self.is_waiting_approval
    }

    pub fn waiting_question(&self) -> bool {
        self.is_waiting_question
    }

    /// Use the display paired with this snapshot, including on the command path.
    /// A directory badge alone can never authorize a reply.
    pub fn interactions(&self, display: &AgentProjection) -> Interactions {
        if self.stopping {
            return Interactions::default();
        }
        self.pending_interactions(display)
    }

    /// The editor can retain an unanswered draft while stop is pending.
    /// Only `interactions` enables controls or submission.
    pub fn pending_interactions(&self, display: &AgentProjection) -> Interactions {
        if self.is_read_only() {
            return Interactions::default();
        }
        let mut current = Interactions::from_display(display, self.active_run_id.as_deref());
        if !self.capabilities.supports_approvals || !self.waiting_approval() {
            current.approvals.clear();
        }
        if !self.capabilities.supports_questions || !self.waiting_question() {
            current.questions.clear();
        }
        current.resolving = self.resolving || self.stopping;
        self.reply_receipts.apply(&mut current);
        current
    }

    pub fn is_empty_conversation(&self) -> bool {
        self.runs_empty
    }

    pub fn is_read_only(&self) -> bool {
        self.is_teammate_readonly()
            || self
                .agent
                .as_ref()
                .is_some_and(|agent| agent.capability(Capability::ReadOnly))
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
        self.capabilities.collaboration.team_visibility
            && self.team.is_team_context(self.current_user_id.as_deref())
    }

    /// Active provider descriptor from `capabilities.providers`.
    pub fn active_provider(&self) -> Option<&ProviderCapability> {
        match self.selected_provider_id.as_deref() {
            Some(id) => self.capabilities.providers.iter().find(|p| p.id == id),
            None if self.session_id.is_none() && !self.binding_mode.is_locked() => {
                self.capabilities.providers.first()
            }
            None => None,
        }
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
