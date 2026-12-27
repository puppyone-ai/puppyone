use super::*;
use core::prelude::v1::test;
use serde_json::json;

const SNAP: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
fn id(n: u8) -> String {
    format!("{n:02x}").repeat(20)
}
fn page(commits: Value, first: bool, cursor: Option<&str>) -> Value {
    json!({"code": 0, "data": {
        "project_id": "p1",
        "commits": commits,
        "head_commit_id": id(1),
        "refs": if first { json!([
            {"ref_name": "refs/heads/main", "ref_type": "branch", "commit_id": id(1)},
            {"ref_name": "refs/tags/v1", "ref_type": "tag", "commit_id": id(2)},
            {"ref_name": "refs/heads/old", "ref_type": "branch", "commit_id": id(9)}
        ]) } else { json!([]) },
        "refs_included": first,
        "snapshot_id": SNAP,
        "next_cursor": cursor,
        "has_more": cursor.is_some(),
        "total": 3,
        "graph_health": "complete",
        "unreadable_commit_ids": []
    }})
}
fn commit(n: u8, parents: &[u8]) -> Value {
    json!({"commit_id": id(n), "parent_ids": parents.iter().map(|p| id(*p)).collect::<Vec<_>>(),
               "who": "agent", "message": format!("c{n}"), "changes_loaded": false,
               "created_at": "2026-10-28T10:00:00Z"})
}

#[test]
fn requests_read_eighty_summaries_per_page_and_detail_separately() {
    let first = page_request("p1", None).unwrap();
    assert_eq!(first.path, "/content/p1/commits");
    assert_eq!(
        first.query,
        [
            ("limit".to_owned(), "80".to_owned()),
            ("order".to_owned(), "topo".to_owned()),
            ("summary".to_owned(), "true".to_owned()),
        ]
    );
    let next = page_request("p1", Some("c2")).unwrap();
    assert!(next.query.contains(&("cursor".to_owned(), "c2".to_owned())));
    let detail = detail_request("p1", &id(1)).unwrap();
    assert_eq!(detail.path, "/content/p1/commit-detail");
    assert!(page_request("../x", None).is_none());
    assert!(page_request("a/b", None).is_none());
}

#[test]
fn pages_follow_the_topology_contract() {
    let raw = page(json!([commit(1, &[2]), commit(2, &[3])]), true, Some("n"));
    let history = parse_page(&raw, "p1", false).unwrap();
    assert_eq!(history.commits.len(), 2);
    assert!(history.more());
    assert!(!history.commits[0].changes_loaded);
    // Another Project, refs on a continuation page, a first page without
    // refs, cursor disagreement, missing ancestry: refused.
    assert_eq!(parse_page(&raw, "p2", false), Err(Invalid::Project));
    assert_eq!(parse_page(&raw, "p1", true), Err(Invalid::Refs));
    let bare = page(json!([commit(3, &[])]), false, None);
    assert_eq!(parse_page(&bare, "p1", false), Err(Invalid::Refs));
    assert!(parse_page(&bare, "p1", true).is_ok());
    let mut mismatch = raw.clone();
    mismatch["data"]["next_cursor"] = Value::Null;
    assert_eq!(parse_page(&mismatch, "p1", false), Err(Invalid::Pagination));
    let mut flat = raw.clone();
    flat["data"]["commits"][0]
        .as_object_mut()
        .unwrap()
        .remove("parent_ids");
    assert_eq!(parse_page(&flat, "p1", false), Err(Invalid::Topology));
    let mut snapshot = raw.clone();
    snapshot["data"]["snapshot_id"] = json!("legacy|x");
    assert_eq!(parse_page(&snapshot, "p1", false), Err(Invalid::Snapshot));
    let mut duplicate = raw.clone();
    duplicate["data"]["commits"] = json!([commit(1, &[]), commit(1, &[])]);
    assert_eq!(parse_page(&duplicate, "p1", false), Err(Invalid::Duplicate));
    let mut health = raw;
    health["data"]["graph_health"] = json!("unknown");
    assert_eq!(parse_page(&health, "p1", false), Err(Invalid::Envelope));
}

