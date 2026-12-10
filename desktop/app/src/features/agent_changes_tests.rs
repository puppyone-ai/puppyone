//! `agentChangedFiles.test.ts`: live turns mark their successful edits once
//! they settle, history never does, deletions clear, and the store keeps
//! marks per root until the revision the person opened is viewed.
use super::*;
use crate::agent::contract::dto::{
    Activity, AgentProjection, SessionControl, SessionMetadata, Turn,
};
use core::prelude::v1::test;
use serde_json::json;
use std::sync::Arc;

const ROOT: &str = "/workspace/a";

fn edit(path: &str) -> serde_json::Value {
    json!({
        "id": path, "turnId": "turn-1", "kind": "file-change", "label": "Edit",
        "status": "completed", "sequence": 2, "output": "",
        "detail": { "changes": [{ "path": path, "kind": "update", "additions": 1, "deletions": 1 }] },
    })
}
fn with(mut activity: serde_json::Value, patch: serde_json::Value) -> serde_json::Value {
    for (key, value) in patch.as_object().unwrap() {
        activity[key] = value.clone();
    }
    activity
}
/// One chat's state: `turn-1` running (`active`) or settled as `status`.
fn state(
    active: bool,
    activities: &[serde_json::Value],
    status: &str,
    epoch: &str,
) -> AgentControllerState {
    let turn: Turn = serde_json::from_value(json!({
        "id": "turn-1", "status": if active { "running" } else { status },
        "startedAtSequence": 1,
    }))
    .unwrap();
    let control: SessionControl = serde_json::from_value(json!({
        "sessionEpoch": epoch,
        "execution": { "activeTurnId": if active { Some("turn-1") } else { None } },
        "terminalTurns": if active { vec![] } else { vec!["turn-1"] },
    }))
    .unwrap();
    let mut projection = AgentProjection::default();
    projection.turns = vec![Arc::new(turn)];
    projection.activities = activities
        .iter()
        .map(|a| Arc::new(serde_json::from_value::<Activity>(a.clone()).unwrap()))
        .collect();
    AgentControllerState {
        session: Some(SessionMetadata {
            id: "session-1".into(),
            ..Default::default()
        }),
        control: Some(control),
        projection,
        ..Default::default()
    }
}
fn marked(changes: &[Change]) -> Vec<String> {
    changes
        .iter()
        .flat_map(|change| match change {
            Change::Mark(_, paths) => paths.clone(),
            Change::Forget(..) => vec![],
        })
        .collect()
}

#[test]
fn only_successful_edits_of_a_live_turn_mark_once_it_settles_and_history_never_does() {
    let mut watch = TurnWatch::default();
    // The first snapshot is the session's history.
    assert!(
        watch
            .observe(ROOT, &state(false, &[edit("old.md")], "completed", "e"))
            .is_empty()
    );
    let mut watch = TurnWatch::default();
    let edits = [
        edit("src/new.md"),
        with(
            edit("read.md"),
            json!({ "kind": "tool", "detail": { "tool": "read", "path": "read.md" } }),
        ),
        with(edit("failed.md"), json!({ "status": "failed" })),
        with(
            edit("noop.md"),
            json!({ "detail": { "changes": [{ "path": "noop.md", "additions": 0, "deletions": 0 }] } }),
        ),
        edit("../escape.md"),
        edit("/workspace/b/outside.md"),
        edit("/workspace/a/abs.md"),
    ];
    assert!(
        watch
            .observe(ROOT, &state(true, &edits, "", "e"))
            .is_empty()
    );
    let settled = watch.observe(ROOT, &state(false, &edits, "completed", "e"));
    assert_eq!(marked(&settled), ["abs.md", "src/new.md"]);
    // A settled turn marks once.
    assert!(
        watch
            .observe(ROOT, &state(false, &edits, "completed", "e"))
            .is_empty()
    );
}

