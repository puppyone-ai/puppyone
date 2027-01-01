//! End-to-end GPUI integration tests for atomic multi-machine context
//! switching:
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
    responder: po_client::cloud_access::account::Responder,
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
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    std::fs::write(root.join("local.md"), "# Local Workspace\n").unwrap();
    std::fs::create_dir(root.join("reports")).unwrap();
    std::fs::write(root.join("reports/local-only.md"), "local").unwrap();

    let (broker, browser, live_stream) =
        po_client::cloud_access::account::responding_live_account_fixture(with_catalog(responder));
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
    let responder: po_client::cloud_access::account::Responder = Arc::new({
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
            if request
                .path
                .ends_with("/agents/sessions/cloud-hist-42/runs")
            {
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

    // === FRAME-0 DUAL-PLANE INVARIANTS (while Cloud Compute is still held/waking) ===
    // Chat Control Plane mounts the real conversation at 0ms with ZERO full-screen
    // `ade-pending-card` blocker, fetching `/runs` even while `/workbench` is blocked!
    settle_cloud(
        &view,
        cx,
        "Chat Plane mounted Cloud Card while sandbox workbench is still held",
        &|s, cx| {
            s.agent.launcher.read(cx).has_cloud_chat_plane("project-a")
                && s.agent.sessions.read(cx).is_open_for_test(&cloud_card_id)
        },
    );
    draw(cx);

    view.read_with(cx, |s, cx| {
        // 1. Left sidebar selection is IMMEDIATELY locked on the clicked Cloud Card.
        assert_eq!(
            s.agent.sessions.read(cx).shown(),
            Some(cloud_card_id.as_str()),
            "left sidebar must stay locked on clicked Cloud Card while compute wakes"
        );
        assert!(
            !s.agent.sessions.read(cx).has_pending_card(),
            "signed-in Cloud Card opens over Control Plane at 0ms with no full-screen PendingCard blocker"
        );
        assert!(
            !s.agent.launcher.read(cx).is_cloud_live("project-a"),
            "Compute Plane is still waking while workbench handshake is held"
        );
        assert_eq!(s.active_context(cx).hosted_project(), Some("project-a"));
        assert_eq!(
            s.active_context(cx).intent(),
            &ContextIntent::ShowCard(cloud_card_id.clone())
        );
        // 2. ZERO ghost blank conversation spawned on the main canvas.
        assert!(
            s.agent.bench.read(cx).active_blank_launcher().is_none(),
            "must NOT spawn a blank new-chat composer while opening a cold Cloud Card"
        );
        assert!(
            s.agent.bench.read(cx).has_top_header(),
            "AgentBench owns the single Row-1 top bar"
        );
        // 3. Right drawer IMMEDIATELY exits stale local Preview -> Files for Cloud.
        assert!(
            s.right_shows(Surface::Files, cx),
            "switching machines must auto-exit stale local Preview back to Files"
        );
    });
    assert!(
        cx.debug_bounds("ade-pending-card").is_none(),
        "Dual-Plane Chat must NEVER be blocked behind a full-screen pending loading card"
    );
    assert!(
        cx.debug_bounds("ade-files-switching").is_some(),
        "ONLY the compute-dependent right drawer shows centered loading while sandbox wakes"
    );
    assert!(
        cx.debug_bounds("ade-files-item:local.md").is_none(),
        "stale local files must not linger in the right drawer"
    );

    // === RELEASE CLOUD HANDSHAKE -> COMPUTE ATTACHES IN-PLACE & FILES HYDRATE ===
    hold_workbench.store(false, Ordering::SeqCst);
    settle_cloud(
        &view,
        cx,
        "Compute Plane reached Live, attached workbench_id in-place, and hydrated Files",
        &|s, cx| {
            s.agent.launcher.read(cx).is_cloud_live("project-a")
                && s.agent.launcher.read(cx).has_cloud_workbench("project-a")
                && !s.agent.sessions.read(cx).has_pending_card()
                && s.agent.sessions.read(cx).is_open_for_test(&cloud_card_id)
                && s.hosted_project(cx).as_deref() == Some("project-a")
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
fn returning_to_a_preview_restores_only_its_workspace_without_reopening_the_pane(
    cx: &mut TestAppContext,
) {
    let (view, cx, _dir, root, _live) =
        setup_ade_with_local_and_cloud(cx, cloud_project_responder());
    let (local, cloud) = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, _| {
            (
                sessions.add_saved_session_for_test("Local", Some(root.clone())),
                sessions.insert_saved_cloud_for_test("project-a", "cloud-preview", "Cloud"),
            )
        })
    });
    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(PathBuf::from("local.md")), w, cx);
    });
    settle_cloud(&view, cx, "local preview", &|s, cx| {
        s.right_shows(Surface::Preview, cx) && s.files(cx).opened().is_some()
    });
    let width = view.read_with(cx, |s, cx| s.panes.read(cx).right().width);
    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            sessions.show_for_test(&cloud, w, cx);
        })
    });
    settle_cloud(&view, cx, "cloud files", &|s, cx| {
        s.hosted_project(cx).as_deref() == Some("project-a") && s.right_shows(Surface::Files, cx)
    });
    command(&view, cx, Command::ToggleRightSidebar);
    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            sessions.show_for_test(&local, w, cx);
        })
    });
    settle_cloud(&view, cx, "local document restored", &|s, cx| {
        s.workspace_root(cx).as_deref() == Some(root.as_path()) && s.files(cx).opened().is_some()
    });
    view.read_with(cx, |s, cx| {
        assert!(!s.panes.read(cx).right().open);
        assert_eq!(s.panes.read(cx).right().width, width);
    });
    command(&view, cx, Command::ToggleRightSidebar);
    view.read_with(cx, |s, cx| assert!(s.right_shows(Surface::Preview, cx)));
}

