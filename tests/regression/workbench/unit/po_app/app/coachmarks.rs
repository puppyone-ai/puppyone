use super::*;
use core::prelude::v1::test;
fn inputs<'a>(local: Option<usize>, progress: Progress) -> Inputs<'a> {
    Inputs {
        changes_open: false,
        local,
        scope: Some("/p"),
        always: false,
        progress,
    }
}
#[test]
fn agent_onboarding_coachmark_is_retired_and_changes_introduces_once() {
    let mut c = Coachmarks::default();
    let none = Progress::default();
    // Entering a project never pops up an Agent onboarding reminder.
    assert_eq!(c.observe(&inputs(Some(0), none)), None);
    assert_eq!(c.active, None);
    // The first local change introduces Changes directly.
    c.observe(&inputs(Some(2), none));
    assert_eq!(c.active, Some(Coachmark::Changes));
    // Opening Changes acknowledges it.
    let opened = Inputs {
        changes_open: true,
        ..inputs(Some(2), none)
    };
    let stored = c.observe(&opened).unwrap();
    assert!(stored.changes);
    assert_eq!(c.active, None);
    // Acknowledged introductions never return.
    c.observe(&inputs(Some(0), stored));
    c.observe(&inputs(Some(3), stored));
    assert_eq!(c.active, None);
}
/// `waits for a real zero-to-dirty transition before offering Changes`,
/// `does not treat switching to an already-dirty workspace as a new
/// edit`.
#[test]
fn changes_wait_for_a_first_edit_in_a_clean_workspace() {
    let mut c = Coachmarks::default();
    let none = Progress::default();
    let at = |scope: &'static str, local| Inputs {
        scope: Some(scope),
        ..inputs(local, none)
    };
    // Already dirty when first seen, and still dirty: no edit happened.
    c.observe(&at("/p", Some(3)));
    c.observe(&at("/p", Some(4)));
    assert_eq!(c.active, None);
    // Switching to another workspace that is already dirty is no edit.
    c.observe(&at("/q", Some(2)));
    assert_eq!(c.active, None);
    // Not known yet, then dirty: still no clean start.
    c.observe(&at("/r", None));
    c.observe(&at("/r", Some(1)));
    assert_eq!(c.active, None);
    // Clean, then the first edit.
    c.observe(&at("/r", Some(0)));
    c.observe(&at("/r", Some(1)));
    assert_eq!(c.active, Some(Coachmark::Changes));
}
#[test]
fn experiment_repeats_changes_coachmark_without_reintroducing_agent() {
    let mut c = Coachmarks::default();
    let seen = Progress {
        agent: true,
        changes: true,
    };
    let always = |local| Inputs {
        always: true,
        ..inputs(local, seen)
    };
    c.observe(&always(Some(0)));
    assert_eq!(c.active, None);
    c.observe(&always(Some(1)));
    assert_eq!(c.active, Some(Coachmark::Changes));
    let mut progress = seen;
    assert!(!c.acknowledge(Coachmark::Changes, true, &mut progress));
    assert_eq!(c.active, None);
}
