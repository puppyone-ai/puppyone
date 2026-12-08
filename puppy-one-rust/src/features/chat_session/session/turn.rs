//! One turn of the conversation: sending it (with a fresh request id the
//! machine dedupes on), stopping it, answering its approvals and questions,
//! retrying and taking it over. Every operation reaches the machine only
//! through its [`AgentSessionPort`](crate::agent::contract::session_port::AgentSessionPort).
use super::client::UnifiedSessionController;
use crate::agent::contract::session_port::{
    DurableRunState, InputPart, QuestionAnswerEntry, SessionControlAction, SessionPortError,
    SessionVisibility, SubmitTurn,
};
use crate::features::chat_session::QuestionResolution;

impl UnifiedSessionController {
    /// Sends the draft with its references: text, then each reference as the
    /// machine takes it (staged on the machine, inline image, workspace
    /// mention).
    pub fn submit_draft(&self) -> Result<String, SessionPortError> {
        let snapshot = self.snapshot();
        let mut parts = Vec::new();
        if !crate::text::trim(&snapshot.draft).is_empty() {
            parts.push(InputPart::Text {
                text: snapshot.draft.clone(),
            });
        }
        parts.extend(self.take_reference_parts());
        self.submit(parts)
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
        self.core.patch(|s| {
            s.error = None;
            s.diagnostic = None;
        });
    }

    pub fn retry(&self) {
        let port = self.core.current_port();
        let core = self.core.clone();
        self.dispatch(move || {
            if let Err(err) = port.retry() {
                core.patch(|s| s.error = Some(err));
            } else {
                core.patch(|s| s.error = None);
            }
        });
    }

    /// Validates and submits a multimodal [`SubmitTurn`] with a fresh
    /// idempotency UUID, then streams cursor-ordered events until settled.
    pub fn submit(&self, parts: Vec<InputPart>) -> Result<String, SessionPortError> {
        let port = self.core.current_port();
        let snap = self.snapshot();
        let visibility = snap.capabilities.collaboration.team_visibility.then(|| {
            if snap.shared {
                SessionVisibility::Project
            } else {
                SessionVisibility::Private
            }
        });
        let turn = SubmitTurn {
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
        turn.validate_for(&snap.capabilities)?;
        let request_id = turn.request_id.clone();
        self.core.patch(|s| {
            s.submitting = true;
            s.draft.clear();
            s.draft_mentions.clear();
            s.error = None;
        });
        port.sync_draft("", &[]);
        let core = self.core.clone();
        let reactive = port.live_snapshot().is_some();
        self.dispatch(move || match port.submit(turn) {
            Ok(run) => {
                if reactive {
                    core.patch(|s| s.submitting = false);
                    return;
                }
                let run_id = run.id.clone();
                let should_poll =
                    run.state.is_active() && run.state != DurableRunState::WaitingApproval;
                core.upsert_run(run);
                core.patch(|s| s.submitting = false);
                if should_poll {
                    core.poll_until_settled(port, &run_id);
                }
            }
            Err(err) => {
                core.patch(|s| {
                    s.submitting = false;
                    s.error = Some(err);
                });
            }
        });
        Ok(request_id)
    }

    pub fn stop(&self) {
        let port = self.core.current_port();
        let snap = self.snapshot();
        let run_id = if snap.has_live_snapshot {
            if !snap.running() {
                return;
            }
            snap.session_id.unwrap_or_default()
        } else {
            let Some(id) = snap
                .runs
                .last()
                .filter(|r| r.state.is_active())
                .map(|r| r.id.clone())
            else {
                return;
            };
            id
        };
        self.core.patch(|s| s.stopping = true);
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(move || {
            match port.control(&run_id, SessionControlAction::Stop) {
                Ok(run) if !reactive => core.upsert_run(run),
                Ok(_) => {}
                Err(err) => core.patch(|s| s.error = Some(err)),
            }
            core.patch(|s| s.stopping = false);
        });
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
        let port = self.core.current_port();
        let snap = self.snapshot();
        if !snap.capabilities.supports_approvals {
            return;
        }
        let run_id = if snap.has_live_snapshot {
            snap.session_id.unwrap_or_default()
        } else {
            let Some(id) = snap.runs.last().map(|r| r.id.clone()) else {
                return;
            };
            id
        };
        self.core.patch(|s| s.resolving = true);
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(move || {
            let res = port.control(
                &run_id,
                SessionControlAction::ResolveApproval {
                    call_id,
                    decision_id,
                    allow,
                    decision,
                },
            );
            match res {
                Ok(run) if !reactive => {
                    let should_poll =
                        run.state.is_active() && run.state != DurableRunState::WaitingApproval;
                    core.upsert_run(run);
                    core.patch(|s| s.resolving = false);
                    if should_poll {
                        core.poll_until_settled(port, &run_id);
                    }
                }
                Ok(_) => core.patch(|s| s.resolving = false),
                Err(err) => {
                    core.patch(|s| {
                        s.resolving = false;
                        s.error = Some(err);
                    });
                }
            }
        });
    }

    /// Answers the pending question; `rejected` declines it.
    pub fn resolve_question(
        &self,
        request_id: String,
        answers: Vec<QuestionAnswerEntry>,
        rejected: bool,
    ) {
        let port = self.core.current_port();
        let snap = self.snapshot();
        if !snap.capabilities.supports_questions {
            return;
        }
        let run_id = if snap.has_live_snapshot {
            snap.session_id.unwrap_or_default()
        } else {
            let Some(id) = snap.runs.last().map(|r| r.id.clone()) else {
                return;
            };
            id
        };
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(move || {
            match port.control(
                &run_id,
                SessionControlAction::ResolveQuestion {
                    request_id,
                    answers,
                    rejected,
                },
            ) {
                Ok(run) if !reactive => core.upsert_run(run),
                Ok(_) => {}
                Err(err) => core.patch(|s| s.error = Some(err)),
            }
        });
    }

    pub fn takeover(&self) {
        let port = self.core.current_port();
        let snap = self.snapshot();
        let Some(sid) = snap
            .session_id
            .filter(|_| snap.capabilities.collaboration.takeover)
        else {
            return;
        };
        self.core.patch(|s| s.taking_over = true);
        let core = self.core.clone();
        let reactive = snap.has_live_snapshot;
        self.dispatch(
            move || match port.control(&sid, SessionControlAction::Takeover) {
                Ok(updated) => {
                    core.patch(|s| {
                        s.taking_over = false;
                        if !reactive {
                            let next_owner =
                                updated.sender_id.or_else(|| s.current_user_id.clone());
                            s.owner_user_id = next_owner.clone();
                            s.owner_name = updated.sender_name.clone();
                            s.team.owner_user_id = next_owner;
                            s.team.owner_name = updated.sender_name;
                        }
                    });
                }
                Err(err) => {
                    core.patch(|s| {
                        s.taking_over = false;
                        s.error = Some(err);
                    });
                }
            },
        );
    }
}
