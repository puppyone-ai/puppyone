//! One turn of the conversation: sending it (with a fresh request id the
//! machine dedupes on), stopping it, answering its approvals and questions,
//! retrying and taking it over. Every operation reaches the machine only
//! through its [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort);
//! what it changed shows through the display the client follows.
use super::client::UnifiedSessionController;
use super::controls::{ControlTarget, ReplyTarget};
use super::references::InlineReferences;
use super::state::UnifiedSessionState;
use crate::agent::contract::session_port::{
    InputPart, QuestionAnswerEntry, SessionBindingMode, SessionControlAction, SessionPortError,
    SessionPortErrorCode, SessionVisibility, SubmitTurn,
};
use crate::application::chat::QuestionResolution;

impl UnifiedSessionState {
    /// A refused message may be retried while the composer still holds that
    /// same draft. An old button cannot send a newer draft or replay a turn
    /// whose receipt was lost.
    pub(super) fn retry_parts(&self, id: &str) -> Option<&[InputPart]> {
        let failed = self.failed_submission.as_ref()?;
        if failed.id != id
            || failed.delivery != super::Delivery::Refused
            || self.is_read_only()
            || self.submitting
            || !self.draft_mentions.is_empty()
            || !self.references.is_empty()
        {
            return None;
        }
        let parts = failed.retry.as_deref()?;
        match parts.first() {
            Some(InputPart::Text { text }) if text == &self.draft => Some(parts),
            _ => None,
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
        self.submit_draft_with_directory(computers, None)
    }

    pub fn submit_draft_with_directory(
        &self,
        computers: Vec<super::ComputerSelection>,
        directory: Option<crate::server_access::apps::managed::Directory>,
    ) -> Result<String, SessionPortError> {
        let snapshot = self.snapshot();
        // Never widen a pin. In particular an unresolved/removed @ must
        // not silently switch the submission back to the account directory.
        if directory.is_some()
            && (!computers.is_empty()
                || !snapshot.chat_computers.is_empty()
                || !snapshot.capabilities.supports_chat_directory()
                || !snapshot
                    .capabilities
                    .machine_kind
                    .accepts_client_lease(snapshot.shared))
        {
            return Err(SessionPortError::conflict("The computer scope changed."));
        }
        let mut parts = Vec::new();
        if !crate::text::trim(&snapshot.draft).is_empty() {
            parts.push(InputPart::Text {
                text: snapshot.draft.clone(),
            });
        }
        let (references, inline) = self.take_reference_parts();
        parts.extend(references);
        self.submit_with_draft(parts, snapshot, inline, computers, directory, None)
    }

    /// Answers the pending question as the dock resolved it.
    pub fn resolve_question_with(&self, seen: &ReplyTarget, resolution: &QuestionResolution) {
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
        self.resolve_question(seen, answers, resolution.rejected == Some(true));
    }

    pub fn dismiss_error(&self) {
        self.core.controls.lock().unwrap().failure = None;
        self.core.patch(|s| {
            s.error = None;
            s.failed_submission = None;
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
        self.submit_with_draft(parts, self.snapshot(), None, Vec::new(), None, None)
    }

    pub fn retry_refused(&self, id: &str) -> Result<String, SessionPortError> {
        let snapshot = self.snapshot();
        let parts = snapshot
            .retry_parts(id)
            .ok_or_else(|| SessionPortError::conflict("This message can no longer be retried."))?
            .to_vec();
        self.submit_with_draft(parts, snapshot, None, Vec::new(), None, Some(id))
    }

    fn submit_with_draft(
        &self,
        parts: Vec<InputPart>,
        snap: UnifiedSessionState,
        inline: Option<InlineReferences>,
        computers: Vec<super::ComputerSelection>,
        directory: Option<crate::server_access::apps::managed::Directory>,
        retry_of: Option<&str>,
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
        let validation = if snap.is_read_only() {
            Err(SessionPortError::conflict("This chat is read-only."))
        } else if snap.computer_pending {
            Err(SessionPortError::conflict(crate::localization::t(
                "agent.computer.loading",
            )))
        } else if snap.computer_failed || (computers.is_empty() && !snap.chat_computers.is_empty())
        {
            Err(SessionPortError::conflict(crate::localization::t(
                "agent.computer.unavailable",
            )))
        } else if (!computers.is_empty() || directory.is_some())
            && (!snap
                .capabilities
                .machine_kind
                .accepts_client_lease(snap.shared)
                || snap.running()
                || snap.submitting)
        {
            Err(SessionPortError::conflict(
                "Select a computer in an idle private local chat.",
            ))
        } else if matches!(snap.binding_mode, SessionBindingMode::Restoring { .. }) {
            Err(SessionPortError::conflict(
                "Wait for the Server to confirm the chat's Agent.",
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
        if let Some(id) = retry_of {
            // Consume only after validation, under the same lock used by
            // receipts. Two taps that both read the last frame cannot resend twice.
            let mut state = self.core.state.lock().unwrap();
            if state.retry_parts(id).is_none() {
                return Err(SessionPortError::conflict(
                    "This message can no longer be retried.",
                ));
            }
            state.clear_failure(id);
        }
        self.core.revoke_computer();
        let request_id = turn.request_id.clone();
        let prompt = turn.prompt_text();
        let retry = (computers.is_empty() && turn.mentions.is_empty()
            && matches!(&turn.parts[..], [InputPart::Text { text }, rest @ ..]
                if text == &snap.draft && rest.iter().all(|p| matches!(p, InputPart::WorkspaceMention { display_name: None, .. }))))
            .then(|| std::sync::Arc::from(turn.parts.as_slice()));
        self.core.patch(|s| {
            // The message shows at once, as what is going out (never as a
            // run: the machine makes the run).
            s.failed_submission = None;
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
                if !computers.is_empty() || directory.is_some() {
                    let references =
                        core.open_computers(&sent_id, computers, directory, port.clone(), multi)?;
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
                    // A receipt confirms the Server has compared or saved the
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
                        // A refused turn comes back to the composer, unless
                        // the person already wrote something new. When it may
                        // have reached the machine after all, it does not:
                        // sending it again could run it twice.
                        let maybe_delivered = err.code == SessionPortErrorCode::OutcomeUnknown;
                        s.failed_submission =
                            s.pending_prompt
                                .take()
                                .map(|prompt| super::FailedSubmission {
                                    id: sent_id.clone(),
                                    prompt,
                                    error: err.clone(),
                                    retry: if maybe_delivered { None } else { retry },
                                    delivery: if maybe_delivered {
                                        super::Delivery::Unknown
                                    } else {
                                        super::Delivery::Refused
                                    },
                                });
                        s.clear_submission();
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

    fn send_control(&self, target: String, key: ControlTarget, action: SessionControlAction) {
        let core = self.core.clone();
        if !core.controls.lock().unwrap().begin(&key) {
            return;
        }
        core.wake.notify();
        let port = self.core.current_port();
        self.dispatch(move || {
            let sent = port.control(&target, action);
            core.controls.lock().unwrap().finish(key, sent.err());
            core.follow();
            core.wake.notify();
        });
    }

    pub fn stop(&self) {
        let snap = self.snapshot();
        if !snap.running() || snap.stopping || snap.is_read_only() {
            return;
        }
        if let Some(target) = Self::control_target(&snap) {
            self.core.revoke_computer();
            self.send_control(
                target.clone(),
                ControlTarget::Stop(target),
                SessionControlAction::Stop,
            );
        }
    }

    /// A decision is bound to the turn and request the person actually saw.
    /// The Client owns the wire decision ID and allow flag on every surface.
    pub fn resolve_approval(&self, seen: &ReplyTarget, decision: &str) {
        let (snap, display) = self.snapshot_with_display();
        let Some(target) = Self::control_target(&snap) else {
            return;
        };
        let requests = snap.interactions(&display);
        let Some(request) = requests
            .approval_for(&seen.turn, &seen.id, decision)
            .filter(|request| seen.matches_approval(request))
        else {
            return;
        };
        self.send_control(
            target,
            ControlTarget::Approval(seen.clone()),
            SessionControlAction::ResolveApproval {
                call_id: request.request_id.clone(),
                decision_id: uuid::Uuid::new_v4().to_string(),
                allow: matches!(decision, "accept" | "acceptForSession"),
                decision: Some(decision.to_owned()),
            },
        );
    }

    /// Answers the pending question; `rejected` declines it.
    pub fn resolve_question(
        &self,
        seen: &ReplyTarget,
        answers: Vec<QuestionAnswerEntry>,
        rejected: bool,
    ) {
        let (snap, display) = self.snapshot_with_display();
        let Some(target) = Self::control_target(&snap) else {
            return;
        };
        let requests = snap.interactions(&display);
        let Some(request) = requests
            .question_for(&seen.turn, &seen.id)
            .filter(|request| seen.matches_question(request))
        else {
            return;
        };
        self.send_control(
            target,
            ControlTarget::Question(seen.clone()),
            SessionControlAction::ResolveQuestion {
                request_id: request.request_id.clone(),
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
        self.send_control(
            session_id.clone(),
            ControlTarget::Takeover(session_id),
            SessionControlAction::Takeover,
        );
    }
}
