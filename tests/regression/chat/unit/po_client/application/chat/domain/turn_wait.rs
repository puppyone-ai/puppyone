//! A quiet turn says what it waits on, and only when nothing else does.
use super::*;
use crate::agent::contract::dto::Activity;
use crate::agent::contract::session_port::{
    AgentDisplayRecovery, AgentDisplayRecoveryCause, AgentDisplayRecoveryPolicy,
    AgentDisplayRecoveryStage, SessionPortError, SessionPortErrorCode, StopRequest,
    StopRequestStatus,
};
use serde_json::json;
use std::sync::Arc;

const SECOND: Duration = Duration::from_secs(1);

fn step(id: &str, kind: &str, label: &str, status: &str, detail_kind: &str) -> Arc<Activity> {
    Arc::new(
        serde_json::from_value(json!({
            "id": id, "turnId": "turn-1", "itemId": id, "kind": kind, "label": label,
            "status": status, "detail": {"kind": detail_kind}, "output": "",
            "createdSequence": 1, "updatedSequence": 1,
        }))
        .expect("a well-formed activity"),
    )
}

/// A session whose turn `turn-1` runs with `steps`.
fn running(steps: Vec<Arc<Activity>>) -> (UnifiedSessionState, AgentControllerState) {
    let session = UnifiedSessionState {
        is_running: true,
        ..UnifiedSessionState::default()
    };
    let mut agent = AgentControllerState::default();
    agent.projection.running_turn_id = Some("turn-1".into());
    agent.projection.activities = steps;
    (session, agent)
}

fn wait_after(
    session: &UnifiedSessionState,
    agent: &AgentControllerState,
    quiet: Duration,
) -> Option<TurnWait> {
    quiet_turn(session, agent, Some(quiet)).wait
}

#[test]
fn a_turn_says_nothing_until_it_has_been_quiet_for_a_while() {
    let (session, agent) = running(Vec::new());
    assert_eq!(wait_after(&session, &agent, Duration::ZERO), None);
    assert_eq!(wait_after(&session, &agent, 29 * SECOND), None);
    assert_eq!(
        wait_after(&session, &agent, 30 * SECOND),
        Some(TurnWait::Model)
    );
    assert_eq!(
        wait_after(&session, &agent, 119 * SECOND),
        Some(TurnWait::Model)
    );
    assert_eq!(
        wait_after(&session, &agent, 120 * SECOND),
        Some(TurnWait::Unresponsive)
    );
    // Nothing seen yet: no clock, nothing said.
    assert_eq!(quiet_turn(&session, &agent, None), QuietTurn::default());
}

/// The chat is drawn again when the answer would change: at 30 s and at
/// 2 min of quiet, then no more.
#[test]
fn the_chat_is_told_when_to_look_again() {
    let (session, agent) = running(Vec::new());
    let at = |quiet| quiet_turn(&session, &agent, Some(quiet)).recheck_in;
    assert_eq!(at(Duration::ZERO), Some(30 * SECOND));
    assert_eq!(at(10 * SECOND), Some(20 * SECOND));
    assert_eq!(at(30 * SECOND), Some(90 * SECOND));
    assert_eq!(at(120 * SECOND), None);
    let idle = UnifiedSessionState::default();
    assert_eq!(
        quiet_turn(&idle, &agent, Some(Duration::ZERO)).recheck_in,
        None
    );
}

#[test]
fn only_visible_reply_text_from_this_turn_retires_the_no_reply_clock() {
    use crate::agent::contract::dto::Part;
    let (session, mut agent) = running(Vec::new());
    for (turn, text, streaming, silent) in [
        ("older", "done", false, false),
        ("turn-1", "  \n", true, false),
        ("turn-1", "started", true, true),
        ("turn-1", "done", false, true),
    ] {
        agent.projection.parts = vec![Arc::new(Part {
            kind: "assistant".into(),
            turn_id: Some(turn.into()),
            text: text.into(),
            streaming,
            ..Default::default()
        })];
        let result = quiet_turn(&session, &agent, Some(121 * SECOND));
        assert_eq!(result.wait, (!silent).then_some(TurnWait::Unresponsive));
        if silent {
            assert_eq!(
                quiet_turn(&session, &agent, Some(SECOND)),
                QuietTurn::default()
            );
        }
    }
}

