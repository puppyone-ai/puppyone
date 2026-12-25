//! One turn of the conversation: sending it (with a fresh request id the
//! machine dedupes on), stopping it, answering its approvals and questions,
//! retrying and taking it over. Every operation reaches the machine only
//! through its [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort);
//! what it changed shows through the display the client follows.
use super::client::UnifiedSessionController;
use super::references::InlineReferences;
use super::state::UnifiedSessionState;
use crate::agent::contract::dto::AgentProjection;
use crate::agent::contract::session_port::{
    InputPart, QuestionAnswerEntry, SessionBindingMode, SessionControlAction, SessionPortError,
    SessionPortErrorCode, SessionVisibility, SubmitTurn,
};
use crate::features::chat_session::QuestionResolution;

/// A push can confirm a control before its call returns. Keep transport
/// feedback scoped to the actual turn and interaction, not to the next card.
#[derive(Clone, PartialEq, Eq)]
enum ControlTarget {
    Stop(String),
    Approval(String, String),
    Question(String, String),
    Takeover(String),
}

impl ControlTarget {
    fn current(&self, snapshot: &UnifiedSessionState, display: &AgentProjection) -> bool {
        let running = |id: &String| {
            snapshot.running()
                && snapshot
                    .active_run_id
                    .as_deref()
                    .or_else(|| display.running_turn())
                    .unwrap_or(id)
                    == id
                && !snapshot.is_teammate_readonly()
        };
        match self {
            Self::Stop(id) => running(id),
            Self::Approval(id, call) => {
                running(id) && display.approvals.iter().any(|a| a.request_id == *call)
            }
            Self::Question(id, request) => {
                running(id) && display.questions.iter().any(|q| q.request_id == *request)
            }
            Self::Takeover(id) => snapshot.session_id.as_ref() == Some(id),
        }
    }
}

#[derive(Default)]
pub(super) struct ControlFeedback {
    pending: Vec<ControlTarget>,
    failure: Option<(ControlTarget, SessionPortError)>,
}

impl ControlFeedback {
    pub(super) fn apply(&mut self, state: &mut UnifiedSessionState, display: &AgentProjection) {
        self.pending.retain(|target| target.current(state, display));
        for target in &self.pending {
            match target {
                ControlTarget::Stop(_) => state.stopping = true,
                ControlTarget::Takeover(_) => state.taking_over = true,
                _ => state.resolving = true,
            }
        }
        if let Some((target, error)) = &self.failure {
            if target.current(state, display) {
                state.error.get_or_insert_with(|| error.clone());
            } else {
                self.failure = None;
            }
        }
    }
}

impl UnifiedSessionController {
    /// Sends the draft with its references: text, then each reference as the
    /// machine takes it (staged on the machine, inline image, workspace
    /// mention).
    pub fn submit_draft(&self) -> Result<String, SessionPortError> {
        self.submit_draft_with_computers(Vec::new())
    }

    pub fn submit_draft_with_computers(
        &self,
        computers: Vec<super::ComputerSelection>,
    ) -> Result<String, SessionPortError> {
        let snapshot = self.snapshot();
        let mut parts = Vec::new();
        if !crate::text::trim(&snapshot.draft).is_empty() {
            parts.push(InputPart::Text {
                text: snapshot.draft.clone(),
            });
        }
        let (references, inline) = self.take_reference_parts();
        parts.extend(references);
        self.submit_with_draft(parts, snapshot, inline, computers)
    }

    /// Answers the pending question as the dock resolved it.
    pub fn resolve_question_with(&self, request_id: String, resolution: &QuestionResolution) {
        let answers = resolution
            .answers
            .iter()
            .flatten()
            .enumerate()
            .map(|(index, answers)| QuestionAnswerEntry {
                question_id: index.to_string(),
                answers: answers.clone(),
            })
            .collect();
        self.resolve_question(request_id, answers, resolution.rejected == Some(true));
    }

    pub fn dismiss_error(&self) {
        self.core.controls.lock().unwrap().failure = None;
        self.core.patch(|s| {
            s.error = None;
            s.diagnostic = None;
        });
    }

    pub fn retry(&self) {
        let port = self.core.current_port();
        let core = self.core.clone();
        self.dispatch(move || {
            let retried = port.retry();
            core.patch(|s| s.error = retried.err());
            core.follow();
        });
    }

    /// Sends `parts` as the next turn, with a fresh request id the machine
    /// dedupes on; the turn shows through the display.
    pub fn submit(&self, parts: Vec<InputPart>) -> Result<String, SessionPortError> {
        self.submit_with_draft(parts, self.snapshot(), None, Vec::new())
    }

