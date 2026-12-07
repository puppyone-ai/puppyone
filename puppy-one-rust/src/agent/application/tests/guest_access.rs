//! Owner + Guest access rules for Phase 1 cross-machine Agent sharing (P1).
use super::harness::{HarnessOptions, create_sender, create_service_harness, run, settle};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use tokio::sync::oneshot;
use tokio::task::spawn_local;

fn native(kind: &str, turn: &str, payload: Value) -> Value {
    json!({"type": kind, "turnId": turn, "providerSessionId": "thread-1", "payload": payload})
}

fn ack_request(session_id: &str, attached: &Value) -> Value {
    json!({
        "sessionId": session_id,
        "subscriptionId": attached["subscriptionId"],
        "streamId": attached["snapshot"]["cursor"]["streamId"],
        "revision": attached["snapshot"]["cursor"]["revision"],
    })
}

#[test]
fn remote_guest_can_subscribe_submit_approve_answer_and_stop_owners_shared_session() {
    run(async {
        let h = create_service_harness(HarnessOptions {
            capabilities: Some(json!({
                "manualApprovals": true,
                "structuredQuestions": true,
            })),
            ..HarnessOptions::default()
        });
        let (owner, owner_frames) = create_sender(900);
        let (guest, guest_frames) = create_sender(999);
        let root = "/workspace/shared";

        h.service
            .register_remote_guest(999, vec![root.to_owned()]);

        let created = h
            .service
            .create_session(&owner, &json!({"runtimeId": "codex"}), root)
            .await
            .unwrap();
        let sid = created["session"]["id"].as_str().unwrap().to_owned();

        // Both owner and guest attach and acknowledge their own subscriptions.
        let owner_sub = h
            .service
            .attach_session(&owner, &json!({"sessionId": sid}), root)
            .unwrap();
        h.service
            .acknowledge_session(&owner, &ack_request(&sid, &owner_sub), root)
            .unwrap();

        let guest_sub = h
            .service
            .attach_session(&guest, &json!({"sessionId": sid}), root)
            .unwrap();
        h.service
            .acknowledge_session(&guest, &ack_request(&sid, &guest_sub), root)
            .unwrap();

        // Cross-window subscription ack / watermark / detach is rejected.
        assert!(
            h.service
                .read_session_watermark(
                    &owner,
                    &json!({"sessionId": sid, "subscriptionId": guest_sub["subscriptionId"]}),
                    root,
                )
                .is_err()
        );
        assert!(
            h.service
                .read_session_watermark(
                    &guest,
                    &json!({"sessionId": sid, "subscriptionId": owner_sub["subscriptionId"]}),
                    root,
                )
                .is_err()
        );
        // Guest can read its own watermark and replay snapshots.
        assert!(
            h.service
                .read_session_watermark(
                    &guest,
                    &json!({"sessionId": sid, "subscriptionId": guest_sub["subscriptionId"]}),
                    root,
                )
                .is_ok()
        );
        assert!(
            h.service
                .replay(&guest, &json!({"sessionId": sid, "afterSequence": 0}), Some(root))
                .is_ok()
        );

        // Local unsandboxed session: adapter has NO sandbox_folder_root, and
        // remote guest MUST be refused from submitting a new turn (`remote_unsandboxed_session_read_only`).
        assert!(h.adapter(0).options.sandbox_folder_root.is_none());
        let submit_denied = h
            .service
            .start_turn(
                &guest,
                &json!({"sessionId": sid, "commandId": "op-deny", "prompt": "from machine B"}),
                Some(root),
            )
            .await
            .expect_err("remote guest must not submit new turns to unsandboxed local session");
        assert_eq!(
            submit_denied.code.as_deref(),
            Some("remote_unsandboxed_session_read_only")
        );

        // Owner starts a turn -> BOTH owner and guest receive frames on their own senders!
        owner_frames.borrow_mut().clear();
        guest_frames.borrow_mut().clear();
        let emit = h.adapter(0).emitter();
        h.adapter(0).once("startTurn", move |_| {
            emit(native("turn.started", "turn-1", json!({})));
            Box::pin(async { Ok(json!({"turnId": "turn-1"})) })
        });
        h.service
            .start_turn(
                &owner,
                &json!({"sessionId": sid, "commandId": "op-1", "prompt": "from machine A"}),
                Some(root),
            )
            .await
            .unwrap();
        settle().await;
        assert!(
            !owner_frames.borrow().is_empty(),
            "owner must receive delta frames from guest's turn"
        );
        assert!(
            !guest_frames.borrow().is_empty(),
            "guest must receive delta frames on guest's own sender"
        );
        let owner_sub_id = owner_sub["subscriptionId"].as_str().unwrap();
        let guest_sub_id = guest_sub["subscriptionId"].as_str().unwrap();
        assert!(
            owner_frames
                .borrow()
                .iter()
                .all(|f| f["subscriptionId"] == owner_sub_id)
        );
        assert!(
            guest_frames
                .borrow()
                .iter()
                .all(|f| f["subscriptionId"] == guest_sub_id)
        );

        // Approval requested -> Guest resolves approval.
        h.adapter(0).emitter()(native(
            "approval.requested",
            "turn-1",
            json!({
                "requestId": "apr-1",
                "kind": "command",
                "title": "Run tests",
                "command": "cargo test",
                "availableDecisions": ["accept", "decline"],
            }),
        ));
        settle().await;
        h.service
            .resolve_approval(
                &guest,
                &json!({
                    "sessionId": sid,
                    "turnId": "turn-1",
                    "requestId": "apr-1",
                    "commandId": "op-apr-1",
                    "decision": "accept",
                }),
                Some(root),
            )
            .await
            .unwrap();

        // Question requested -> Guest answers question.
        h.adapter(0).emitter()(native(
            "question.requested",
            "turn-1",
            json!({
                "requestId": "q-1",
                "questions": [{
                    "header": "Target",
                    "question": "Pick env",
                    "multiple": false,
                    "custom": true,
                    "options": [{"label": "dev", "description": "Dev"}]
                }]
            }),
        ));
        settle().await;
        h.service
            .resolve_question(
                &guest,
                &json!({
                    "sessionId": sid,
                    "turnId": "turn-1",
                    "requestId": "q-1",
                    "commandId": "op-q-1",
                    "answers": [["dev"]],
                }),
                Some(root),
            )
            .await
            .unwrap();

        // Owner-only commands (steer, fork, archive, delete, compact) remain rejected for guest.
        let steer_err = h
            .service
            .steer_turn(
                &guest,
                &json!({"sessionId": sid, "turnId": "turn-1", "message": "steer"}),
                Some(root),
            )
            .await
            .unwrap_err();
        assert_eq!(steer_err.code.as_deref(), Some("SESSION_UNAUTHORIZED"));
        let fork_err = h
            .service
            .fork_session(&guest, &json!({"sessionId": sid}), Some(root))
            .await
            .unwrap_err();
        assert_eq!(fork_err.code.as_deref(), Some("SESSION_UNAUTHORIZED"));
        let compact_err = h
            .service
            .compact_session(&guest, &json!({"sessionId": sid}), Some(root))
            .await
            .unwrap_err();
        assert_eq!(compact_err.code.as_deref(), Some("SESSION_UNAUTHORIZED"));

        // Guest can stop (interrupt) the active turn.
        h.service
            .interrupt_turn(
                &guest,
                &json!({"sessionId": sid, "turnId": "turn-1", "commandId": "op-stop-1"}),
                Some(root),
            )
            .await
            .unwrap();

        // Guest detaching does not break Owner's feed subscription.
        h.service
            .detach_session(
                &guest,
                &json!({"sessionId": sid, "subscriptionId": guest_sub_id}),
                root,
            )
            .unwrap();
        owner_frames.borrow_mut().clear();
        guest_frames.borrow_mut().clear();
        h.adapter(0).emitter()(native(
            "turn.interrupted",
            "turn-1",
            json!({"reason": "user"}),
        ));
        settle().await;
        assert!(!owner_frames.borrow().is_empty());
        assert!(guest_frames.borrow().is_empty());

        h.service.close_all().await.unwrap();
    });
}