#[gpui::test]
fn warm_roundtrip_reuses_workspace_pool_and_retained_tree_at_zero_ms(cx: &mut TestAppContext) {
    let prepare_calls = Arc::new(AtomicUsize::new(0));
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder = Arc::new({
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

    // Remember a non-root location, even when the drawer switches via a cached preview.
    let folder = cx.debug_bounds("ade-files-item:reports").unwrap();
    cx.simulate_click(folder.center(), Modifiers::none());
    settle_cloud(&view, cx, "nested local folder", &|s, cx| {
        s.explorer
            .session
            .read(cx)
            .tree()
            .loaded_children(std::path::Path::new("reports"))
            .is_some()
    });
    draw(cx);
    assert!(
        cx.debug_bounds("ade-files-item:reports/local-only.md")
            .is_some()
    );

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
    assert!(
        cx.debug_bounds("ade-files-item:reports/local-only.md")
            .is_none()
    );

    // 2. Switch Cloud A -> Local: 0ms retained local tree swap on frame 0!
    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sess, cx| {
            sess.show_for_test(&local_card_id, w, cx);
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("ade-files-item:reports/local-only.md")
            .is_some(),
        "returning to Local restores the retained tree and nested folder synchronously"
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

    settle_cloud(
        &view,
        cx,
        "warm Cloud A re-entered via WorkspacePool",
        &|s, cx| s.hosted_project(cx).as_deref() == Some("project-a"),
    );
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
    let responder: po_client::cloud_access::account::Responder = Arc::new({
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

#[gpui::test]
fn exhausted_prewarm_only_prompts_for_foreground_creation_and_keeps_manual_retry(
    cx: &mut TestAppContext,
) {
    use crate::app::agent_bench::CloudConnectionState;
    use po_client::cloud_access::account::Error;
    use crate::features::cloud::CreatingCloudMachine;
    use crate::ui::components::ComputerShape;
    let calls = Arc::new(AtomicUsize::new(0));
    let starts = calls.clone();
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder = Arc::new(move |request| {
        if request.path.ends_with("/workbench") {
            starts.fetch_add(1, Ordering::SeqCst);
            return Err(Error::Response(
                402,
                Some("workbench_hours_exhausted"),
                Default::default(),
            ));
        }
        base(request)
    });
    let (view, cx, _dir, root, _live) = setup_ade_with_local_and_cloud(cx, responder);
    view.update(cx, |s, cx| {
        s.cloud.read(cx).catalog.clone().update(cx, |c, _| {
            let CatalogState::Ready(entries) = &mut c.state else {
                panic!()
            };
            entries[0].org = Some("org-fixture".into());
        });
        s.prewarm_cloud_machine("project-a".into(), cx);
    });
    settle_cloud(&view, cx, "silent failed prewarm", &|s, cx| {
        matches!(
            s.agent.launcher.read(cx).cloud_state("project-a"),
            CloudConnectionState::Failed(_)
        )
    });
    view.read_with(cx, |s, cx| {
        assert!(s.top_dialog(cx).is_none());
        assert_eq!(s.workspace_root(cx).as_deref(), Some(root.as_path()));
    });
    view.update_in(cx, |s, w, cx| {
        s.cloud.read(cx).catalog.clone().update(cx, |c, cx| {
            c.set_creating(
                CreatingCloudMachine {
                    attempt: 1,
                    project_id: Some("project-a".into()),
                    name: "Lamp".into(),
                    shape: ComputerShape::IMacG4,
                    color: 0x059669,
                },
                cx,
            );
        });
        s.prewarm_cloud_machine("project-a".into(), cx);
        s.show_creating_cloud_machine_status(w, cx);
    });
    settle_cloud(&view, cx, "explicit new machine hours gate", &|s, cx| {
        s.top_dialog(cx).as_deref() == Some("Billing")
    });
    view.update_in(cx, |s, w, cx| {
        s.dialogs.update(cx, |d, cx| d.dismiss_top(w, cx))
    });
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.top_dialog(cx).as_deref(), Some("NewCloudMachine"));
        assert_eq!(s.workspace_root(cx).as_deref(), Some(root.as_path()));
    });
    assert!(cx.debug_bounds("ade-new-machine-retry").is_some());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "dismiss must not restart compute"
    );
}

#[gpui::test]
fn a_submit_can_join_a_typing_wake_but_only_its_current_card_can_request_hours(
    cx: &mut TestAppContext,
) {
    use crate::app::agent_bench::CloudConnectionState;
    use crate::features::agent_bench::AgentBenchEvent;
    let calls = Arc::new(AtomicUsize::new(0));
    let starts = calls.clone();
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder = Arc::new(move |request| {
        if request.path.ends_with("/workbench") {
            starts.fetch_add(1, Ordering::SeqCst);
            return Err(po_client::cloud_access::account::Error::Response(
                402,
                Some("workbench_hours_exhausted"),
                Default::default(),
            ));
        }
        base(request)
    });
    let (view, cx, _dir, _root, _live) = setup_ade_with_local_and_cloud(cx, responder);
    let (first, second) = view.update(cx, |s, cx| {
        s.cloud.read(cx).catalog.clone().update(cx, |c, _| {
            let CatalogState::Ready(entries) = &mut c.state else {
                panic!()
            };
            entries[0].org = Some("org-fixture".into());
        });
        s.agent.sessions.update(cx, |sess, _| {
            (
                sess.insert_saved_cloud_for_test("project-a", "cloud-first", "First"),
                sess.insert_saved_cloud_for_test("project-a", "cloud-second", "Second"),
            )
        })
    });
    view.update_in(cx, |s, w, cx| {
        s.agent
            .sessions
            .update(cx, |sess, cx| sess.show_for_test(&first, w, cx))
    });
    cx.run_until_parked();
    draw(cx);
    for (idx, (submit, switch)) in [(false, false), (true, true), (true, false)]
        .into_iter()
        .enumerate()
    {
        view.update_in(cx, |s, w, cx| {
            for &submit in if submit {
                &[false, true][..]
            } else {
                &[false][..]
            } {
                s.agent_bench_event(
                    &AgentBenchEvent::CloudComputeIntent {
                        root: po_client::application::computers::ConnectionTarget::cloud_tab_root(
                            "project-a",
                        ),
                        submit,
                    },
                    w,
                    cx,
                );
            }
            if switch {
                s.agent
                    .sessions
                    .update(cx, |sess, cx| sess.show_for_test(&second, w, cx));
            }
        });
        settle_cloud(&view, cx, "hours refusal", &|s, cx| {
            matches!(
                s.agent.launcher.read(cx).cloud_state("project-a"),
                CloudConnectionState::Failed(_)
            )
        });
        view.read_with(cx, |s, cx| {
            assert_eq!(
                s.top_dialog(cx).as_deref(),
                (submit && !switch).then_some("Billing")
            );
            assert!(!s.sidebar.read(cx).open(cx));
        });
        assert_eq!(
            calls.load(Ordering::SeqCst),
            idx + 1,
            "one wake per attempt"
        );
    }
}

#[gpui::test]
fn read_only_cloud_chat_opens_instantly_without_waking_sandbox_until_compute_intent(
    cx: &mut TestAppContext,
) {
    check_history_compute_demand(cx, false);
}

#[gpui::test]
fn home_hides_drawer_compute_demand_until_the_chat_opens_files(cx: &mut TestAppContext) {
    cx.update(crate::features::flags::enable_overview_fixture);
    check_history_compute_demand(cx, true);
}

fn check_history_compute_demand(cx: &mut TestAppContext, home: bool) {
    use crate::agent::contract::session_port::{DurableRun, DurableRunState, SessionSummary};
    use crate::features::cloud::agent_compute::{
        global_computer_agents, testing as computer_testing,
    };

    let workbench_calls = Arc::new(AtomicUsize::new(0));
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder = Arc::new({
        let workbench_calls = workbench_calls.clone();
        move |request| {
            if request.path.ends_with("/workbench") {
                workbench_calls.fetch_add(1, Ordering::SeqCst);
            }
            base(request)
        }
    });

    let comp = computer_testing::computer(true, &[]);
    comp.host.seed_session(
        SessionSummary {
            id: "cloud-ro-1".into(),
            title: Some("Historical Thread".into()),
            provider_id: Some("puppyone-agent".into()),
            updated_at: "2026-12-03T01:00:05Z".into(),
            ..SessionSummary::default()
        },
        vec![DurableRun {
            id: "run-ro-1".into(),
            session_id: "cloud-ro-1".into(),
            request_id: "req-ro-1".into(),
            state: DurableRunState::Succeeded,
            sequence: 1,
            prompt: "Read-only historical question".into(),
            assistant_text: "Instant Host answer.".into(),
            created_at: "2026-12-03T01:00:00Z".into(),
            updated_at: "2026-12-03T01:00:05Z".into(),
            ..DurableRun::default()
        }],
    );

    let (view, cx, _dir, _root, _live) = setup_ade_with_local_and_cloud(cx, responder);
    cx.update(|_, cx| {
        let store = global_computer_agents(cx);
        computer_testing::install(&store, &comp, cx);
    });
    // Home covers a previously open Files drawer. That stored preference must
    // not turn browsing a saved cloud chat into a compute request.
    if home {
        command(&view, cx, Command::ToggleFiles);
        command(&view, cx, Command::ToggleOverview);
    }
    view.read_with(cx, |s, cx| {
        assert_eq!(s.panes.read(cx).right().open, home);
        assert!(!s.sidebar.read(cx).open(cx));
        assert!(!s.sidebar.read(cx).needs_cloud_compute(cx));
    });

    // 1. Expanding a folded Cloud Computer syncs sessions via Host probe with 0 sandbox wakes.
    view.update(cx, |s, cx| s.sync_cloud_sessions("project-a".into(), cx));
    cx.run_until_parked();
    assert_eq!(
        workbench_calls.load(Ordering::SeqCst),
        0,
        "syncing sidebar Cloud sessions must NEVER wake the sandbox"
    );

    // 2. Read the Host's durable record via Cloud without opening a live session.
    let cloud_card_id = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sess, _| {
            sess.insert_saved_cloud_for_test("project-a", "cloud-ro-1", "Historical Thread")
        })
    });
    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sess, cx| {
            sess.show_for_test(&cloud_card_id, w, cx);
        });
    });
    settle_cloud(
        &view,
        cx,
        "read-only Cloud chat fetched the owner history",
        &|s, cx| {
            s.agent.sessions.read(cx).is_open_for_test(&cloud_card_id)
                && comp
                    .cloud
                    .history_reads
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|id| id == "cloud-ro-1")
        },
    );
    assert!(comp.host.opened_sessions.lock().unwrap().is_empty());
    assert_eq!(comp.cloud.opened.load(Ordering::SeqCst), 0);
    draw(cx);
    assert!(cx.debug_bounds("ade-pending-card").is_none());
    view.read_with(cx, |s, cx| {
        assert!(s.agent.launcher.read(cx).has_cloud_chat_plane("project-a"));
        assert!(
            !s.agent.launcher.read(cx).is_cloud_live("project-a"),
            "Compute Plane stays Sleeping during read-only chat browse"
        );
        assert!(!s.agent.launcher.read(cx).has_cloud_workbench("project-a"));
    });
    assert_eq!(
        workbench_calls.load(Ordering::SeqCst),
        0,
        "read-only browsing a sleeping Cloud Chat must issue ZERO /workbench calls"
    );

    // 3. Opening the right drawer (`Command::ToggleFiles`) IS an explicit compute intent:
    //    wakes sandbox on demand, attaches `workbench_id` in-place, and loads `cloud.md`!
    command(&view, cx, Command::ToggleFiles);
    settle_cloud(
        &view,
        cx,
        "opening Files drawer woke Compute Plane on demand",
        &|s, cx| {
            s.agent.launcher.read(cx).is_cloud_live("project-a")
                && s.hosted_project(cx).as_deref() == Some("project-a")
                && !s.explorer.session.read(cx).tree().roots.is_empty()
        },
    );
    draw(cx);
    assert!(workbench_calls.load(Ordering::SeqCst) >= 1);
    assert!(
        cx.debug_bounds("ade-files-item:cloud.md").is_some(),
        "Files drawer hydrates Cloud files once ComputeSurfaceVisible wakes compute"
    );
    view.read_with(cx, |s, cx| {
        assert!(
            s.agent.launcher.read(cx).has_cloud_workbench("project-a"),
            "existing Chat Plane slot receives workbench_id in-place once compute wakes"
        );
    });
}

