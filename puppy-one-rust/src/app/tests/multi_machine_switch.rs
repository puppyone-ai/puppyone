//! End-to-end GPUI integration tests for atomic multi-machine context
//! switching (`src/app/ARCHITECTURE.md`):
//! - Phase 1: `ActiveContext` atomic navigation, zero ghost empty chat,
//!   pending-card skeleton, deterministic Cloud session reopen by ID, and
//!   frame-0 right drawer sync with auto-exit from stale local `Preview`.
//! - Phase 2: `WorkspacePool` warm Cloud reuse (`0ms` round-trip, zero repeat
//!   handshake) + retained `ExplorerSession` tree swap.
//! - Phase 3: Speculative background pre-warming (`PrewarmCloudMachine`)
//!   without disturbing the active local context.
use super::*;
use crate::app::active_context::ContextIntent;
use crate::features::cloud::{CatalogState, account};
use core::prelude::v1::test;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn setup_ade_with_local_and_cloud(
    cx: &mut TestAppContext,
    responder: crate::cloud::auth::Responder,
) -> (
    Entity<Shell>,
    &mut VisualTestContext,
    tempfile::TempDir,
    PathBuf,
    Arc<AtomicBool>,
) {
    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    cx.run_until_parked();
    draw(cx);

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("local.md"), "# Local Workspace\n").unwrap();

    let (broker, browser, live_stream) =
        crate::cloud::auth::responding_live_account_fixture(with_catalog(responder));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.cloud_workspace = true, cx)
        });
    });
    cx.update(|_, cx| account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "cloud catalog ready", &|s, cx| {
        account::has_account(cx)
            && matches!(
                s.cloud.read(cx).catalog.read(cx).state,
                CatalogState::Ready(ref entries) if !entries.is_empty()
            )
    });

    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.begin(Intent::OpenFolder(root.clone())));
        s.receive(w, cx);
    });
    settle_cloud(&view, cx, "local workspace loaded", &|s, cx| {
        s.workspace_root(cx).as_deref() == Some(root.as_path())
            && !s.explorer.session.read(cx).tree().roots.is_empty()
    });
    draw(cx);

    (view, cx, dir, root, live_stream)
}