#[test]
fn duplicate_approval_from_owner_and_guest_executes_strictly_once() {
    run(async {
        let h = create_service_harness(HarnessOptions::default());
        let (owner, _) = create_sender(900);
        let (guest, _) = create_sender(999);
        let root = "/workspace/shared";
        h.service
            .register_remote_guest(999, vec![root.to_owned()]);

        let created = h
            .service
            .create_session(&owner, &json!({"runtimeId": "codex"}), root)
            .await
            .unwrap();
        let sid = created["session"]["id"].as_str().unwrap().to_owned();

        let emit = h.adapter(0).emitter();
        h.adapter(0).once("startTurn", move |_| {
            emit(native("turn.started", "turn-1", json!({})));
            Box::pin(async { Ok(json!({"turnId": "turn-1"})) })
        });
        h.service
            .start_turn(
                &owner,
                &json!({"sessionId": sid, "commandId": "op-1", "prompt": "run"}),
                Some(root),
            )
            .await
            .unwrap();
        h.adapter(0).emitter()(native(
            "approval.requested",
            "turn-1",
            json!({
                "requestId": "apr-race",
                "kind": "command",
                "title": "Run command",
                "command": "ls",
                "availableDecisions": ["accept", "decline"],
            }),
        ));
        settle().await;

        let (release_tx, release_rx) = oneshot::channel::<()>();
        let gate = RefCell::new(Some(release_rx));
        let calls = Rc::new(RefCell::new(0usize));
        let calls_ref = calls.clone();
        h.adapter(0).once("resolveApproval", move |_| {
            *calls_ref.borrow_mut() += 1;
            let rx = gate.borrow_mut().take().unwrap();
            Box::pin(async move {
                let _ = rx.await;
                Ok(json!({}))
            })
        });

        let svc1 = h.service.clone();
        let owner_clone = owner.clone();
        let sid1 = sid.clone();
        let first = spawn_local(async move {
            svc1.resolve_approval(
                &owner_clone,
                &json!({
                    "sessionId": sid1,
                    "turnId": "turn-1",
                    "requestId": "apr-race",
                    "commandId": "owner-cmd",
                    "decision": "accept",
                }),
                Some(root),
            )
            .await
        });
        settle().await;

        // While owner's approval is in-flight, guest submits a second approval with a different commandId.
        let second_err = h
            .service
            .resolve_approval(
                &guest,
                &json!({
                    "sessionId": sid,
                    "turnId": "turn-1",
                    "requestId": "apr-race",
                    "commandId": "guest-cmd",
                    "decision": "accept",
                }),
                Some(root),
            )
            .await
            .unwrap_err();
        assert!(
            second_err.message.contains("already being delivered"),
            "unexpected in-flight duplicate error: {}",
            second_err.message
        );

        let _ = release_tx.send(());
        first.await.unwrap().unwrap();

        // After first resolution settles, another attempt is also rejected.
        let third_err = h
            .service
            .resolve_approval(
                &guest,
                &json!({
                    "sessionId": sid,
                    "turnId": "turn-1",
                    "requestId": "apr-race",
                    "commandId": "guest-op-late",
                    "decision": "accept",
                }),
                Some(root),
            )
            .await
            .unwrap_err();
        assert!(
            third_err.message.contains("stale or already resolved"),
            "unexpected post-resolution error: {}",
            third_err.message
        );
        assert_eq!(*calls.borrow(), 1, "adapter.resolve_approval must run strictly once");
        h.service.close_all().await.unwrap();
    });
}

