use super::*;
use core::prelude::v1::test;
fn found() -> Values {
    vec![("codex", Presence::Present)]
}
#[test]
fn a_new_generation_immediately_retires_old_recommendations_and_coalesces_only_the_latest_scan() {
    let mut session = Session::default();
    let initial = session.discover(1).unwrap();
    assert!(session.discover(1).is_none());
    assert!(session.discover(2).is_none());
    assert!(session.discover(3).is_none());
    let next = session.complete(&initial, found()).unwrap();
    assert_eq!(next.installation_generation, 3);
    assert!(!session.is_current(initial.revision));
    assert!(session.current().is_none());
    assert!(session.complete(&next, found()).is_none());
    assert!(session.is_current(next.revision));
    for generation in [3, 1, 2] {
        assert!(session.discover(generation).is_none());
    }
    let refresh = session.discover(4).unwrap();
    assert!(!session.is_current(next.revision));
    session.complete(&refresh, vec![("codex", Presence::NotFound)]);
    assert!(!session.is_current(next.revision));
}
#[test]
fn unknown_is_cached_without_time_or_view_expiration_until_explicit_discovery() {
    let mut session = Session::default();
    let scan = session.discover(1).unwrap();
    let unknown = vec![("codex", Presence::Unknown), ("cursor", Presence::Unknown)];
    session.complete(&scan, unknown.clone());
    for _ in 0..100 {
        session.cancel();
        assert!(session.discover(1).is_none());
        assert_eq!(session.current().unwrap().1, &unknown);
    }
    let scan = session.discover(2).unwrap();
    session.complete(&scan, found());
    assert_eq!(session.current().unwrap().1, &found());
}
#[test]
fn release_preserves_completed_evidence_and_rejects_late_cancelled_results_and_queued_work() {
    let mut session = Session::default();
    let initial = session.discover(1).unwrap();
    session.complete(&initial, found());
    let refresh = session.discover(2).unwrap();
    assert!(session.discover(3).is_none());
    session.cancel();
    assert!(refresh.cancel.load(Ordering::Relaxed));
    assert!(
        session
            .complete(&refresh, vec![("codex", Presence::NotFound)])
            .is_none()
    );
    assert!(session.discover(1).is_none());
    assert!(session.is_current(initial.revision));
    assert_eq!(session.current().unwrap().1, &found());
    let next = session.discover(3).unwrap();
    assert!(session.complete(&refresh, vec![]).is_none());
    assert!(
        session.current().is_none(),
        "retired completion cannot finish new work"
    );
    session.complete(&next, found());
    assert!(session.is_current(next.revision));
}
#[test]
fn disposal_cancels_active_and_queued_work_and_permanently_revokes_cached_revisions() {
    let mut session = Session::default();
    assert!(session.discover(0).is_none());
    let scan = session.discover(1).unwrap();
    session.discover(2);
    session.dispose();
    assert!(scan.cancel.load(Ordering::Relaxed));
    assert!(session.complete(&scan, found()).is_none());
    assert!(session.discover(3).is_none());
    assert!(session.current().is_none());
    assert!(!session.is_current(scan.revision));
}