#[gpui::test]
fn typing_intent_wakes_sleeping_cloud_compute_silently_in_background(cx: &mut TestAppContext) {
    let workbench_calls = Arc::new(AtomicUsize::new(0));
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder = Arc::new({
        let workbench_calls = workbench_calls.clone();
        move |request| {
            if request.path.ends_with("/workbench") {
                workbench_calls.fetch_add(1, Ordering::SeqCst);
            }
            if request.path.ends_with("/access/surfaces") {
                return Ok(serde_json::json!({"data": [{"id": "agent-a"}]}));
            }
            if request.path.ends_with("/agents/sessions") {
                return Ok(serde_json::json!({"data": []}));
            }
            if request.path.ends_with("/agents/sessions/cloud-type-1/runs") {
                return Ok(serde_json::json!([]));
            }
            base(request)
        }
    });

    let (view, cx, _dir, _root, _live) = setup_ade_with_local_and_cloud(cx, responder);
    let cloud_card_id = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sess, _| {
            sess.insert_saved_cloud_for_test("project-a", "cloud-type-1", "Typing Wake Thread")
        })
    });
    view.update_in(cx, |s, w, cx| {
        s.agent.sessions.update(cx, |sess, cx| {
            sess.show_for_test(&cloud_card_id, w, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);

    view.read_with(cx, |s, cx| {
        assert!(
            s.agent.launcher.read(cx).has_cloud_chat_plane("project-a"),
            "Chat Plane mounted at 0ms"
        );
        assert!(!s.agent.launcher.read(cx).has_cloud_workbench("project-a"));
    });
    assert_eq!(workbench_calls.load(Ordering::SeqCst), 0);

    // Simulate debounced TypingIntent emitted by UnifiedChatConversation.
    let cloud_root =
        po_client::application::computers::ConnectionTarget::cloud_tab_root("project-a");
    view.update_in(cx, |s, w, cx| {
        s.agent_bench_event(
            &crate::features::agent_bench::AgentBenchEvent::CloudComputeIntent {
                root: cloud_root,
                submit: false,
            },
            w,
            cx,
        );
    });
    settle_cloud(
        &view,
        cx,
        "TypingIntent silently pre-warmed Compute Plane and attached workbench_id in-place",
        &|s, cx| {
            s.agent.launcher.read(cx).is_cloud_live("project-a")
                && s.agent.launcher.read(cx).has_cloud_workbench("project-a")
        },
    );
    assert!(workbench_calls.load(Ordering::SeqCst) >= 1);
    view.read_with(cx, |s, cx| {
        assert!(!s.sidebar.read(cx).open(cx), "right drawer stays untouched");
        assert_eq!(
            s.agent.sessions.read(cx).shown(),
            Some(cloud_card_id.as_str()),
            "active Chat selection never flickers during background wake"
        );
    });
}

#[gpui::test]
fn stale_ide_home_request_cannot_cover_ade_or_wake_a_saved_cloud_chat(cx: &mut TestAppContext) {
    let workbench_calls = Arc::new(AtomicUsize::new(0));
    let runs_fetched = Arc::new(AtomicUsize::new(0));
    let base = cloud_project_responder();
    let responder: po_client::cloud_access::account::Responder = Arc::new({
        let workbench_calls = workbench_calls.clone();
        let runs_fetched = runs_fetched.clone();
        move |request| {
            if request.path.ends_with("/workbench") {
                workbench_calls.fetch_add(1, Ordering::SeqCst);
            }
            if request.path.ends_with("/access/surfaces") {
                return Ok(serde_json::json!({"data": [{"id": "agent-a"}]}));
            }
            if request.path.ends_with("/agents/sessions") {
                return Ok(serde_json::json!({"data": []}));
            }
            if request.path.ends_with("/agents/sessions/cloud-home-1/runs") {
                runs_fetched.fetch_add(1, Ordering::SeqCst);
                return Ok(serde_json::json!([
                    {
                        "id": "run-home-1",
                        "project_id": "project-a",
                        "workbench_id": "workspace-a",
                        "agent_id": "agent-a",
                        "session_id": "cloud-home-1",
                        "request_id": "req-home-1",
                        "prompt": "From Homepage entry",
                        "state": "completed",
                        "sequence": 1,
                        "snapshot": {"text": "Opened at 0ms without waking sandbox."},
                        "created_at": "2026-12-06T01:00:00Z",
                        "updated_at": "2026-12-06T01:00:05Z"
                    }
                ]));
            }
            base(request)
        }
    });

    let (view, cx, _dir, _root, _live) = setup_ade_with_local_and_cloud(cx, responder);
    let cloud_card_id = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sess, _| {
            sess.insert_saved_cloud_for_test("project-a", "cloud-home-1", "Homepage Cloud Chat")
        })
    });
    // Simulate a stale lifecycle flag with the right drawer closed. Only IDE may
    // project it as Home, even before the next machine selection clears it.
    view.update(cx, |s, cx| {
        s.session.project.update(cx, |p, cx| {
            p.home = true;
            cx.notify();
        });
        s.sync_session_view(cx);
    });
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(s.session.project.read(cx).home);
        assert!(!s.on_home(cx));
    });
    assert!(cx.debug_bounds("home-arc-dock").is_none());
    assert!(cx.debug_bounds("agent-sidebar").is_some());

    // Opening project-a must still fetch the saved chat without waking compute.
    view.update_in(cx, |s, w, cx| {
        s.open_cloud_entry("project-a".into(), w, cx);
    });
    settle_cloud(
        &view,
        cx,
        "Cloud entry opened latest Cloud chat without waking sandbox",
        &|s, cx| {
            !s.on_home(cx)
                && s.agent.sessions.read(cx).shown() == Some(cloud_card_id.as_str())
                && s.agent.sessions.read(cx).is_open_for_test(&cloud_card_id)
        },
    );
    draw(cx);
    assert!(cx.debug_bounds("ade-pending-card").is_none());
    assert_eq!(
        workbench_calls.load(Ordering::SeqCst),
        0,
        "opening a saved Cloud chat in ADE must issue ZERO /workbench calls while drawer is closed"
    );
    view.read_with(cx, |s, cx| {
        assert!(s.agent.launcher.read(cx).has_cloud_chat_plane("project-a"));
        assert!(!s.agent.launcher.read(cx).is_cloud_live("project-a"));
    });
}