#[test]
fn non_shared_folder_home_dir_and_ordinary_second_window_are_rejected() {
    run(async {
        let h = create_service_harness(HarnessOptions::default());
        let (owner, _) = create_sender(900);
        let (other_ui, _) = create_sender(901);
        let (guest, _) = create_sender(999);

        let shared_root = "/workspace/shared";
        let private_root = "/workspace/private";
        let prefix_collision_root = "/workspace/shared-secret";
        let home = crate::platform::paths::home_dir();
        let home_str = home.to_string_lossy().into_owned();

        // Even if someone passes `$HOME` into register_remote_guest, `$HOME` is filtered out.
        h.service
            .register_remote_guest(999, vec![shared_root.to_owned(), home_str.clone()]);

        let shared_sid = h
            .service
            .create_session(&owner, &json!({"runtimeId": "codex"}), shared_root)
            .await
            .unwrap()["session"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let private_sid = h
            .service
            .create_session(&owner, &json!({"runtimeId": "codex"}), private_root)
            .await
            .unwrap()["session"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let collision_sid = h
            .service
            .create_session(&owner, &json!({"runtimeId": "codex"}), prefix_collision_root)
            .await
            .unwrap()["session"]["id"]
            .as_str()
            .unwrap()
            .to_owned();

        // 1. Ordinary second UI window is STILL rejected from Owner's shared session.
        let other_err = h
            .service
            .attach_session(&other_ui, &json!({"sessionId": shared_sid}), shared_root)
            .unwrap_err();
        assert_eq!(other_err.code.as_deref(), Some("SESSION_UNAUTHORIZED"));

        // 2. Guest is rejected from non-shared private folder.
        let priv_err = h
            .service
            .attach_session(&guest, &json!({"sessionId": private_sid}), private_root)
            .unwrap_err();
        assert_eq!(priv_err.code.as_deref(), Some("SESSION_UNAUTHORIZED"));

        // 3. Guest is rejected from string-prefix colliding sibling folder.
        let coll_err = h
            .service
            .attach_session(
                &guest,
                &json!({"sessionId": collision_sid}),
                prefix_collision_root,
            )
            .unwrap_err();
        assert_eq!(coll_err.code.as_deref(), Some("SESSION_UNAUTHORIZED"));

        // 4. Guest is rejected from `$HOME` session.
        if !home_str.is_empty() {
            let home_sid = h
                .service
                .create_session(&owner, &json!({"runtimeId": "codex"}), &home_str)
                .await
                .unwrap()["session"]["id"]
                .as_str()
                .unwrap()
                .to_owned();
            let home_err = h
                .service
                .attach_session(&guest, &json!({"sessionId": home_sid}), &home_str)
                .unwrap_err();
            assert_eq!(home_err.code.as_deref(), Some("SESSION_UNAUTHORIZED"));
        }

        // 5. Dynamic revocation removes guest access immediately.
        assert!(
            h.service
                .replay(
                    &guest,
                    &json!({"sessionId": shared_sid, "afterSequence": 0}),
                    Some(shared_root)
                )
                .is_ok()
        );
        h.service.register_remote_guest(999, Vec::<String>::new());
        let revoked_err = h
            .service
            .replay(
                &guest,
                &json!({"sessionId": shared_sid, "afterSequence": 0}),
                Some(shared_root),
            )
            .unwrap_err();
        assert_eq!(revoked_err.code.as_deref(), Some("SESSION_UNAUTHORIZED"));

        h.service.close_all().await.unwrap();
    });
}

#[test]
fn symmetric_guest_access_for_remote_owned_session_and_guest_close_detaches_without_killing() {
    run(async {
        let h = create_service_harness(HarnessOptions::default());
        let (local_ui, local_frames) = create_sender(900);
        let (remote_proxy, proxy_frames) = create_sender(999);
        let root = "/workspace/shared";

        h.service
            .register_remote_guest(999, vec![root.to_owned()]);

        // Remote proxy creates a session -> owner_id == 999, marked sandboxed,
        // and adapter receives `sandbox_folder_root == Some(root)`.
        let created = h
            .service
            .create_session(&remote_proxy, &json!({"runtimeId": "codex"}), root)
            .await
            .unwrap();
        let sid = created["session"]["id"].as_str().unwrap().to_owned();
        assert_eq!(
            h.adapter(0).options.sandbox_folder_root,
            Some(std::path::PathBuf::from(root)),
            "remote-initiated sessions MUST pass sandbox_folder_root to the runtime adapter"
        );
        // Remote guest CAN submit turns on a sandboxed remote-initiated session!
        let emit_remote = h.adapter(0).emitter();
        h.adapter(0).once("startTurn", move |_| {
            emit_remote(native("turn.started", "turn-r0", json!({})));
            emit_remote(native("turn.completed", "turn-r0", json!({})));
            Box::pin(async { Ok(json!({"turnId": "turn-r0"})) })
        });
        h.service
            .start_turn(
                &remote_proxy,
                &json!({"sessionId": sid, "commandId": "op-r0", "prompt": "from machine B sandboxed"}),
                Some(root),
            )
            .await
            .unwrap();
        settle().await;
        let proxy_sub = h
            .service
            .attach_session(&remote_proxy, &json!({"sessionId": sid}), root)
            .unwrap();
        h.service
            .acknowledge_session(&remote_proxy, &ack_request(&sid, &proxy_sub), root)
            .unwrap();

        // Local UI opens and subscribes to that remote-owned session symmetrically as Guest!
        let opened = h
            .service
            .open_session(
                &local_ui,
                &json!({"sessionId": sid, "runtimeId": "codex"}),
                root,
            )
            .await
            .unwrap();
        assert_eq!(opened["status"], "opened");

        let local_sub = h
            .service
            .attach_session(&local_ui, &json!({"sessionId": sid}), root)
            .unwrap();
        h.service
            .acknowledge_session(&local_ui, &ack_request(&sid, &local_sub), root)
            .unwrap();

        local_frames.borrow_mut().clear();
        proxy_frames.borrow_mut().clear();
        let emit = h.adapter(0).emitter();
        h.adapter(0).once("startTurn", move |_| {
            emit(native("turn.started", "turn-sym", json!({})));
            Box::pin(async { Ok(json!({"turnId": "turn-sym"})) })
        });
        h.service
            .start_turn(
                &local_ui,
                &json!({"sessionId": sid, "commandId": "op-local", "prompt": "hi from A"}),
                Some(root),
            )
            .await
            .unwrap();
        settle().await;
        assert!(!local_frames.borrow().is_empty());
        assert!(!proxy_frames.borrow().is_empty());

        // Local UI (Guest) calling close_session detaches its feed without closing remote_proxy's live session!
        let closed = h
            .service
            .close_session(&local_ui, &json!({"sessionId": sid}), Some(root))
            .await
            .unwrap();
        assert_eq!(closed["closed"], false);
        assert_eq!(closed["detached"], true);

        // Remote proxy's session is still alive and receives events!
        local_frames.borrow_mut().clear();
        proxy_frames.borrow_mut().clear();
        h.adapter(0).emitter()(native(
            "turn.completed",
            "turn-sym",
            json!({}),
        ));
        settle().await;
        assert!(local_frames.borrow().is_empty());
        assert!(!proxy_frames.borrow().is_empty());

        h.service.close_all().await.unwrap();
    });
}

#[test]
fn session_status_observer_tracks_lifecycle_and_monotonic_revisions() {
    use crate::agent::host::{HostSessionState, SessionStatusObservation};

    run(async {
        let h = create_service_harness(HarnessOptions {
            capabilities: Some(json!({
                "structuredQuestions": true,
                "interactiveApprovals": true,
            })),
            ..HarnessOptions::default()
        });
        let (owner, _) = create_sender(404);
        let root = "/workspace/shared-status";

        let observed: Rc<RefCell<Vec<SessionStatusObservation>>> = Rc::new(RefCell::new(Vec::new()));
        let observed_ref = observed.clone();
        h.service.on_session_status(Rc::new(move |obs| {
            observed_ref.borrow_mut().push(obs);
        }));

        // 1. Creating an untouched draft emits nothing and is excluded from snapshot.
        let created = h
            .service
            .create_session(&owner, &json!({"runtimeId": "codex"}), root)
            .await
            .unwrap();
        let sid = created["session"]["id"].as_str().unwrap().to_owned();
        settle().await;
        assert!(observed.borrow().is_empty());
        assert!(h.service.snapshot_session_statuses().is_empty());

        // 2. Starting a turn -> Running.
        let emit = h.adapter(0).emitter();
        h.adapter(0).once("startTurn", move |_| {
            emit(native("turn.started", "turn-s", json!({})));
            Box::pin(async { Ok(json!({"turnId": "turn-s"})) })
        });
        h.service
            .start_turn(
                &owner,
                &json!({"sessionId": sid, "commandId": "op-s1", "prompt": "go"}),
                Some(root),
            )
            .await
            .unwrap();
        settle().await;
        assert!(
            observed
                .borrow()
                .iter()
                .any(|o| o.session_id == sid && o.state == HostSessionState::Running && o.owner_window_id == 404)
        );

        // 3. Approval requested -> NeedsApproval, reflected in snapshot.
        h.adapter(0).emitter()(native(
            "approval.requested",
            "turn-s",
            json!({
                "requestId": "apr-s1",
                "kind": "command",
                "title": "Run tool",
                "command": "echo hi",
                "availableDecisions": ["accept", "decline"],
            }),
        ));
        settle().await;
        assert_eq!(
            observed.borrow().last().unwrap().state,
            HostSessionState::NeedsApproval
        );
        let snap = h.service.snapshot_session_statuses();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].session_id, sid);
        assert_eq!(snap[0].workspace_root, root);
        assert_eq!(snap[0].state, HostSessionState::NeedsApproval);

        // 4. Resolve approval -> Running, then question -> NeedsAnswer.
        h.service
            .resolve_approval(
                &owner,
                &json!({
                    "sessionId": sid,
                    "turnId": "turn-s",
                    "requestId": "apr-s1",
                    "decision": "accept",
                    "commandId": "op-a1",
                }),
                Some(root),
            )
            .await
            .unwrap();
        h.adapter(0).emitter()(native(
            "approval.resolved",
            "turn-s",
            json!({"requestId": "apr-s1", "decision": "accept"}),
        ));
        settle().await;
        h.adapter(0).emitter()(native(
            "question.requested",
            "turn-s",
            json!({
                "requestId": "q-s1",
                "title": "Choice",
                "questions": [{
                    "id": "q1",
                    "prompt": "Proceed?",
                    "options": [{"label": "Yes", "value": "yes"}],
                }],
            }),
        ));
        settle().await;
        assert_eq!(
            observed.borrow().last().unwrap().state,
            HostSessionState::NeedsAnswer
        );

        // 5. Resolve question & turn completes -> Finished.
        h.service
            .resolve_question(
                &owner,
                &json!({
                    "sessionId": sid,
                    "turnId": "turn-s",
                    "requestId": "q-s1",
                    "answers": [["yes"]],
                    "commandId": "op-q1",
                }),
                Some(root),
            )
            .await
            .unwrap();
        h.adapter(0).emitter()(native(
            "question.resolved",
            "turn-s",
            json!({"requestId": "q-s1"}),
        ));
        h.adapter(0).emitter()(native("turn.completed", "turn-s", json!({})));
        settle().await;
        assert_eq!(
            observed.borrow().last().unwrap().state,
            HostSessionState::Finished
        );

        // 6. Closing the session emits Closed with strictly larger revision and clears snapshot.
        h.service
            .close_session(&owner, &json!({"sessionId": sid}), Some(root))
            .await
            .unwrap();
        settle().await;
        assert_eq!(
            observed.borrow().last().unwrap().state,
            HostSessionState::Closed
        );
        assert!(h.service.snapshot_session_statuses().is_empty());

        // Revisions across distinct state observations must be monotonically non-decreasing,
        // and the final Closed revision must strictly exceed the previous observation.
        let list = observed.borrow();
        for pair in list.windows(2) {
            assert!(
                pair[1].revision >= pair[0].revision,
                "revision went backwards: {} -> {}",
                pair[0].revision,
                pair[1].revision
            );
        }
        assert!(list.last().unwrap().revision > list[list.len() - 2].revision);
    });
}

