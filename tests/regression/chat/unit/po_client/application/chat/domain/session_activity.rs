use super::*;
use crate::agent::contract::session_port::{DurableRunState, ObservedRun};

fn status(id: &str, state: DurableRunState) -> SessionStatus {
    SessionStatus {
        running: state.is_active(),
        observed_run: Some(ObservedRun {
            id: id.into(),
            state,
            display_revision: 3,
        }),
        ..Default::default()
    }
}

#[test]
fn a_terminal_receipt_only_retires_its_own_turn() {
    let mut display = AgentProjection::default();
    display.running_turn_id = Some("current".into());
    for state in [
        DurableRunState::Succeeded,
        DurableRunState::Stopped,
        DurableRunState::Failed,
        DurableRunState::Conflict,
        DurableRunState::OutcomeUnknown,
    ] {
        assert!(!SessionActivity::resolve(&status("current", state), &display).running);
        assert_eq!(
            SessionActivity::resolve(&status("previous", state), &display).run_id,
            Some("current")
        );
    }
    assert!(SessionActivity::resolve(&SessionStatus::default(), &display).running);
}

#[test]
fn a_new_admission_precedes_its_display_and_cannot_inherit_old_controls() {
    let mut display = AgentProjection::default();
    display.running_turn_id = Some("old".into());
    display.questions.push(Default::default());
    let status = status("new", DurableRunState::Running);
    let facts = SessionActivity::resolve(&status, &display);
    assert_eq!(facts.run_id, Some("new"));
    assert!(facts.running && !facts.question && !facts.approval);
}

#[test]
fn replies_wait_for_a_definite_outcome_before_the_user_can_try_again() {
    use crate::application::chat::domain::view_model::reply_in_flight;
    for status in ["queued", "dispatching", "accepted", "outcome-unknown"] {
        assert!(reply_in_flight(Some(status)), "{status}");
    }
    for status in [None, Some("rejected"), Some("cancelled")] {
        assert!(!reply_in_flight(status), "{status:?}");
    }
}