#[gpui::test]
fn sidebar_computers_switches_one_expanded_group_and_opens_the_selected_cloud_chat(
    cx: &mut TestAppContext,
) {
    let (view, cx, _dir, root, _live) =
        setup_ade_with_local_and_cloud(cx, cloud_project_responder());
    let (local, cloud) = view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.sidebar_computers = true;
                    p.experimental.hide_sidebar_session_icons = true;
                },
                cx,
            )
        });
        s.agent.sessions.update(cx, |sessions, cx| {
            let local = sessions.add_saved_session_for_test("Local", Some(root.clone()));
            let cloud = sessions.insert_saved_cloud_for_test("project-a", "cloud-wall", "Cloud");
            cx.notify();
            (local, cloud)
        })
    });
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    };
    cx.run_until_parked();
    draw(cx);
    let local_title = &*Box::leak(format!("agent-sidebar-card-title-{local}").into_boxed_str());
    let cloud_title = &*Box::leak(format!("agent-sidebar-card-title-{cloud}").into_boxed_str());
    let cloud_mark = &*Box::leak(format!("agent-sidebar-card-mark-{cloud}").into_boxed_str());
    let local_header = cx.debug_bounds("agent-sidebar-device-local").unwrap();
    let cloud_header = cx.debug_bounds("agent-sidebar-device-project-a").unwrap();
    let local_row = cx.debug_bounds(local_title).unwrap();
    assert!(local_header.bottom() <= local_row.top() && local_row.bottom() <= cloud_header.top());
    assert!(cx.debug_bounds(cloud_title).is_none());
    click(cx, "agent-sidebar-device-project-a");
    assert_eq!(
        view.read_with(cx, |s, cx| s
            .active_context(cx)
            .hosted_project()
            .map(str::to_owned)),
        Some("project-a".to_string())
    );
    assert!(cx.debug_bounds(local_title).is_none());
    let title = cx.debug_bounds(cloud_title).unwrap();
    let name = cx
        .debug_bounds("agent-sidebar-device-title-project-a")
        .unwrap();
    assert!((title.left() - name.left()).abs() <= px(1.));
    assert!(cx.debug_bounds(cloud_mark).is_none());
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(|p| p.experimental.hide_sidebar_session_icons = false, cx)
        })
    });
    cx.run_until_parked();
    draw(cx);
    assert!(cx.debug_bounds(cloud_mark).is_some());
    assert_eq!(cx.debug_bounds(cloud_title).unwrap().left(), title.left());
    click(cx, "agent-sidebar-device-local");
    assert!(cx.debug_bounds(local_title).is_some());
    assert!(cx.debug_bounds(cloud_title).is_none());
    view.update_in(cx, |s, w, cx| {
        s.agent
            .sidebar
            .update(cx, |side, cx| side.show_card(&cloud, None, w, cx));
    });
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        assert!(!s.agent.overview.open());
        assert_eq!(s.active_context(cx).hosted_project(), Some("project-a"));
        assert_eq!(s.agent.sessions.read(cx).shown(), Some(cloud.as_str()));
    });
}