#[cfg(target_os = "macos")]
#[test]
fn sandboxed_agent_spawner_confines_child_process_to_shared_folder() {
    use crate::agent::transports::jsonl_rpc_connection::{
        ConnectionOptions, sandboxed_agent_spawner,
    };
    use tokio::io::AsyncReadExt;

    run(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().canonicalize().unwrap_or_else(|_| dir.path().to_path_buf());
        let spawner = sandboxed_agent_spawner("codex", root.clone())
            .expect("macOS seatbelt sandbox must be available");

        // 1. Inside shared folder write succeeds AND SSL_CERT_FILE is injected for TLS CLIs.
        let mut ok_proc = spawner(&ConnectionOptions {
            executable_path: std::path::PathBuf::from("/bin/sh"),
            args: vec![
                "-c".into(),
                "echo ok > inside.txt && printf '%s' \"$SSL_CERT_FILE\"".into(),
            ],
            cwd: root.clone(),
            ..ConnectionOptions::default()
        })
        .expect("sandboxed shell spawn");
        let mut stdout = String::new();
        ok_proc.stdout.read_to_string(&mut stdout).await.unwrap();
        let (code, _, _) = ok_proc.exit.await;
        assert_eq!(code, Some(0));
        assert_eq!(std::fs::read_to_string(root.join("inside.txt")).unwrap().trim(), "ok");
        assert!(!stdout.trim().is_empty(), "SSL_CERT_FILE should be set on macOS");

        // 2. Reading ~/.ssh and writing outside shared folder MUST be denied by Seatbelt!
        let denied_proc = spawner(&ConnectionOptions {
            executable_path: std::path::PathBuf::from("/bin/sh"),
            args: vec![
                "-c".into(),
                "ls \"$HOME/.ssh\" >/dev/null 2>&1 || touch \"$HOME/.po-sandbox-escape-test\" >/dev/null 2>&1".into(),
            ],
            cwd: root.clone(),
            ..ConnectionOptions::default()
        })
        .expect("sandboxed escape test spawn");
        let (code, _, _) = denied_proc.exit.await;
        assert_ne!(code, Some(0), "sandboxed child must NOT read ~/.ssh or write to $HOME");
    });
}

