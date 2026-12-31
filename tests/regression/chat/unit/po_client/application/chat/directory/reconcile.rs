use super::*;
use DirectoryStatus::*;

fn anchor(local: &str, session: Option<&str>) -> SessionAnchor {
    SessionAnchor {
        local_id: local.into(),
        session_id: session.map(String::from),
        admission: "now".into(),
        open: false,
        has_draft: false,
    }
}

#[test]
fn arbitrary_ids_do_not_encode_whether_a_session_exists() {
    let mut open = anchor("new-local", Some("new-server"));
    open.open = true;
    let previous = [
        anchor("row", Some("new-server")),
        anchor("new-server", None),
        open,
    ];
    let page = ["new-server".into(), "new-server".into(), "row".into()];
    let plan = reconcile("now", &previous, &page, Complete);
    assert_eq!(plan.len(), 3);
    assert_eq!(plan[0].local_id, "new-server");
    assert_eq!(plan[0].index, None);
    assert_eq!(plan[1].local_id, "new-local");
    assert_eq!(plan[1].index, Some(0));
    assert!(plan[1].open);
    assert_ne!(plan[2].local_id, "row");
    assert_eq!(plan[2].index, Some(2));
}

#[test]
fn deletion_requires_a_complete_valid_page_and_no_local_work() {
    let mut open = anchor("active", Some("a"));
    open.open = true;
    let mut editing = anchor("typing", Some("b"));
    editing.has_draft = true;
    let rows = [
        anchor("draft", None),
        open,
        editing,
        anchor("closed", Some("c")),
        anchor("invalid", Some(" ")),
    ];
    assert_eq!(reconcile("now", &rows, &[], Partial).len(), 4);
    assert_eq!(reconcile("now", &rows, &["  ".into()], Complete).len(), 4);
    let denied = reconcile("now", &rows, &["a".into()], Denied);
    assert_eq!(denied.len(), 1);
    assert_eq!(denied[0].local_id, "draft");
    let plan = reconcile("now", &rows, &[], Complete);
    let ids = plan
        .iter()
        .map(|row| row.local_id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["draft", "active", "typing"]);
}

#[test]
fn matching_session_ids_never_cross_admissions_even_after_a_partial_refresh() {
    let mut old = anchor("old", Some("same"));
    old.open = true;
    let page = ["same".to_owned()];
    let first = reconcile("now", &[old.clone()], &page, Complete);
    assert_eq!(first[0].local_id, "old");
    let next = reconcile(
        "readmitted",
        &[old.clone(), anchor("draft", None)],
        &page,
        Partial,
    );
    assert_eq!(next.len(), 1);
    assert_ne!(next[0].local_id, "old");
    assert!(!next[0].open);
    assert!(reconcile("", &[old], &page, Partial).is_empty());
}
