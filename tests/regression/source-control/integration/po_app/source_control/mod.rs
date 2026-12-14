#[path = "diff_tests.rs"]
mod diff_tests;
#[path = "refresh_tests.rs"]
mod refresh_tests;
use super::*;
use core::prelude::v1::test;
/// `sourceControlWorkflow.test.ts`: the single-branch collaboration policy.
#[test]
fn one_primary_action_follows_the_collaboration_policy() {
    let c = SlotCandidates::default;
    let cases = [
        (c(), None),
        (
            SlotCandidates {
                stage_and_commit: true,
                ..c()
            },
            Some(PrimarySlot::StageAndCommit),
        ),
        (
            SlotCandidates {
                staged: true,
                ..c()
            },
            Some(PrimarySlot::Staged),
        ),
        (
            SlotCandidates {
                committed: true,
                ..c()
            },
            Some(PrimarySlot::Committed),
        ),
        (
            SlotCandidates {
                committed: true,
                staged: true,
                ..c()
            },
            Some(PrimarySlot::Staged),
        ),
        (
            SlotCandidates {
                sync: true,
                stage_and_commit: true,
                ..c()
            },
            Some(PrimarySlot::Sync),
        ),
        (
            SlotCandidates {
                sync: true,
                staged: true,
                ..c()
            },
            Some(PrimarySlot::Sync),
        ),
        (
            SlotCandidates {
                sync: true,
                committed: true,
                ..c()
            },
            Some(PrimarySlot::Sync),
        ),
        (
            SlotCandidates {
                operation: true,
                sync: true,
                staged: true,
                ..c()
            },
            Some(PrimarySlot::Operation),
        ),
        (
            SlotCandidates {
                conflicts: true,
                operation: true,
                sync: true,
                staged: true,
                committed: true,
                ..c()
            },
            None,
        ),
    ];
    for (candidates, expected) in cases {
        assert_eq!(primary_slot(candidates), expected, "{candidates:?}");
    }
}
/// `getCommittedPrimaryAction`: Publish, a blocked or diverged Push, or none.
#[test]
fn committed_commits_are_published_or_pushed() {
    let target = |exists| {
        Some(git::SyncTarget {
            remote: "origin".into(),
            branch: "main".into(),
            exists,
        })
    };
    let snapshot = |target, ahead, behind, head: &str| Snapshot {
        branch: "main".into(),
        head: head.into(),
        target,
        ahead,
        behind,
        ..Snapshot::default()
    };
    use CommittedAction::{Publish, Push};
    let cases = [
        (
            snapshot(target(false), 0, 0, "abc"),
            false,
            Some((Publish, false)),
        ),
        (
            snapshot(target(false), 0, 0, "abc"),
            true,
            Some((Publish, true)),
        ),
        // Nothing to publish before the first commit, or with no remote.
        (snapshot(target(false), 0, 0, ""), false, None),
        (snapshot(None, 0, 0, "abc"), false, None),
        (
            snapshot(target(true), 2, 0, "abc"),
            false,
            Some((Push, false)),
        ),
        (
            snapshot(target(true), 2, 0, "abc"),
            true,
            Some((Push, true)),
        ),
        (
            snapshot(target(true), 2, 3, "abc"),
            false,
            Some((Push, true)),
        ),
        (snapshot(target(true), 0, 3, "abc"), false, None),
        (snapshot(target(true), 0, 0, "abc"), false, None),
    ];
    for (snapshot, blocked, expected) in cases {
        assert_eq!(
            committed_action(&snapshot, blocked),
            expected,
            "{snapshot:?}"
        );
    }
}
#[gpui::test]
fn stale_workspace_history_and_diff_results_cannot_publish(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(SourceControl::new);
    view.update_in(cx, |s, w, cx| {
        s.epoch = 3;
        s.selection = 9;
        s.history_ticket = 5;
        let commit = CommitSummary {
            id: "abc1234".into(),
            parents: vec![],
            author_name: String::new(),
            author_email: String::new(),
            created_at: None,
            message: "current".into(),
            changes: vec![],
        };
        let mut current = Detail::new(DetailKind::Commit(commit.clone()));
        current.publish(Ok(vec![]));
        s.detail = Some(current);
        s.tx.send((
            2,
            ResultValue::Status(Ok(Snapshot {
                branch: "old workspace".into(),
                ..Snapshot::default()
            })),
        ))
        .unwrap();
        s.tx.send((3, ResultValue::Diff(Err("old diff".into()), 8)))
            .unwrap();
        s.tx.send((
            3,
            ResultValue::History(
                Ok(History {
                    commits: vec![CommitSummary {
                        message: "stale".into(),
                        ..commit.clone()
                    }],
                    head: None,
                }),
                4,
            ),
        ))
        .unwrap();
        s.poll(w, cx);
        assert!(s.snapshot.is_none());
        assert!(s.history.commits.is_empty());
        assert!(
            matches!(s.detail.as_ref().unwrap().files, Some(Ok(ref files)) if files.is_empty())
        );
    });
}
#[gpui::test]
fn a_failed_operation_opens_its_dialog_and_a_failed_read_does_not(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(SourceControl::new);
    let failures = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = failures.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &SourceControlEvent, _| {
            if *event == SourceControlEvent::Failure {
                seen.set(seen.get() + 1);
            }
        })
        .detach()
    });
    view.update_in(cx, |s, w, cx| {
        s.busy = true;
        s.running = Some("push");
        s.tx.send((
            0,
            ResultValue::Status(Err("! [rejected] (fetch first)".into())),
        ))
        .unwrap();
        s.poll(w, cx);
        let failure = s.failure.clone().unwrap();
        assert_eq!(failure.operation, "push");
        assert!(failure.recommends_pull());
        assert!(s.error.is_none() && s.dirty);
        // A status read that fails is the sidebar's own note.
        s.busy = false;
        s.tx.send((0, ResultValue::Status(Err("index locked".into()))))
            .unwrap();
        s.poll(w, cx);
        assert_eq!(s.error.as_deref(), Some("index locked"));
        assert!(s.has_failure());
        // The next run closes the dialog.
        s.busy = false;
        s.operation(Operation::Pull, cx);
        assert!(!s.has_failure());
    });
    cx.run_until_parked();
    assert_eq!(failures.get(), 2);
}
#[gpui::test]
fn reads_follow_invalidations_and_the_metadata_watch_not_a_clock(cx: &mut TestAppContext) {
    // Real Git and an OS watcher behind the scheduler.
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    git::operate(&root, &Operation::Init, &cancel).unwrap();
    std::fs::write(root.join("a.md"), "a").unwrap();
    let (view, cx) = cx.add_window_view(SourceControl::new);
    let has = |s: &SourceControl, path: &str| {
        s.snapshot
            .as_ref()
            .is_some_and(|snap| snap.changes.iter().any(|c| c.path == path))
    };
    // A liveness bound only: a fully loaded suite runs many Git processes.
    let settle = |cx: &mut VisualTestContext, done: &dyn Fn(&SourceControl) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(50));
            if view.read_with(cx, |s, _| done(s)) {
                return;
            }
            assert!(Instant::now() < deadline, "the status never arrived");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    view.update(cx, |s, cx| s.set_workspace(root.clone(), cx));
    settle(cx, &|s| has(s, "a.md") && s.git_watch.is_some());
    // Nothing reads the repository on a clock.
    std::fs::write(root.join("b.md"), "b").unwrap();
    for _ in 0..20 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(500));
        std::thread::sleep(Duration::from_millis(2));
    }
    view.read_with(cx, |s, _| assert!(!has(s, "b.md")));
    // A burst of invalidations reads once.
    view.update(cx, |s, cx| {
        s.invalidate(cx);
        assert!(s.debounce.is_some());
        s.invalidate(cx);
    });
    settle(cx, &|s| has(s, "b.md"));
    // An index change from outside (a terminal's `git add`) arrives
    // through the metadata watch alone.
    assert!(
        std::process::Command::new(crate::platform::git::git_executable())
            .arg("-C")
            .arg(&root)
            .args(["add", "b.md"])
            .status()
            .unwrap()
            .success()
    );
    settle(cx, &|s| {
        s.snapshot
            .as_ref()
            .is_some_and(|snap| snap.changes.iter().any(|c| c.path == "b.md" && c.staged()))
    });
}
#[gpui::test]
fn large_git_snapshot_only_paints_visible_rows(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(SourceControl::new);
    view.update(cx, |s, _| {
        let snapshot = Snapshot {
            branch: "main".into(),
            changes: (0..10_000)
                .map(|i| Change {
                    path: format!("file-{i}.rs"),
                    original: None,
                    index: ' ',
                    worktree: 'M',
                })
                .collect(),
            ..Snapshot::default()
        };
        s.sections = project_sections(&snapshot);
        s.snapshot = Some(snapshot);
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update(cx, |s, _| {
        assert_eq!(s.sections.len(), 1);
        assert_eq!(s.sections[0].changes.len(), 10_000);
        assert!(
            s.painted_rows > 0 && s.painted_rows < 200,
            "painted {} rows",
            s.painted_rows
        );
    });
}

#[gpui::test]
fn a_fetch_finishing_after_a_mutation_cannot_replace_the_mutation_snapshot(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(SourceControl::new);
    view.update_in(cx, |s, window, cx| {
        s.snapshot = Some(Snapshot {
            branch: "new-mutation".into(),
            ..Default::default()
        });
        s.fetching = true;
        s.tx.send((s.epoch, ResultValue::Fetched(Ok(())))).unwrap();
        s.poll(window, cx);
        assert_eq!(s.snapshot.as_ref().unwrap().branch, "new-mutation");
    });
}

#[gpui::test]
fn native_sync_buttons_use_the_live_state_and_do_not_dispatch_disabled_operations(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(SourceControl::new);
    // Exercise the actual rendered buttons and listeners. No root is
    // attached, so dispatch is observed without pushing to a network.
    for (ahead, behind, exists, head, busy, conflict, operation, selector, expected) in [
        (
            2,
            0,
            true,
            true,
            false,
            false,
            false,
            "git-push",
            Some(Operation::Push),
        ),
        (2, 3, true, true, false, false, false, "git-push", None),
        (2, 0, true, true, true, false, false, "git-push", None),
        (2, 0, true, true, false, true, false, "git-push", None),
        (2, 0, true, true, false, false, true, "git-push", None),
        (
            0,
            0,
            false,
            true,
            false,
            false,
            false,
            "git-publish",
            Some(Operation::Publish),
        ),
        (
            0,
            3,
            true,
            true,
            false,
            false,
            false,
            "git-pull",
            Some(Operation::Pull),
        ),
        (0, 3, true, true, true, false, false, "git-pull", None),
    ] {
        view.update(cx, |s, cx| {
            let snapshot = Snapshot {
                branch: "topic".into(),
                head: if head { "head".into() } else { String::new() },
                ahead,
                behind,
                target: Some(git::SyncTarget {
                    remote: "backup".into(),
                    branch: "topic".into(),
                    exists,
                }),
                remotes: vec!["backup".into()],
                sync_metadata: git::sync_state::Metadata {
                    hosting: git::sync_state::Hosting::Cloud,
                    ..Default::default()
                },
                changes: if conflict {
                    vec![Change {
                        path: "conflict.md".into(),
                        original: None,
                        index: 'U',
                        worktree: 'U',
                    }]
                } else {
                    vec![]
                },
                operation: operation.then_some(git::RepositoryOperation::Merge),
                ..Default::default()
            };
            s.sections = project_sections(&snapshot);
            s.snapshot = Some(snapshot);
            s.busy = busy;
            s.running = None;
            s.queued_operation = None;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        if operation {
            assert!(
                cx.debug_bounds(selector).is_none(),
                "an active repository operation hides its unavailable sync action"
            );
            continue;
        }
        let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector}: ahead={ahead}, behind={behind}, busy={busy}, conflict={conflict}, operation={operation}"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        view.read_with(cx, |s, _| {
                assert_eq!(s.running, expected.as_ref().map(Operation::label), "{selector}: ahead={ahead}, behind={behind}, busy={busy}, conflict={conflict}, operation={operation}");
                assert!(s.queued_operation.is_none(), "disabled buttons must not queue an operation");
            });
    }
    for (head, detached, target) in [
        (false, false, true),
        (true, true, false),
        (true, false, false),
    ] {
        view.update(cx, |s, cx| {
            let snapshot = Snapshot {
                branch: if detached {
                    "HEAD (no branch)".into()
                } else {
                    "topic".into()
                },
                head: if head { "head".into() } else { String::new() },
                target: target.then(|| git::SyncTarget {
                    remote: "origin".into(),
                    branch: "topic".into(),
                    exists: false,
                }),
                ..Default::default()
            };
            s.sections = project_sections(&snapshot);
            s.snapshot = Some(snapshot);
            s.busy = false;
            s.running = None;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("git-publish").is_none());
        assert!(cx.debug_bounds("git-push").is_none());
    }
}
