//! Information for a compact session surface. All fields refer to one
//! snapshot_with_display() frame, including replies and outgoing messages.
use super::UnifiedSessionState;
use crate::agent::contract::dto::AgentProjection;
use crate::application::chat::domain::interactions::{Interactions, current_turn_id};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionProgress {
    Idle,
    Working,
    Queued,
    Approval,
    Question,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Sending,
    Refused,
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct Outgoing<'a> {
    // A legacy status can supply text but no identity. Never match it by text.
    pub request_id: Option<&'a str>,
    pub prompt: &'a str,
    pub delivery: Delivery,
    pub retry_id: Option<&'a str>,
}

/// A row for the progress surface. The outgoing row has a separate
/// namespace until the Server acknowledges the submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityRow<'a> {
    Turn(&'a str),
    Outgoing,
}

pub struct SessionPresentation<'a> {
    pub activity: Option<ActivityRow<'a>>,
    pub running_turn_id: Option<&'a str>,
    pub interactions: Interactions,
    pub progress: SessionProgress,
    pub outgoing: Option<Outgoing<'a>>,
    pub read_only: bool,
}

impl UnifiedSessionState {
    pub fn presentation<'a>(&'a self, display: &'a AgentProjection) -> SessionPresentation<'a> {
        let interactions = self.interactions(display);
        let current = if self.running() || !interactions.is_empty() {
            current_turn_id(display, self.active_run_id.as_deref())
        } else {
            None
        };
        let running_turn_id = current.filter(|_| self.running());
        let outgoing = self.outgoing();
        let sending = outgoing.is_some_and(|item| item.delivery == Delivery::Sending);
        let progress = if !interactions.approvals.is_empty() {
            SessionProgress::Approval
        } else if !interactions.questions.is_empty() {
            SessionProgress::Question
        } else if self.submitting || sending {
            SessionProgress::Working
        } else if !self.running() {
            SessionProgress::Idle
        } else if running_turn_id.is_none() && display.turns.iter().any(|t| t.is_queued()) {
            SessionProgress::Queued
        } else {
            SessionProgress::Working
        };
        let activity = match progress {
            SessionProgress::Approval | SessionProgress::Question => current.map(ActivityRow::Turn),
            SessionProgress::Working => running_turn_id
                .map(ActivityRow::Turn)
                .or(sending.then_some(ActivityRow::Outgoing)),
            SessionProgress::Queued => display
                .turns
                .iter()
                .rev()
                .find(|t| t.is_queued())
                .map(|t| ActivityRow::Turn(&t.id)),
            SessionProgress::Idle if outgoing.is_some() => Some(ActivityRow::Outgoing),
            SessionProgress::Idle => display.turns.last().map(|t| ActivityRow::Turn(&t.id)),
        };
        SessionPresentation {
            activity,
            running_turn_id,
            interactions,
            progress,
            outgoing,
            read_only: self.is_read_only(),
        }
    }

    fn outgoing(&self) -> Option<Outgoing<'_>> {
        if let Some(failed) = &self.failed_submission {
            return Some(Outgoing {
                request_id: Some(&failed.id),
                prompt: &failed.prompt,
                delivery: failed.delivery,
                retry_id: self.retry_parts(&failed.id).map(|_| failed.id.as_str()),
            });
        }
        let prompt = self
            .pending_prompt
            .as_deref()
            .filter(|p| !p.trim().is_empty())?;
        Some(Outgoing {
            request_id: self
                .pending_request_id
                .as_deref()
                .filter(|id| !id.is_empty()),
            prompt,
            delivery: Delivery::Sending,
            retry_id: None,
        })
    }
}
