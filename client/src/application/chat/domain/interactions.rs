//! One turn owns its requests. Resolve the turn before picking any UI card or
//! accepting a reply. The order of transcript rows is not an authority.
use crate::agent::contract::dto::{AgentProjection, Approval, Question};
use crate::agent::contract::protocol::ApprovalDecision;
use std::sync::Arc;

/// A queued reply is already committed locally. An uncertain delivery must
/// be reconciled with the Server before the same request can be answered.
pub fn reply_in_flight(status: Option<&str>) -> bool {
    !matches!(status, None | Some("" | "rejected" | "cancelled"))
}

/// Legacy agents omitted the ordinary allow/deny choices. Session-wide
/// approval always requires an explicit offer from this exact request.
pub fn offers_decision(request: &Approval, decision: &str) -> bool {
    ApprovalDecision::parse(decision).is_some()
        && if request.available_decisions.is_empty() {
            matches!(decision, "accept" | "decline" | "cancel")
        } else {
            request.available_decisions.iter().any(|id| id == decision)
        }
}

/// Some runtimes offer only cancellation as their negative decision.
pub fn negative_decision(request: &Approval) -> Option<&'static str> {
    ["decline", "cancel"]
        .into_iter()
        .find(|id| offers_decision(request, id))
}

/// A named active run wins over a stale display. A legacy request that
/// omits its turn can only inherit a matching, unambiguous display cursor.
#[derive(Clone, Copy)]
pub(super) enum InteractionTurn<'a> {
    None,
    Session,
    Turn { id: &'a str, allow_unnamed: bool },
}

impl<'a> InteractionTurn<'a> {
    pub(super) fn resolve(display: &'a AgentProjection, run: Option<&'a str>) -> Self {
        if display.approvals.is_empty() && display.questions.is_empty() {
            return Self::None;
        }
        Self::current(display, run)
    }

    fn current(display: &'a AgentProjection, run: Option<&'a str>) -> Self {
        let cursor = display.running_turn();
        let active = run.filter(|id| !id.is_empty());
        let mut visible = cursor;
        if visible.is_none() && display.running_turn_id.as_deref().is_none_or(str::is_empty) {
            let mut running = display
                .turns
                .iter()
                .filter(|turn| turn.status == "running" && !turn.is_terminal())
                .map(|turn| turn.id.as_str())
                .filter(|id| !id.is_empty());
            visible = running.next();
            if running.next().is_some() {
                visible = None;
            }
        }
        let Some(id) = active.or(visible) else {
            // Older session-scoped ports may have requests and no turn rows at all.
            return if display.turns.is_empty() {
                Self::Session
            } else {
                Self::None
            };
        };
        if display
            .turns
            .iter()
            .rev()
            .find(|t| t.id == id)
            .is_some_and(|turn| turn.is_terminal() || turn.is_queued())
        {
            return Self::None;
        }
        Self::Turn {
            id,
            allow_unnamed: visible == Some(id),
        }
    }

    pub(super) fn includes(self, turn: &str) -> bool {
        match self {
            Self::None => false,
            Self::Session => true,
            Self::Turn { id, allow_unnamed } => turn == id || (turn.is_empty() && allow_unnamed),
        }
    }
}

/// A compact surface must never attribute live work to the most recent
/// row by position. Use the same cursor and ambiguity rules as controls.
pub(crate) fn current_turn_id<'a>(
    display: &'a AgentProjection,
    run: Option<&'a str>,
) -> Option<&'a str> {
    match InteractionTurn::current(display, run) {
        InteractionTurn::Turn { id, .. } => Some(id),
        InteractionTurn::Session | InteractionTurn::None => None,
    }
}

/// The ordered requests for a single observation. Keep request objects
/// shared; only legacy requests with an unambiguous missing ID need a copy.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Interactions {
    pub approvals: Vec<Arc<Approval>>,
    pub questions: Vec<Arc<Question>>,
    pub resolving: bool,
}

impl Interactions {
    pub fn from_display(display: &AgentProjection, run: Option<&str>) -> Self {
        if display.approvals.is_empty() && display.questions.is_empty() {
            return Self::default();
        }
        let turn = InteractionTurn::resolve(display, run);
        let approvals = display
            .approvals
            .iter()
            .filter(|a| turn.includes(&a.turn_id))
            .map(|a| {
                let mut request = a.clone();
                if request.turn_id.is_empty()
                    && let InteractionTurn::Turn { id, .. } = turn
                {
                    Arc::make_mut(&mut request).turn_id = id.to_owned();
                }
                request
            })
            .collect();
        let questions = display
            .questions
            .iter()
            .filter(|q| turn.includes(&q.turn_id))
            .map(|q| {
                let mut request = q.clone();
                if request.turn_id.is_empty()
                    && let InteractionTurn::Turn { id, .. } = turn
                {
                    Arc::make_mut(&mut request).turn_id = id.to_owned();
                }
                request
            })
            .collect();
        Self {
            approvals,
            questions,
            resolving: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.approvals.is_empty() && self.questions.is_empty()
    }

    /// A surface with room for one card shows the next unresolved request,
    /// then the first in-flight one. Keep the Server's order in each group.
    pub fn primary_approval(&self) -> Option<&Approval> {
        self.approvals
            .iter()
            .find(|a| !self.approval_pending(a))
            .or_else(|| self.approvals.first())
            .map(Arc::as_ref)
    }

    pub fn primary_question(&self) -> Option<&Question> {
        self.questions
            .iter()
            .find(|q| !self.question_pending(q))
            .or_else(|| self.questions.first())
            .map(Arc::as_ref)
    }

    pub fn approval_pending(&self, approval: &Approval) -> bool {
        self.resolving || reply_in_flight(approval.reply_status.as_deref())
    }

    pub fn question_pending(&self, question: &Question) -> bool {
        self.resolving || reply_in_flight(question.reply_status.as_deref())
    }

    pub fn approval_for(
        &self,
        turn_id: &str,
        request_id: &str,
        decision: &str,
    ) -> Option<&Approval> {
        self.approvals
            .iter()
            .find(|request| {
                !request_id.is_empty()
                    && request.turn_id == turn_id
                    && request.request_id == request_id
                    && !self.approval_pending(request)
                    && offers_decision(request, decision)
            })
            .map(Arc::as_ref)
    }

    pub fn question_for(&self, turn_id: &str, request_id: &str) -> Option<&Question> {
        self.questions
            .iter()
            .find(|request| {
                !request_id.is_empty()
                    && request.turn_id == turn_id
                    && request.request_id == request_id
                    && !self.question_pending(request)
            })
            .map(Arc::as_ref)
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/chat/unit/po_client/application/chat/domain/interactions.rs"]
mod unit_tests;