#[test]
fn a_conversation_started_for_another_computer_reopens_sandboxed_for_everyone() {
    run(async {
        let h = create_service_harness(HarnessOptions::default());
        let (local_ui, _local_frames) = create_sender(900);
        let (remote_proxy, _proxy_frames) = create_sender(999);
        let root = "/workspace/shared";
        h.service
            .register_remote_guest(999, vec![root.to_owned()]);

        let created = h
            .service
            .create_session(&remote_proxy, &json!({"runtimeId": "codex"}), root)
            .await
            .unwrap();
        let sid = created["session"]["id"].as_str().unwrap().to_owned();
        settle().await;

        // The native process ends (as after a restart); this computer's own
        // window reopens the conversation: still sandboxed, so the other
        // computer keeps sending turns.
        h.adapter(0)
            .exit(json!({"expected": false, "diagnostics": "restart"}));
        settle().await;
        h.service
            .close_sessions_for_window(999)
            .await
            .unwrap();
        settle().await;
        assert!(
            h.persistence
                .saves
                .borrow()
                .iter()
                .any(|(record, _)| record["sessionId"] == sid.as_str()
                    && record["sandboxed"] == json!(true)),
            "the conversation record remembers that it was started sandboxed"
        );
        let resumed = h
            .service
            .resume_session(&local_ui, &json!({"sessionId": sid}), root)
            .await
            .unwrap();
        assert_eq!(resumed["session"]["id"], sid.as_str());
        assert_eq!(
            h.last_adapter().options.sandbox_folder_root,
            Some(std::path::PathBuf::from(root)),
            "a conversation started for another computer reopens sandboxed"
        );

        // A conversation this computer started itself, reopened on behalf of
        // the other computer, starts sandboxed too.
        let own = h
            .service
            .create_session(&local_ui, &json!({"runtimeId": "codex"}), root)
            .await
            .unwrap();
        let own_id = own["session"]["id"].as_str().unwrap().to_owned();
        assert_eq!(h.last_adapter().options.sandbox_folder_root, None);
        settle().await;
        h.last_adapter()
            .exit(json!({"expected": false, "diagnostics": "restart"}));
        settle().await;
        h.service.close_sessions_for_window(900).await.unwrap();
        settle().await;
        h.service
            .resume_session(&remote_proxy, &json!({"sessionId": own_id}), root)
            .await
            .unwrap();
        assert_eq!(
            h.last_adapter().options.sandbox_folder_root,
            Some(std::path::PathBuf::from(root)),
            "anything reopened for another computer starts sandboxed"
        );
    });
}
