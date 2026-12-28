//! Resolve one session observation before deriving badges, controls or waits.
//! A status-only port can lead the display during admission. A named Server
//! outcome, unlike a coarse idle hint, can retire a stale matching cursor.
use crate::agent::contract::dto::AgentProjection;
use crate::agent::contract::session_port::SessionStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionActivity<'a> {
    pub running: bool,
    pub run_id: Option<&'a str>,
    pub approval: bool,
    pub question: bool,
}

impl<'a> SessionActivity<'a> {
    pub fn resolve(status: &'a SessionStatus, display: &'a AgentProjection) -> Self {
        let displayed = display.running_turn();
        let (running, run_id) = match &status.observed_run {
            Some(head) if head.state.is_active() => (true, Some(head.id.as_str())),
            Some(head) if displayed.is_none() || displayed == Some(head.id.as_str()) => {
                (false, None)
            }
            // An older turn's receipt cannot close a different turn.
            _ if displayed.is_some() => (true, displayed),
            _ => (status.running, None),
        };
        let same_turn = |id: &str| {
            run_id.is_none_or(|active| id == active || (id.is_empty() && displayed == run_id))
        };
        let retiring = status.observed_run.is_some() && !running;
        Self {
            running,
            run_id,
            approval: !retiring
                && (status.waiting_approval
                    || display.approvals.iter().any(|a| same_turn(&a.turn_id))),
            question: !retiring
                && (status.waiting_question
                    || display.questions.iter().any(|q| same_turn(&q.turn_id))),
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/chat/unit/po_client/application/chat/domain/session_activity.rs"]
mod unit_tests;