#[test]
fn degraded_graphs_warn_with_the_unreadable_count() {
    let mut raw = page(json!([commit(1, &[])]), true, None);
    assert_eq!(parse_page(&raw, "p1", false).unwrap().warning(), None);
    raw["data"]["unreadable_commit_ids"] = json!([id(5), id(5)]);
    let history = parse_page(&raw, "p1", false).unwrap();
    assert_eq!(history.warning(), Some(1));
    raw["data"]["unreadable_commit_ids"] = json!([]);
    raw["data"]["graph_health"] = json!("degraded");
    assert_eq!(parse_page(&raw, "p1", false).unwrap().warning(), Some(0));
}

#[test]
fn pages_merge_within_one_snapshot_and_restart_otherwise() {
    let first = parse_page(
        &page(json!([commit(1, &[2]), commit(2, &[3])]), true, Some("n")),
        "p1",
        false,
    )
    .unwrap();
    let next = parse_page(
        &page(json!([commit(2, &[3]), commit(3, &[])]), false, None),
        "p1",
        true,
    )
    .unwrap();
    let merged = merge(&first, next.clone()).unwrap();
    assert_eq!(
        merged
            .commits
            .iter()
            .map(|c| c.id.clone())
            .collect::<Vec<_>>(),
        [id(1), id(2), id(3)]
    );
    assert!(!merged.more());
    assert_eq!(merged.refs, first.refs);
    // A different snapshot, changed ancestry, or a stalled page restarts.
    let mut other = next.clone();
    other.snapshot = "b".repeat(64);
    assert_eq!(merge(&first, other), Err(SnapshotChanged));
    let mut rewritten = next.clone();
    rewritten.commits[0].parents = vec![id(7)];
    assert_eq!(merge(&first, rewritten), Err(SnapshotChanged));
    let mut stalled = next;
    stalled.commits = vec![first.commits[1].clone()];
    stalled.has_more = true;
    stalled.next_cursor = Some("again".into());
    assert_eq!(merge(&first, stalled), Err(SnapshotChanged));
}

#[test]
fn detail_reads_must_match_the_requested_commit() {
    let raw = json!({"data": {"commit_id": id(1), "parent_ids": [], "changes_loaded": true,
            "changes": [{"path": "a.md", "action": "add"}, {"path": "b.md", "op": "deleted"},
                        {"path": "c.md", "action": "update"}]}});
    let detail = parse_detail(&raw, &id(1)).unwrap();
    assert_eq!(
        detail.changes.iter().map(|c| c.kind).collect::<Vec<_>>(),
        [ChangeKind::Added, ChangeKind::Deleted, ChangeKind::Modified]
    );
    assert_eq!(parse_detail(&raw, &id(2)), Err(Invalid::Detail));
    let mut summary = raw.clone();
    summary["data"]["changes_loaded"] = json!(false);
    assert_eq!(parse_detail(&summary, &id(1)), Err(Invalid::Detail));
    let mut pathless = raw;
    pathless["data"]["changes"] = json!([{"path": ""}]);
    assert_eq!(parse_detail(&pathless, &id(1)), Err(Invalid::Change));
}

#[test]
fn labels_mark_refs_and_the_head() {
    let history = parse_page(
        &page(json!([commit(1, &[2]), commit(2, &[])]), true, None),
        "p1",
        false,
    )
    .unwrap();
    let labels = labels(&history);
    assert_eq!(
        labels[&id(1)],
        [Label {
            name: "main".into(),
            kind: LabelKind::Cloud,
            current: true
        }]
    );
    assert_eq!(labels[&id(2)][0].kind, LabelKind::Tag);
    // `old` points outside the loaded pages.
    assert!(!labels.contains_key(&id(9)));
    // Without a current `main`, the head gets `HEAD`.
    let mut detached = history;
    detached.refs.retain(|r| r.kind == RefKind::Tag);
    assert_eq!(super::labels(&detached)[&id(1)][0].name, "HEAD");
}