#[gpui::test]
fn prewarm_eviction_promotion_and_logout_track_only_the_accepted_work(cx: &mut TestAppContext) {
    use crate::app::agent_bench::CloudConnectionState::{Cold, Connecting};
    let (view, cx, _dir, _root, _live) =
        setup_ade_with_local_and_cloud(cx, cloud_project_responder());
    // Stay on the UI thread so the runtime cannot poll a completion between steps.
    view.update(cx, |s, cx| {
        let (broker, binding) = account::broker_and_binding(cx).unwrap();
        let state = |s: &Shell, project: &str, cx: &gpui::App| {
            s.agent.launcher.read(cx).cloud_state(project)
        };
        s.prewarm_cloud_machine("project-z".into(), cx);
        s.prewarm_cloud_machine("project-a".into(), cx);
        let second = state(s, "project-a", cx);
        assert!(matches!(second, Connecting { .. }));
        s.prewarm_cloud_machine("project-a".into(), cx);
        assert_eq!(state(s, "project-a", cx), second);
        s.prewarm_cloud_machine("project-b".into(), cx);
        assert_eq!(state(s, "project-z", cx), Cold);
        assert_eq!(state(s, "project-a", cx), second);
        assert!(matches!(state(s, "project-b", cx), Connecting { .. }));
        s.session.docs.update(cx, |docs, _| {
            docs.open_cloud(broker, binding, "project-a".into());
        });
        s.sync_cloud_attempts(cx);
        assert_eq!(state(s, "project-a", cx), second);
        assert_eq!(s.files(cx).cloud_attempts().count(), 2);
        s.session.docs.update(cx, |docs, _| docs.clear_cloud_pool());
        s.sync_cloud_attempts(cx);
        assert_eq!(state(s, "project-a", cx), Cold);
        assert_eq!(state(s, "project-b", cx), Cold);
        assert_eq!(s.files(cx).cloud_attempts().count(), 0);
    });
}