    fn submit_with_draft(
        &self,
        parts: Vec<InputPart>,
        snap: UnifiedSessionState,
        inline: Option<InlineReferences>,
        computers: Vec<super::ComputerSelection>,
    ) -> Result<String, SessionPortError> {
        let port = self.core.current_port();
        let visibility =
            snap.capabilities
                .collaboration
                .team_visibility
                .then_some(if snap.shared {
                    SessionVisibility::Project
                } else {
                    SessionVisibility::Private
                });
        let mut turn = SubmitTurn {
            mentions: snap.draft_mentions.clone(),
            request_id: uuid::Uuid::new_v4().to_string(),
            session_id: snap.session_id.clone(),
            provider_id: snap.selected_provider_id.clone(),
            model_id: snap.selected_model_id.clone(),
            effort: snap.selected_effort.clone(),
            mode_id: snap.selected_mode_id.clone(),
            visibility,
            parts,
        };
        let multi = snap.capabilities.supports_chat_computers();
        let validation = if snap.computer_pending {
            Err(SessionPortError::conflict(crate::localization::t(
                "agent.computer.loading",
            )))
        } else if snap.computer_failed || (computers.is_empty() && !snap.chat_computers.is_empty())
        {
            Err(SessionPortError::conflict(crate::localization::t(
                "agent.computer.unavailable",
            )))
        } else if (!computers.is_empty())
            && (snap.capabilities.machine_kind
                != crate::agent::contract::session_port::MachineKind::Local
                || snap.shared
                || snap.running()
                || snap.submitting)
        {
            Err(SessionPortError::conflict(
                "Select a computer in an idle private local chat.",
            ))
        } else if matches!(snap.binding_mode, SessionBindingMode::Restoring { .. }) {
            Err(SessionPortError::conflict(
                "Wait for the Host to confirm the chat's Agent.",
            ))
        } else if turn.mode_id.as_ref().is_some_and(|mode| {
            crate::agent::contract::session_port::permission::is_permission(mode)
                && !snap
                    .active_provider()
                    .is_some_and(|p| p.modes.contains(mode))
        }) {
            // Do not downgrade this submit. Release a stale override so the
            // user can send again even if the picker itself has disappeared.
            self.core.patch(|s| {
                if s.selected_mode_id == turn.mode_id {
                    s.selected_mode_id = None;
                }
            });
            Err(SessionPortError::invalid_input(crate::localization::t(
                "agent.permissions.unavailable",
            )))
        } else {
            turn.validate_for(&snap.capabilities)
        };
        if let Err(error) = validation {
            if let Some(inline) = inline {
                self.core
                    .references
                    .lock()
                    .unwrap()
                    .restore_if_empty(inline);
            }
            return Err(error);
        }
        self.core.revoke_computer();
        let request_id = turn.request_id.clone();
        let prompt = turn.prompt_text();
        self.core.patch(|s| {
            // The message shows at once, as what is going out (never as a
            // run: the machine makes the run).
            s.pending_request_id = Some(request_id.clone());
            s.pending_prompt = Some(prompt);
            s.pending_run_id = None;
            s.submitting = true;
            // The quiet clock starts at the send.
            s.last_progress_at = Some(std::time::Instant::now());
            s.draft.clear();
            s.draft_mentions.clear();
            s.error = None;
        });
        port.sync_draft("", &[]);
        let core = self.core.clone();
        let sent_id = request_id.clone();
        self.dispatch(move || {
            let selected = computers
                .iter()
                .filter_map(|c| c.intent.as_ref())
                .filter(|i| i.explicit)
                .map(|i| i.selection.clone())
                .collect::<Vec<_>>();
            let sent = (|| {
                if !computers.is_empty() {
                    let references =
                        core.open_computers(&sent_id, computers, port.clone(), multi)?;
                    turn.parts
                        .extend(references.into_iter().map(InputPart::Computer));
                }
                port.submit(turn)
            })();
            core.computer_receipt(&sent_id, sent.as_ref().ok());
            let mut restored = None;
            core.patch(|s| {
                // A launcher may already be on a different machine or even
                // awaiting another receipt. Only our request owns these fields.
                if s.pending_request_id.as_deref() != Some(sent_id.as_str()) {
                    return;
                }
                s.submitting = false;
                if !selected.is_empty() {
                    // A receipt confirms the Host has compared or saved the
                    // selection. Only a failed or ambiguous receipt needs a read.
                    match &sent {
                        Ok(run) if !run.session_id.is_empty() => {
                            core.remember_computer(run.session_id.clone(), selected)
                        }
                        _ => core.invalidate_computer(),
                    }
                }
                if multi && sent.is_err() {
                    core.invalidate_computer();
                }
                match sent {
                    Ok(run) => {
                        if s.session_id.is_none() && !run.session_id.is_empty() {
                            s.session_id = Some(run.session_id);
                        }
                        s.pending_run_id = Some(run.id);
                    }
                    Err(err) => {
                        s.clear_submission();
                        // A refused turn comes back to the composer, unless
                        // the person already wrote something new. When it may
                        // have reached the machine after all, it does not:
                        // sending it again could run it twice.
                        let maybe_delivered = err.code == SessionPortErrorCode::OutcomeUnknown;
                        if !maybe_delivered
                            && s.draft.is_empty()
                            && inline.is_none_or(|old| {
                                core.references.lock().unwrap().restore_if_empty(old)
                            })
                        {
                            s.draft = snap.draft.clone();
                            s.draft_mentions = snap.draft_mentions.clone();
                            restored = Some((snap.draft.clone(), snap.draft_mentions.clone()));
                        }
                        s.error = Some(err);
                    }
                }
            });
            if let Some((draft, mentions)) = restored {
                port.sync_draft(&draft, &mentions);
            }
            core.follow();
        });
        Ok(request_id)
    }

