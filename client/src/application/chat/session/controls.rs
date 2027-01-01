//! Transport feedback is scoped to the exact interaction the person answered.
//! A receipt can precede the next display. Retain it until that request
//! changes, even if an unrelated row or a sibling request changes first.
use super::UnifiedSessionState;
use crate::agent::contract::dto::{AgentProjection, Approval, Question};
use crate::agent::contract::session_port::{SessionPortError, SessionPortErrorCode};
use crate::application::chat::domain::interactions::Interactions;
use std::sync::Arc;

/// The exact interaction displayed when a control was created. A runtime
/// can reissue the same request ID within a turn, with a new sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyTarget {
    pub(super) turn: String,
    pub(super) id: String,
    sequence: i64,
    status: Option<String>,
}

impl ReplyTarget {
    pub fn matches_approval(&self, a: &Approval) -> bool {
        self.turn == a.turn_id
            && self.id == a.request_id
            && self.sequence == a.sequence
            && self.status == a.reply_status
    }

    pub fn matches_question(&self, q: &Question) -> bool {
        self.turn == q.turn_id
            && self.id == q.request_id
            && self.sequence == q.sequence
            && self.status == q.reply_status
    }
}

impl From<&Approval> for ReplyTarget {
    fn from(a: &Approval) -> Self {
        Self {
            turn: a.turn_id.clone(),
            id: a.request_id.clone(),
            sequence: a.sequence,
            status: a.reply_status.clone(),
        }
    }
}

impl From<&Question> for ReplyTarget {
    fn from(q: &Question) -> Self {
        Self {
            turn: q.turn_id.clone(),
            id: q.request_id.clone(),
            sequence: q.sequence,
            status: q.reply_status.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ControlTarget {
    Stop(String),
    Approval(ReplyTarget),
    Question(ReplyTarget),
    Takeover(String),
}

impl ControlTarget {
    fn current(&self, state: &UnifiedSessionState, interactions: &Interactions) -> bool {
        match self {
            Self::Stop(id) => {
                state.running()
                    && !state.is_read_only()
                    && state
                        .active_run_id
                        .as_ref()
                        .is_none_or(|active| active == id)
            }
            Self::Approval(key) => interactions
                .approvals
                .iter()
                .any(|a| key.matches_approval(a)),
            Self::Question(key) => interactions
                .questions
                .iter()
                .any(|q| key.matches_question(q)),
            Self::Takeover(id) => state.session_id.as_ref() == Some(id),
        }
    }
}

/// Only presentation copies receive this overlay. The Server display and its
/// revision remain intact for replay, equality checks and the next read.
#[derive(Clone, Debug, Default)]
pub struct ReplyReceipts(Vec<(ControlTarget, &'static str)>);

impl ReplyReceipts {
    pub(super) fn apply(&self, interactions: &mut Interactions) {
        for (target, status) in &self.0 {
            match target {
                ControlTarget::Approval(key) => {
                    if let Some(a) = interactions
                        .approvals
                        .iter_mut()
                        .find(|a| key.matches_approval(a))
                    {
                        Arc::make_mut(a).reply_status = Some((*status).into());
                    }
                }
                ControlTarget::Question(key) => {
                    if let Some(q) = interactions
                        .questions
                        .iter_mut()
                        .find(|q| key.matches_question(q))
                    {
                        Arc::make_mut(q).reply_status = Some((*status).into());
                    }
                }
                _ => {}
            }
        }
    }
}

#[derive(Default)]
pub(super) struct ControlFeedback {
    pending: Vec<ControlTarget>,
    receipts: ReplyReceipts,
    pub(super) failure: Option<(ControlTarget, SessionPortError)>,
}

impl ControlFeedback {
    pub(super) fn begin(&mut self, key: &ControlTarget) -> bool {
        if self.pending.contains(key) || self.receipts.0.iter().any(|(k, _)| k == key) {
            return false;
        }
        if self
            .failure
            .as_ref()
            .is_some_and(|(failed, _)| failed == key)
        {
            self.failure = None;
        }
        self.pending.push(key.clone());
        true
    }

    pub(super) fn finish(&mut self, key: ControlTarget, error: Option<SessionPortError>) {
        let Some(index) = self.pending.iter().position(|pending| *pending == key) else {
            // A newer display retired it while the call was in flight.
            return;
        };
        self.pending.swap_remove(index);
        if matches!(key, ControlTarget::Approval(_) | ControlTarget::Question(_)) {
            match error.as_ref().map(|e| &e.code) {
                None => self.receipts.0.push((key.clone(), "accepted")),
                Some(SessionPortErrorCode::OutcomeUnknown) => {
                    self.receipts.0.push((key.clone(), "outcome-unknown"))
                }
                _ => {}
            }
        }
        if let Some(error) = error {
            self.failure = Some((key, error));
        }
    }

    pub(super) fn apply(&mut self, state: &mut UnifiedSessionState, display: &AgentProjection) {
        if self.pending.is_empty() && self.receipts.0.is_empty() && self.failure.is_none() {
            return;
        }
        let interactions = state.pending_interactions(display);
        self.pending
            .retain(|target| target.current(state, &interactions));
        self.receipts
            .0
            .retain(|(target, _)| target.current(state, &interactions));
        state.reply_receipts.clone_from(&self.receipts);
        for target in &self.pending {
            match target {
                ControlTarget::Stop(_) => state.stopping = true,
                ControlTarget::Takeover(_) => state.taking_over = true,
                _ => state.resolving = true,
            }
        }
        if let Some((target, error)) = &self.failure {
            if target.current(state, &interactions) {
                state.error.get_or_insert_with(|| error.clone());
            } else {
                self.failure = None;
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/chat/unit/po_client/application/chat/session/controls.rs"]
mod unit_tests;
