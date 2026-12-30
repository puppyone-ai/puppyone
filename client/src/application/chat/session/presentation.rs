//! Information for a compact session surface. All fields refer to one
//! snapshot_with_display() frame, including replies and outgoing messages.
use super::UnifiedSessionState;
use crate::agent::contract::dto::{AgentProjection, Turn};
use crate::application::chat::domain::interactions::Interactions;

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

pub struct SessionPresentation<'a> {
    pub interactions: Interactions,
    pub progress: SessionProgress,
    pub outgoing: Option<Outgoing<'a>>,
    pub read_only: bool,
}

impl UnifiedSessionState {
    pub fn turn_running(&self, turn: &Turn) -> bool {
        self.running()
            && !turn.is_terminal()
            && !turn.is_queued()
            && self
                .active_run_id
                .as_deref()
                .map_or(turn.status == "running", |id| id == turn.id)
    }

    pub fn presentation(&self, display: &AgentProjection) -> SessionPresentation<'_> {
        let interactions = self.interactions(display);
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
        } else if display.turns.iter().any(|t| t.is_queued())
            && !display.turns.iter().any(|t| self.turn_running(t))
        {
            SessionProgress::Queued
        } else {
            SessionProgress::Working
        };
        SessionPresentation {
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