#[test]
fn a_failed_turn_keeps_its_edits_and_a_coalesced_frame_counts() {
    let mut watch = TurnWatch::default();
    watch.observe(ROOT, &state(true, &[], "", "e"));
    let failed = watch.observe(ROOT, &state(false, &[edit("changed.md")], "failed", "e"));
    assert_eq!(marked(&failed), ["changed.md"]);
    // A whole short turn in one frame after the first snapshot.
    let mut watch = TurnWatch::default();
    let mut idle = state(false, &[], "completed", "e");
    idle.projection.turns.clear();
    if let Some(control) = idle.control.as_mut() {
        control.terminal_turns.clear();
    }
    watch.observe(ROOT, &idle);
    let quick = [
        with(
            edit("write.md"),
            json!({ "detail": { "path": "write.md", "changes": [] } }),
        ),
        with(
            edit("empty.md"),
            json!({ "detail": { "changes": [{ "path": "empty.md", "kind": "add", "additions": 0, "deletions": 0 }] } }),
        ),
    ];
    let coalesced = watch.observe(ROOT, &state(false, &quick, "completed", "e"));
    assert_eq!(marked(&coalesced), ["empty.md", "write.md"]);
    // Another epoch is another history.
    assert!(
        watch
            .observe(ROOT, &state(false, &quick, "completed", "f"))
            .is_empty()
    );
}

#[test]
fn a_deleted_file_is_forgotten_rather_than_marked() {
    let mut watch = TurnWatch::default();
    let write = edit("src/temp.md");
    let remove = with(
        edit("remove"),
        json!({ "sequence": 3, "detail": { "changes": [{ "path": "src/temp.md", "kind": "delete" }] } }),
    );
    watch.observe(ROOT, &state(true, std::slice::from_ref(&write), "", "e"));
    let settled = watch.observe(ROOT, &state(false, &[write, remove], "completed", "e"));
    assert_eq!(
        settled,
        [
            Change::Forget(ROOT.into(), "src/temp.md".into()),
            Change::Mark(ROOT.into(), vec![]),
        ]
    );
}

#[gpui::test]
fn marks_stay_per_root_until_the_opened_revision_is_viewed(cx: &mut TestAppContext) {
    let store = cx.new(|cx| AgentChangedFiles::new(false, cx));
    let (root, other) = (Path::new(ROOT), Path::new("/workspace/b"));
    let file = Path::new("nested/file.md");
    store.update(cx, |s, cx| {
        s.mark(ROOT, &["nested/file.md".into()], cx);
        assert!(s.has(root, file, false));
        assert!(s.has(root, Path::new("nested"), true));
        assert!(s.has(root, Path::new(""), true));
        assert!(!s.has(root, Path::new("nest"), true));
        assert!(!s.has(other, file, false));
        // Opened at one revision; the Agent changes it again before it shows.
        s.request_review(root, file);
        s.mark(ROOT, &["nested/file.md".into()], cx);
        s.viewed(root, file, cx);
        assert!(s.has(root, file, false), "a later change stays marked");
        // Opened again: it shows what it has now.
        s.request_review(root, file);
        s.viewed(root, file, cx);
        assert!(!s.has(root, Path::new("nested"), true));
    });
}

#[gpui::test]
fn deletions_moves_and_the_cap_keep_folder_marks_honest(cx: &mut TestAppContext) {
    let store = cx.new(|cx| AgentChangedFiles::new(false, cx));
    let root = Path::new(ROOT);
    store.update(cx, |s, cx| {
        s.mark(ROOT, &["a/one.md".into(), "a/b/two.md".into()], cx);
        s.moved(ROOT, Path::new("a/b"), Path::new("c"), cx);
        assert!(s.has(root, Path::new("c/two.md"), false));
        assert!(!s.has(root, Path::new("a/b"), true));
        s.forget(ROOT, Path::new("a"), cx);
        assert!(!s.has(root, Path::new("a"), true));
        let many: Vec<String> = (0..MAX_PATHS + 10).map(|i| format!("f{i}.md")).collect();
        s.mark(ROOT, &many, cx);
        assert!(
            !s.has(root, Path::new("c/two.md"), false),
            "the oldest gives way"
        );
        assert!(!s.has(root, Path::new("f9.md"), false));
        assert!(s.has(root, Path::new("f10.md"), false));
    });
}