#[test]
fn a_running_hook_is_named_however_long_it_runs() {
    let (session, agent) = running(vec![
        step("cmd", "command", "cargo test", "completed", "command"),
        step("hook:1", "tool", "Hook · preToolUse", "running", "hook"),
    ]);
    assert_eq!(wait_after(&session, &agent, 10 * SECOND), None);
    for quiet in [30 * SECOND, 600 * SECOND] {
        assert_eq!(
            wait_after(&session, &agent, quiet),
            Some(TurnWait::Hook {
                step: "Hook · preToolUse".into()
            }),
            "{quiet:?}"
        );
    }
}

/// A running command or tool shows its own progress: a long build is not
/// a stuck turn.
#[test]
fn a_running_tool_step_is_never_called_stuck() {
    for kind in ["command", "tool", "file-change"] {
        let (session, agent) = running(vec![step("s", kind, "Build", "running", kind)]);
        assert_eq!(wait_after(&session, &agent, 600 * SECOND), None, "{kind}");
    }
    // A finished step, a step of another turn and a reasoning note do not
    // count as running steps.
    let mut other_turn = (*step("old", "command", "ls", "running", "command")).clone();
    other_turn.turn_id = Some("turn-0".into());
    let (session, agent) = running(vec![
        step("done", "command", "ls", "completed", "command"),
        Arc::new(other_turn),
        step("think", "reasoning", "", "running", "reasoning"),
    ]);
    assert_eq!(
        wait_after(&session, &agent, 30 * SECOND),
        Some(TurnWait::Model)
    );
}

/// A message the machine has not taken yet is only called stuck, never
/// "waiting for the model" (no turn runs yet).
#[test]
fn a_send_the_machine_has_not_taken_is_only_called_stuck() {
    let session = UnifiedSessionState {
        pending_request_id: Some("request-1".into()),
        ..UnifiedSessionState::default()
    };
    let agent = AgentControllerState::default();
    assert_eq!(wait_after(&session, &agent, 60 * SECOND), None);
    assert_eq!(
        wait_after(&session, &agent, 120 * SECOND),
        Some(TurnWait::Unresponsive)
    );
}

/// Puts the session in a state the chat already explains.
type Explain = fn(&mut UnifiedSessionState, &mut AgentControllerState);

#[test]
fn a_turn_that_is_not_live_or_already_explained_says_nothing() {
    let quiet = 600 * SECOND;
    let idle = UnifiedSessionState::default();
    assert_eq!(
        wait_after(&idle, &AgentControllerState::default(), quiet),
        None
    );

    let explained: [(&str, Explain); 11] = [
        ("approval", |s, _| s.is_waiting_approval = true),
        ("question", |s, _| s.is_waiting_question = true),
        ("stopping", |s, _| s.stopping = true),
        ("agent stopping", |_, a| a.stopping = true),
        ("stop request", |_, a| {
            a.stop_request = Some(Arc::new(StopRequest {
                command_id: "stop-1".into(),
                session_id: "session-1".into(),
                instance_id: None,
                turn_id: "turn-1".into(),
                status: StopRequestStatus::Sending,
            }))
        }),
        ("reconnecting", |s, _| s.reconnecting = true),
        ("waking", |s, _| s.wake_state = ComputeWakeState::Waking),
        ("error", |s, _| {
            s.error = Some(SessionPortError::new(
                SessionPortErrorCode::Unavailable,
                "down",
                true,
            ))
        }),
        ("diagnostic", |s, _| s.diagnostic = Some(Default::default())),
        ("agent error", |_, a| a.error = Some(Default::default())),
        ("display recovery", |_, a| {
            a.display_recovery = Some(AgentDisplayRecovery {
                policy: AgentDisplayRecoveryPolicy::Automatic,
                stage: AgentDisplayRecoveryStage::Reconnecting,
                cause: AgentDisplayRecoveryCause::AckTimeout,
                attempt: 1,
                max_attempts: 5,
            })
        }),
    ];
    for (name, explain) in explained {
        let (mut session, mut agent) = running(Vec::new());
        explain(&mut session, &mut agent);
        let quiet = quiet_turn(&session, &agent, Some(quiet));
        assert_eq!(quiet, QuietTurn::default(), "{name}");
    }
}
