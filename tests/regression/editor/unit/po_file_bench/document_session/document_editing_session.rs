use super::*;
use crate::workspace::ErrorKind;

#[test]
fn a_failed_write_can_be_retried_but_a_held_conflict_cannot() {
    let mut session = DocumentEditingSession::new("a".into(), "old", 0);
    session.enqueue(Snapshot::new(1, "new"));
    let commit = session.next_commit().unwrap();
    assert!(!session.retry(), "nothing failed while writing");
    session.complete(
        commit.sequence,
        Err(SessionError::new(ErrorKind::Io, "disk full")),
    );
    assert!(!session.needs_snapshot);
    assert!(session.retry());
    assert!(session.needs_snapshot && session.error.is_none());

    let mut cloud = DocumentEditingSession::new("b".into(), "old", 0);
    cloud.cloud = true;
    cloud.local_edit(1, true);
    cloud.observe("remote");
    assert!(cloud.conflicted());
    assert!(
        cloud.error.is_none(),
        "conflict is typed state, not error string"
    );
    assert!(!cloud.retry());
}