#[gpui::test]
fn cold_cloud_card_switch_locks_selection_shows_pending_skeleton_syncs_right_drawer_and_reopens_deterministically(
    cx: &mut TestAppContext,
) {
    let hold_workbench = Arc::new(AtomicBool::new(false));
    let runs_fetched = Arc::new(AtomicUsize::new(0));
    let base = cloud_project_responder();
    let responder: crate::cloud::auth::Responder = Arc::new({
        let hold = hold_workbench.clone();
        let runs_fetched = runs_fetched.clone();
        move |request| {
            if request.path.ends_with("/workbench") {
                while hold.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            // Deliberately return empty `/agents/sessions` so Hub::history() does
            // NOT contain `cloud-hist-42` — proving deterministic reopen by ID!
            if request.path.ends_with("/access/surfaces") {
                return Ok(serde_json::json!({"data": [{"id": "agent-a"}]}));
            }
            if request.path.ends_with("/agents/sessions") {
                return Ok(serde_json::json!({"data": []}));
            }
            if request.path.ends_with("/agents/sessions/cloud-hist-42/runs") {
                runs_fetched.fetch_add(1, Ordering::SeqCst);
                return Ok(serde_json::json!([
                    {
                        "id": "run-42",
                        "project_id": "project-a",
                        "workbench_id": "workspace-a",
                        "agent_id": "agent-a",
                        "session_id": "cloud-hist-42",
                        "request_id": "req-42",
                        "prompt": "Review Q4 launch",
                        "state": "completed",
                        "sequence": 1,
                        "snapshot": {"text": "Launch checklist verified."},
                        "created_at": "2026-12-03T01:00:00Z",
                        "updated_at": "2026-12-03T01:00:05Z"
                    }
                ]));
            }
            base(request)
        }
    });

    let (view, cx, _dir, _root, _live) = setup_ade_with_local_and_cloud(cx, responder);

    // Open the right drawer on Files, then drill into `local.md` so the drawer
    // is sitting on a local `Surface::Preview` (testing stale-preview auto-exit!).
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:local.md").is_some());

    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(PathBuf::from("local.md")), w, cx);
    });
    settle_cloud(&view, cx, "local file preview open", &|s, cx| {
        s.right_shows(Surface::Preview, cx) && s.files(cx).opened().is_some()
    });
    draw(cx);
    assert!(cx.debug_bounds("context-preview-bar").is_some());

    // Seed a persisted sleeping Cloud Card for cold `project-a` (as after restart).
    let cloud_card_id = view.update(cx, |s, cx| {
        assert!(!s.agent.launcher.read(cx).is_cloud_live("project-a"));
        s.agent.sessions.update(cx, |sess, _| {
            sess.insert_saved_cloud_for_test("project-a", "cloud-hist-42", "Q4 Launch Review")
        })
    });
    draw(cx);

    // Hold the Cloud handshake in-flight and click the cold Cloud Card.
    hold_workbench.store(true, Ordering::SeqCst);
    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sess, cx| {
            sess.show_for_test(&cloud_card_id, w, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);

    // === FRAME-0 ATOMIC INVARIANTS (while Cloud Machine is still Connecting) ===
    view.read_with(cx, |s, cx| {
        // 1. Left sidebar selection is IMMEDIATELY locked on the clicked Cloud Card.
        assert_eq!(
            s.agent.sessions.read(cx).shown(),
            Some(cloud_card_id.as_str()),
            "left sidebar must stay locked on clicked Cloud Card while connecting"
        );
        assert!(s.agent.sessions.read(cx).has_pending_card());
        assert_eq!(s.session.active_context.hosted_project(), Some("project-a"));
        assert_eq!(
            s.session.active_context.intent(),
            &ContextIntent::ShowCard(cloud_card_id.clone())
        );
        // 2. ZERO ghost blank conversation spawned on the main canvas!
        assert!(
            s.agent.bench.read(cx).active_blank_launcher().is_none(),
            "must NOT spawn a blank new-chat composer while opening a cold Cloud Card"
        );
        // 3. Right drawer IMMEDIATELY exits stale local Preview -> Files for Cloud.
        assert!(
            s.right_shows(Surface::Files, cx),
            "switching machines must auto-exit stale local Preview back to Files"
        );
    });
    assert!(
        cx.debug_bounds("ade-pending-card").is_some(),
        "main canvas renders dedicated pending-card view with conversation identity"
    );
    assert!(cx.debug_bounds("ade-pending-card-title").is_some());
    assert!(
        cx.debug_bounds("ade-files-switching").is_some(),
        "right drawer immediately displays target-machine skeleton on frame 0"
    );
    assert!(
        cx.debug_bounds("ade-files-item:local.md").is_none(),
        "stale local files must not linger in the right drawer"
    );

    // === RELEASE CLOUD HANDSHAKE -> DETERMINISTIC REOPEN & FILES HYDRATION ===
    hold_workbench.store(false, Ordering::SeqCst);
    settle_cloud(
        &view,
        cx,
        "cold Cloud card finished connecting and reopened deterministically",
        &|s, cx| {
            s.agent.launcher.read(cx).is_cloud_live("project-a")
                && !s.agent.sessions.read(cx).has_pending_card()
                && s.agent.sessions.read(cx).is_open_for_test(&cloud_card_id)
                && s.hosted_project(cx).as_deref() == Some("project-a")
                && runs_fetched.load(Ordering::SeqCst) >= 1
        },
    );
    draw(cx);

    view.read_with(cx, |s, cx| {
        assert_eq!(
            s.agent.sessions.read(cx).shown(),
            Some(cloud_card_id.as_str())
        );
        assert!(
            s.agent.bench.read(cx).active_blank_launcher().is_none(),
            "reopened Cloud Card must mount the real conversation, never a blank launcher"
        );
    });
    assert!(cx.debug_bounds("ade-pending-card").is_none());
    assert!(cx.debug_bounds("ade-files-switching").is_none());
    assert!(
        cx.debug_bounds("ade-files-item:cloud.md").is_some(),
        "right drawer displays Cloud Machine files once handshake completes"
    );
}