    /// Bind a control to the same observation that enabled it. Legacy ports
    /// without a turn id address controls by session, never by the last old turn.
    fn control_target(snap: &UnifiedSessionState) -> Option<String> {
        snap.active_run_id
            .clone()
            .or_else(|| snap.session_id.clone())
    }

    fn send_control(&self, target: String, action: SessionControlAction) {
        let key = match &action {
            SessionControlAction::Stop => ControlTarget::Stop(target.clone()),
            SessionControlAction::ResolveApproval { call_id, .. } => {
                ControlTarget::Approval(target.clone(), call_id.clone())
            }
            SessionControlAction::ResolveQuestion { request_id, .. } => {
                ControlTarget::Question(target.clone(), request_id.clone())
            }
            SessionControlAction::Takeover => ControlTarget::Takeover(target.clone()),
            _ => unreachable!("not a turn control"),
        };
        let core = self.core.clone();
        {
            let mut controls = core.controls.lock().unwrap();
            if controls.pending.contains(&key) {
                return;
            }
            if controls
                .failure
                .as_ref()
                .is_some_and(|(failed, _)| failed == &key)
            {
                controls.failure = None;
            }
            controls.pending.push(key.clone());
        }
        core.wake.notify();
        let port = self.core.current_port();
        self.dispatch(move || {
            let sent = port.control(&target, action);
            let mut controls = core.controls.lock().unwrap();
            if let Some(index) = controls.pending.iter().position(|pending| pending == &key) {
                controls.pending.swap_remove(index);
                if let Err(err) = sent {
                    controls.failure = Some((key, err));
                }
            }
            drop(controls);
            core.follow();
            core.wake.notify();
        });
    }

    pub fn stop(&self) {
        let snap = self.snapshot();
        if !snap.running() || snap.stopping || snap.is_teammate_readonly() {
            return;
        }
        if let Some(target) = Self::control_target(&snap) {
            self.core.revoke_computer();
            self.send_control(target, SessionControlAction::Stop);
        }
    }

    /// Answers the pending approval. `decision` names it (`accept`,
    /// `acceptForSession`, `decline`, `cancel`) for machines that offer more
    /// than allow/deny.
    pub fn resolve_approval(
        &self,
        call_id: String,
        decision_id: String,
        allow: bool,
        decision: Option<String>,
    ) {
        let (snap, display) = self.snapshot_with_display();
        let Some(target) = Self::control_target(&snap) else {
            return;
        };
        if !snap.capabilities.supports_approvals
            || !snap.waiting_approval()
            || snap.stopping
            || snap.resolving
            || snap.is_teammate_readonly()
            || !display.approvals.iter().any(|a| {
                a.request_id == call_id
                    && (a.turn_id.is_empty()
                        || snap
                            .active_run_id
                            .as_deref()
                            .is_none_or(|id| a.turn_id == id))
            })
        {
            return;
        }
        self.send_control(
            target,
            SessionControlAction::ResolveApproval {
                call_id,
                decision_id,
                allow,
                decision,
            },
        );
    }

    /// Answers the pending question; `rejected` declines it.
    pub fn resolve_question(
        &self,
        request_id: String,
        answers: Vec<QuestionAnswerEntry>,
        rejected: bool,
    ) {
        let (snap, display) = self.snapshot_with_display();
        let Some(target) = Self::control_target(&snap) else {
            return;
        };
        if !snap.capabilities.supports_questions
            || !snap.waiting_question()
            || snap.stopping
            || snap.resolving
            || snap.is_teammate_readonly()
            || !display.questions.iter().any(|q| {
                q.request_id == request_id
                    && (q.turn_id.is_empty()
                        || snap
                            .active_run_id
                            .as_deref()
                            .is_none_or(|id| q.turn_id == id))
            })
        {
            return;
        }
        self.send_control(
            target,
            SessionControlAction::ResolveQuestion {
                request_id,
                answers,
                rejected,
            },
        );
    }

    /// Takes over a teammate's session, on machines where teams share them.
    pub fn takeover(&self) {
        let snap = self.snapshot();
        let Some(session_id) = snap
            .session_id
            .filter(|_| snap.capabilities.collaboration.takeover)
        else {
            return;
        };
        self.send_control(session_id, SessionControlAction::Takeover);
    }
}
