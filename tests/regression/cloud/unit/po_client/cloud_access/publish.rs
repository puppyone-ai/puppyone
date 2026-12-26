use super::*;

fn record() -> Record {
    Record {
        project: Project::Empty,
        push: Push::Failed,
        cleanup: Cleanup::None,
        selected_source_branch: "main".into(),
        attempt_commit: Some("a1".into()),
        attempt_history: vec![],
        last_error: None,
    }
}

#[test]
fn journal_spellings_decode_every_state() {
    let projects = [
        "absent",
        "creating",
        "empty",
        "published",
        "deleting",
        "deleted",
        "unavailable",
    ];
    assert!(projects.iter().all(|p| Project::from_journal(p).is_some()));
    let pushes = [
        "idle",
        "preparing",
        "uploading",
        "confirming",
        "accepted",
        "failed",
        "uncertain",
        "conflict",
    ];
    assert!(pushes.iter().all(|p| Push::from_journal(p).is_some()));
    assert!(
        ["none", "requested", "deleting", "failed", "completed"]
            .iter()
            .all(|c| Cleanup::from_journal(c).is_some())
    );
    assert_eq!(Push::from_journal("unknown"), None);
    assert_eq!(Action::Reconcile, Action::Reconcile);
}

#[test]
fn empty_project_after_a_failed_push_offers_retry_and_explicit_deletion() {
    let s = derive(&record(), &Facts::default());
    assert_eq!(
        (s.project, s.push, s.local),
        (Project::Empty, Push::Failed, Local::Clean)
    );
    assert_eq!(
        s.actions,
        vec![Action::RetryPush, Action::DeleteEmptyProject]
    );
    // Refused cleanup returns to the send workflow without Discard.
    let refused = Record {
        last_error: Some("CLEANUP_NOT_ALLOWED".into()),
        ..record()
    };
    assert_eq!(
        derive(&refused, &Facts::default()).actions,
        vec![Action::RetryPush]
    );
}

#[test]
fn uncertain_attempts_retry_the_same_commit_even_when_head_moved() {
    let r = Record {
        push: Push::Uncertain,
        ..record()
    };
    let facts = Facts {
        source_tip: Some("b2".into()),
        ..Facts::default()
    };
    let s = derive(&r, &facts);
    assert_eq!(s.local, Local::SourceAdvanced);
    assert_eq!(
        s.actions,
        vec![Action::RetryPush, Action::DeleteEmptyProject]
    );
    // A resolved failure after HEAD moved offers the newer commit.
    assert_eq!(
        derive(&record(), &facts).actions,
        vec![Action::PushLatest, Action::DeleteEmptyProject]
    );
}

#[test]
fn cleanup_published_running_and_conflict_states() {
    let cleaning = Record {
        cleanup: Cleanup::Failed,
        ..record()
    };
    let s = derive(
        &cleaning,
        &Facts {
            dirty: true,
            current_branch: Some("other".into()),
            ..Facts::default()
        },
    );
    assert_eq!(
        (s.project, s.actions.clone()),
        (Project::Deleting, vec![Action::FinishCleanup])
    );
    let published = derive(
        &record(),
        &Facts {
            remote_accepted: true,
            ..Facts::default()
        },
    );
    assert_eq!(
        (published.project, published.push),
        (Project::Published, Push::Accepted)
    );
    assert!(published.actions.is_empty());
    let running = Record {
        push: Push::Uploading,
        ..record()
    };
    assert!(derive(&running, &Facts::default()).actions.is_empty());
    let conflict = derive(
        &record(),
        &Facts {
            remote_conflict: true,
            ..Facts::default()
        },
    );
    assert_eq!(conflict.actions, vec![Action::DeleteEmptyProject]);
    let missing = derive(
        &record(),
        &Facts {
            source_missing: true,
            ..Facts::default()
        },
    );
    assert_eq!(missing.actions[0], Action::ChooseSource);
    let switched = derive(
        &record(),
        &Facts {
            current_branch: Some("feature".into()),
            ..Facts::default()
        },
    );
    assert_eq!(switched.local, Local::BranchSwitched);
    assert_eq!(
        derive(
            &record(),
            &Facts {
                current_branch: Some("HEAD".into()),
                ..Facts::default()
            }
        )
        .local,
        Local::Clean
    );
    assert_eq!(PUSH_LIMIT_BYTES, 2_147_483_648);
}
