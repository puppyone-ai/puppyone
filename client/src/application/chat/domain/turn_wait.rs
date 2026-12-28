//! What a turn that has gone quiet is waiting on.
//!
//! A turn shows progress as its display changes: text, reasoning, a step.
//! When nothing changes for a while the chat says why, in one quiet line:
//! a hook from the Agent's own settings is still running, or the model has
//! not answered yet, or nothing has come for so long that the turn may be
//! stuck. A turn that waits on the person, is being stopped, or already
//! shows its own state (an error, reconnecting, a waking computer, a
//! running tool step) says nothing more.
use super::turn_feedback::{TurnFeedback, turn_feedback};
use crate::agent::contract::dto::{ActivityFields, AgentProjection};
use crate::agent::contract::session_port::{AgentControllerState, ComputeWakeState};
use crate::application::chat::session::UnifiedSessionState;
use std::time::Duration;

/// Quiet this long, a live turn says what it waits on.
pub const WAIT_NOTICE_AFTER: Duration = Duration::from_secs(30);
/// Quiet this long with nothing running, a turn may be stuck.
pub const UNRESPONSIVE_AFTER: Duration = Duration::from_secs(120);

/// What a quiet turn waits on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnWait {
    /// A hook from the Agent's own settings is still running; `step` is the
    /// step's label (`Hook · preToolUse`).
    Hook { step: String },
    /// The model has not answered yet.
    Model,
    /// Nothing came for [`UNRESPONSIVE_AFTER`] and nothing is running.
    Unresponsive,
}

/// The chat's answer for one moment: what to say, and how long until the
/// answer could change without anything new arriving.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuietTurn {
    pub wait: Option<TurnWait>,
    pub recheck_in: Option<Duration>,
}

/// What the turn of `session` waits on after `quiet_for` without anything
/// new (`None`: the client has not seen the session change yet).
pub fn quiet_turn(
    session: &UnifiedSessionState,
    agent: &AgentControllerState,
    quiet_for: Option<Duration>,
) -> QuietTurn {
    let Some(quiet_for) = quiet_for else {
        return QuietTurn::default();
    };
    let running = session.is_running;
    let sending = session.pending_request_id.is_some() || session.submitting;
    if !(running || sending) || shows_its_own_state(session, agent) {
        return QuietTurn::default();
    }
    let display = &agent.projection;
    // No reply is a pre-output diagnosis, not a deadline on the Server's
    // terminal acknowledgement. A later tool starts its own wait phase.
    match turn_feedback(display) {
        TurnFeedback::Streaming(_)
        | TurnFeedback::Answered
        | TurnFeedback::Waiting
        | TurnFeedback::Attention => return QuietTurn::default(),
        // Status can report a newly admitted turn before its display exists.
        TurnFeedback::Idle if !sending && !display.is_empty_transcript() => {
            return QuietTurn::default();
        }
        _ => {}
    }
    let step = running.then(|| running_step(display)).flatten();
    let wait = match step {
        Some(RunningStep::Hook(step)) if quiet_for >= WAIT_NOTICE_AFTER => {
            Some(TurnWait::Hook { step })
        }
        // A running tool step shows its own progress, however long it runs.
        Some(_) => None,
        None if quiet_for >= UNRESPONSIVE_AFTER => Some(TurnWait::Unresponsive),
        None if running && quiet_for >= WAIT_NOTICE_AFTER => Some(TurnWait::Model),
        None => None,
    };
    let recheck_in = [WAIT_NOTICE_AFTER, UNRESPONSIVE_AFTER]
        .into_iter()
        .find(|threshold| *threshold > quiet_for)
        .map(|threshold| threshold - quiet_for);
    QuietTurn { wait, recheck_in }
}

/// The person is asked something, a stop is under way, or the chat already
/// shows why the turn is not moving.
fn shows_its_own_state(session: &UnifiedSessionState, agent: &AgentControllerState) -> bool {
    session.is_waiting_approval
        || session.is_waiting_question
        || session.stopping
        || agent.stopping
        || agent.stop_request.is_some()
        || session.reconnecting
        || session.wake_state != ComputeWakeState::Live
        || session.error.is_some()
        || session.diagnostic.is_some()
        || agent.error.is_some()
        || agent.display_recovery.is_some()
}

enum RunningStep {
    Hook(String),
    Tool,
}

/// The step of the running turn that is still running, a hook first.
fn running_step(display: &AgentProjection) -> Option<RunningStep> {
    let turn = display.running_turn()?;
    let mut found = None;
    for activity in display
        .activities
        .iter()
        .filter(|a| a.turn_id.as_deref() == Some(turn))
        .filter(|a| matches!(a.kind(), "tool" | "command" | "file-change"))
        .filter(|a| {
            matches!(
                a.status.as_str(),
                "queued" | "running" | "pending" | "in-progress"
            )
        })
    {
        if activity.detail().text("kind") == Some("hook") {
            return Some(RunningStep::Hook(activity.label().to_owned()));
        }
        found = Some(RunningStep::Tool);
    }
    found
}

#[cfg(test)]
#[path = "../../../../../tests/regression/chat/unit/po_client/application/chat/domain/turn_wait.rs"]
mod unit_tests;