#[gpui::test]
fn warm_roundtrip_reuses_workspace_pool_and_retained_tree_at_zero_ms(cx: &mut TestAppContext) {
    let prepare_calls = Arc::new(AtomicUsize::new(0));
    let base = cloud_project_responder();
    let responder: crate::cloud::auth::Responder = Arc::new({
        let prepare_calls = prepare_calls.clone();
        move |request| {
            if request.path.ends_with("/repository-context") {
                prepare_calls.fetch_add(1, Ordering::SeqCst);
            }
            base(request)
        }
    });

    let (view, cx, _dir, root, _live) = setup_ade_with_local_and_cloud(cx, responder);
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:local.md").is_some());

    // 1. Cold switch Local -> Cloud A (1 handshake).
    let cloud_card_id = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sess, _| {
            sess.insert_saved_cloud_for_test("project-a", "cloud-warm-1", "Warm Thread")
        })
    });
    let local_card_id = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sess, _| {
            sess.add_saved_session_for_test("Local Thread", Some(root.clone()))
        })
    });

    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sess, cx| {
            sess.show_for_test(&cloud_card_id, w, cx);
        });
    });
    settle_cloud(&view, cx, "first Cloud A open", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
            && s.agent.launcher.read(cx).is_cloud_live("project-a")
            && !s.explorer.session.read(cx).tree().roots.is_empty()
    });
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:cloud.md").is_some());
    assert_eq!(prepare_calls.load(Ordering::SeqCst), 1);

    // 2. Switch Cloud A -> Local: 0ms retained local tree swap on frame 0!
    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sess, cx| {
            sess.show_for_test(&local_card_id, w, cx);
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("ade-files-item:local.md").is_some(),
        "returning to Local swaps retained tree synchronously on frame 0"
    );
    assert!(cx.debug_bounds("ade-files-switching").is_none());
    settle_cloud(&view, cx, "local workspace re-entered", &|s, cx| {
        s.workspace_root(cx).as_deref() == Some(root.as_path())
    });

    // 3. Switch Local -> Cloud A again: 0ms WorkspacePool + retained tree hit!
    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sess, cx| {
            sess.show_for_test(&cloud_card_id, w, cx);
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("ade-files-item:cloud.md").is_some(),
        "returning to warm Cloud A renders cached files at 0ms on frame 0"
    );
    assert!(cx.debug_bounds("ade-files-switching").is_none());
    assert!(cx.debug_bounds("ade-pending-card").is_none());

    settle_cloud(&view, cx, "warm Cloud A re-entered via WorkspacePool", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
    });
    assert_eq!(
        prepare_calls.load(Ordering::SeqCst),
        1,
        "WorkspacePool must reuse the warm Cloud Workspace with ZERO repeat /repository-context handshake"
    );
}

#[gpui::test]
fn speculative_prewarm_warms_cloud_machine_silently_without_disrupting_active_context(
    cx: &mut TestAppContext,
) {
    let prepare_calls = Arc::new(AtomicUsize::new(0));
    let base = cloud_project_responder();
    let responder: crate::cloud::auth::Responder = Arc::new({
        let prepare_calls = prepare_calls.clone();
        move |request| {
            if request.path.ends_with("/repository-context") {
                prepare_calls.fetch_add(1, Ordering::SeqCst);
            }
            base(request)
        }
    });

    let (view, cx, _dir, root, _live) = setup_ade_with_local_and_cloud(cx, responder);
    command(&view, cx, Command::ToggleFiles);
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds("ade-files-item:local.md").is_some());

    let shown_before = view.read_with(cx, |s, cx| s.agent.sessions.read(cx).shown_for_test());
    let cloud_card_id = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sess, _| {
            sess.insert_saved_cloud_for_test("project-a", "cloud-prewarm-1", "Prewarmed Thread")
        })
    });

    // Trigger speculative pre-warm (as happens when expanding a collapsed Cloud Machine group).
    view.update(cx, |s, cx| {
        s.prewarm_cloud_machine("project-a".into(), cx);
    });
    settle_cloud(
        &view,
        cx,
        "speculative prewarm populated MachinePool & WorkspacePool",
        &|s, cx| s.agent.launcher.read(cx).is_cloud_live("project-a"),
    );
    draw(cx);

    // Active local workspace, sidebar selection, and right drawer are 100% undisturbed!
    view.read_with(cx, |s, cx| {
        assert_eq!(s.agent.sessions.read(cx).shown_for_test(), shown_before);
        assert_eq!(s.workspace_root(cx).as_deref(), Some(root.as_path()));
        assert!(s.hosted_project(cx).is_none());
    });
    assert!(
        cx.debug_bounds("ade-files-item:local.md").is_some(),
        "background pre-warm must not disrupt active local Files drawer"
    );
    assert_eq!(prepare_calls.load(Ordering::SeqCst), 1);

    // Now clicking the pre-warmed Cloud Card is an instant 0ms hit across all three panes!
    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sess, cx| {
            sess.show_for_test(&cloud_card_id, w, cx);
        });
    });
    draw(cx);
    assert!(cx.debug_bounds("ade-pending-card").is_none());
    assert!(cx.debug_bounds("ade-files-switching").is_none());
    assert!(
        cx.debug_bounds("ade-files-item:cloud.md").is_some(),
        "clicking a pre-warmed Cloud Card renders Cloud files immediately at 0ms"
    );
    settle_cloud(&view, cx, "prewarmed Cloud A promoted", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a")
    });
    assert_eq!(
        prepare_calls.load(Ordering::SeqCst),
        1,
        "promoting a pre-warmed Cloud Machine must reuse the pre-warmed Workspace without a second handshake"
    );
}
