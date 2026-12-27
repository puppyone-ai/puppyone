//! Two authenticated endpoints of the production personal Host. Only the CLI
//! is simulated; the peer traverses SSH and the local client uses Channel 1.
use super::*;
use crate::agent::contract::session_port::{FollowedDisplay, MachineKind};
use po_client::server_access::agent_session::server::Channel1Handler;
use po_server_runtime::testing::fake_with_handler;
use po_client::server_access::agent::AgentClient;
use std::time::{Duration, Instant};

fn pair(engine: &AgentEngineHandle, root: &Path) -> ([AgentClient; 2], Arc<AgentSessionService>) {
    let (local, remote) = channel_services(
        engine.clone(),
        None,
        RemoteTurns::PersonalOwner,
        CatalogRevision::default(),
    );
    clients(root, local, remote)
}

fn clients(
    root: &Path,
    local: AgentSessionService,
    remote: AgentSessionService,
) -> ([AgentClient; 2], Arc<AgentSessionService>) {
    let local_root = root.to_path_buf();
    let local = AgentClient::duplex_service(
        Arc::new(local),
        root.to_string_lossy().into_owned(),
        Arc::new(move |_| Some(local_root.clone())),
        MachineKind::Local,
        Some(root.to_string_lossy().into_owned()),
    );
    let remote = Arc::new(remote);
    let peers = ServerConnections::new(fake_with_handler(root.to_path_buf(), Some(remote.clone())));
    (
        [
            local,
            AgentClient::remote_ssh(peers, FOLDER.into(), "peer".into()),
        ],
        remote,
    )
}

fn prompt(sid: &str, id: &str, text: &str) -> SubmitTurn {
    SubmitTurn {
        session_id: Some(sid.into()),
        provider_id: Some("codex".into()),
        request_id: id.into(),
        parts: vec![InputPart::Text { text: text.into() }],
        ..Default::default()
    }
}

fn wait_until(label: &str, mut condition: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(6);
    while !condition() {
        assert!(Instant::now() < until, "timed out: {label}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn answers(tab: &AgentClient, sid: &str) -> Vec<String> {
    // With a wake listener this reads only the client replica. No GetRuns
    // poll or user refresh is allowed to conceal a missing notification.
    let mut display = FollowedDisplay::default();
    display.apply(tab.read_display(Some(sid), 0).unwrap());
    display
        .display
        .messages
        .iter()
        .filter(|m| m.role == "assistant")
        .map(|m| m.text.clone())
        .collect()
}

fn recorded(root: &Path, db: &Path) -> String {
    let engine = start_recording_engine(db.to_owned(), false);
    let first = send_turn(&local_port(&engine, root), "first", None, "First");
    assert_eq!(first.state, DurableRunState::Succeeded);
    runtime().block_on(engine.shutdown());
    first.session_id
}

#[test]
fn personal_directory_shares_groups_without_changing_the_saved_execution_root() {
    use crate::agent::contract::chat_directory::{ProjectEdit, ProjectKind};
    use crate::agent::storage::chat_record_store::ChatRecordStore;
    let (_tmp, home, db) = restartable_server_dirs();
    let child = home.join("nested").join("project");
    let outside = home.with_file_name("project-sibling");
    std::fs::create_dir_all(&child).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let sid = recorded(&child, &db);
    let private = recorded(&outside, &db);
    #[cfg(unix)]
    let redirected = {
        let root = home.join("changed");
        std::fs::create_dir(&root).unwrap();
        let id = recorded(&root, &db);
        std::fs::rename(&root, home.join("original")).unwrap();
        std::os::unix::fs::symlink(&outside, &root).unwrap();
        id
    };
    let calls = Sandboxes::default();
    let engine = start_observed_engine(db.clone(), false, calls.clone());
    let store = ChatRecordStore::open(db.clone());
    let (local, remote) = channel_services(
        engine.clone(),
        None,
        RemoteTurns::PersonalOwner,
        CatalogRevision::default(),
    );
    let ([owner, peer], service) = clients(
        &home,
        local.with_fixture_directory(store.clone(), home.clone()),
        remote.with_fixture_directory(store, home.clone()),
    );
    let (index, watch) = owner.projects_for_test(vec![]).unwrap();
    let (first, _) = peer.projects_for_test(vec![]).unwrap();
    assert_eq!(first.sessions.len(), 1);
    assert_eq!(first.sessions[0].id, sid);
    assert_eq!(first.projects[0].kind, ProjectKind::Workspace);
    assert_eq!(
        first.sessions[0].project_id,
        index
            .sessions
            .iter()
            .find(|s| s.id == sid)
            .unwrap()
            .project_id
    );
    let wire = serde_json::to_string(&first).unwrap();
    assert!(!wire.contains(&private) && !wire.contains("nested"));
    assert!(
        peer.projects_for_test(vec![ProjectEdit::Assign {
            session: private.clone(),
            project: None
        }])
        .is_err()
    );
    assert!(service.session_root(Some(home.clone()), &private).is_err());
    #[cfg(unix)]
    assert!(
        service
            .session_root(Some(home.clone()), &redirected)
            .is_err()
    );
    use po_client::server_access::agent_session::protocol::AgentSessionRequest;
    let folder_peer = AgentClient::remote_ssh(
        ServerConnections::new(fake_with_handler(child.clone(), Some(service.clone()))),
        FOLDER.into(),
        "folder".into(),
    );
    let (single, _) = folder_peer.projects_for_test(vec![]).unwrap();
    assert!(single.is_single_folder());
    assert_eq!(single.sessions.len(), 1);
    assert_eq!(single.sessions[0].id, sid);
    assert_eq!(
        single.sessions[0].project_id.as_ref(),
        Some(&single.projects[0].id)
    );
    assert!(!serde_json::to_string(&single).unwrap().contains("nested"));
    assert!(service.project_changes(Some(&child)).is_none());
    assert!(
        folder_peer
            .projects_for_test(vec![ProjectEdit::Create {
                id: uuid::Uuid::new_v4().to_string(),
                name: "Denied".into(),
            }])
            .is_err()
    );
    assert!(
        service
            .handle_with_root(
                FOLDER,
                None,
                AgentSessionRequest::ProjectDirectory {
                    edits: vec![],
                    offset: 0,
                    revision: String::new(),
                }
            )
            .is_err()
    );
    assert!(
        service
            .handle_with_root(
                FOLDER,
                Some(home.clone()),
                AgentSessionRequest::LocalDirectory {
                    edits: vec![],
                    after: 0
                },
            )
            .is_err()
    );
    // A history browser is not yet bound to any tab. The typed session ID
    // still has to select the recorded child workspace, never the home root.
    assert_eq!(peer.get_runs(&sid).unwrap().len(), 1);
    assert!(peer.get_runs(&private).is_err());
    let id = uuid::Uuid::new_v4().to_string();
    peer.projects_for_test(vec![
        ProjectEdit::Create {
            id: id.clone(),
            name: "Alpha".into(),
        },
        ProjectEdit::Assign {
            session: sid.clone(),
            project: Some(id.clone()),
        },
    ])
    .unwrap();
    // The full directory's edit changed neither this grant's revision nor its label.
    assert_eq!(folder_peer.projects_for_test(vec![]).unwrap().0, single);
    wait_until("owner receives the directory push", || {
        watch.has_changed().unwrap()
    });
    assert_eq!(
        owner
            .projects_for_test(vec![])
            .unwrap()
            .0
            .sessions
            .iter()
            .find(|s| s.id == sid)
            .unwrap()
            .project_id
            .as_ref(),
        Some(&id)
    );
    owner
        .projects_for_test(vec![ProjectEdit::Rename {
            id: id.clone(),
            name: "Beta".into(),
        }])
        .unwrap();
    assert!(
        peer.projects_for_test(vec![])
            .unwrap()
            .0
            .projects
            .iter()
            .any(|g| g.name == "Beta")
    );
    assert!(calls.lock().unwrap().is_empty());
    let local = local_port(&engine, &child);
    peer.open_saved_session(&sid, Some("codex")).unwrap();
    assert_eq!(peer.get_runs(&sid).unwrap().len(), 1);
    let reply = send_turn(&peer, "continue", Some(sid.clone()), "Second");
    assert_eq!(reply.state, DurableRunState::Succeeded, "{reply:?}");
    assert_eq!(local.get_runs(&sid).unwrap().len(), 2);
    let (restored, _) = owner.projects_for_test(vec![ProjectEdit::Remove { id }]).unwrap();
    assert_eq!(
        restored
            .sessions
            .iter()
            .find(|s| s.id == sid)
            .unwrap()
            .project_id,
        first.sessions[0].project_id
    );
    assert_eq!(calls.lock().unwrap().len(), 1);
    runtime().block_on(engine.shutdown());
}

#[test]
fn either_owner_can_read_first_then_each_can_continue_the_same_record_after_restart() {
    for (read, write) in [(0, 1), (1, 0), (0, 0), (1, 1)] {
        let (_tmp, root, db) = restartable_server_dirs();
        let sid = recorded(&root, &db);
        let calls = Sandboxes::default();
        let engine = start_observed_engine(db, false, calls.clone());
        let (tabs, _) = pair(&engine, &root);
        for index in [read, 1 - read] {
            tabs[index].open_saved_session(&sid, Some("codex")).unwrap();
            assert_eq!(tabs[index].get_runs(&sid).unwrap().len(), 1);
        }
        assert!(calls.lock().unwrap().is_empty());
        for (n, (index, text)) in [(write, "Second"), (1 - write, "Third"), (write, "Fourth")]
            .into_iter()
            .enumerate()
        {
            let run = send_turn(&tabs[index], text, Some(sid.clone()), text);
            assert_eq!(
                run.state,
                DurableRunState::Succeeded,
                "{read} -> {write}: {run:?}"
            );
            assert_eq!(run.session_id, sid);
            assert_eq!(run.provider_id.as_deref(), Some("codex"));
            assert_eq!(run.assistant_text, format!("Answer to {text}"));
            let history = tabs[1 - index].get_runs(&sid).unwrap();
            assert_eq!(history.len(), n + 2, "{history:?}");
            assert_eq!(history.last().unwrap().id, run.id);
            assert_eq!(calls.lock().unwrap().len(), n + 1);
        }
        let denied = tabs[1 - read]
            .archive_session(sid.clone(), true, false)
            .unwrap_err();
        assert!(
            denied.message.contains("owned by another window"),
            "{denied:?}"
        );
        runtime().block_on(engine.shutdown());
    }
}

#[test]
fn concurrent_cold_opens_and_replays_share_one_admission_without_changing_provider() {
    let (_tmp, root, db) = restartable_server_dirs();
    let sid = recorded(&root, &db);
    let calls = Sandboxes::default();
    let engine = start_observed_engine(db, false, calls.clone());
    let (tabs, _) = pair(&engine, &root);
    let barrier = std::sync::Barrier::new(2);
    let [first, second] = std::thread::scope(|scope| {
        tabs.each_ref()
            .map(|tab| {
                scope.spawn(|| {
                    tab.open_saved_session(&sid, Some("codex")).unwrap();
                    barrier.wait();
                    tab.submit(prompt(&sid, "same", "Execute once")).unwrap()
                })
            })
            .map(|task| task.join().unwrap())
    });
    assert_eq!(first.id, second.id);
    let replay = send_turn(&tabs[1], "same", Some(sid.clone()), "Execute once");
    assert_eq!(replay.state, DurableRunState::Succeeded, "{replay:?}");
    assert_eq!(first.id, replay.id);
    assert_eq!(
        tabs[0]
            .submit(prompt(&sid, "same", "Different"))
            .unwrap_err()
            .code,
        SessionPortErrorCode::Conflict
    );
    let mut wrong = prompt(&sid, "foreign", "Do not send");
    wrong.provider_id = Some("claude".into());
    assert_eq!(
        tabs[1].submit(wrong).unwrap_err().code,
        SessionPortErrorCode::Conflict
    );
    assert_eq!(*calls.lock().unwrap(), vec![None]);
    runtime().block_on(engine.shutdown());
}

#[test]
fn other_views_discover_new_runs_show_failures_and_catch_up_after_detach() {
    let (_tmp, root, db) = restartable_server_dirs();
    let engine = start_recording_engine(db, false);
    let ([local, peer], remote) = pair(&engine, &root);
    // A second SSH client, not a clone sharing the first one's display or socket.
    let phone = AgentClient::remote_ssh(
        ServerConnections::new(fake_with_handler(root.clone(), Some(remote))),
        FOLDER.into(),
        "phone".into(),
    );
    local.select_provider("codex");
    let sid = send_turn(&local, "a", None, "A").session_id;
    let off = phone.subscribe_wake(Arc::new(|| {})).unwrap();
    phone.open_saved_session(&sid, Some("codex")).unwrap();
    let detach = local.subscribe_wake(Arc::new(|| {})).unwrap();
    let leave = peer.subscribe_wake(Arc::new(|| {})).unwrap();
    peer.open_saved_session(&sid, Some("codex")).unwrap();
    send_turn(&peer, "b", Some(sid.clone()), "B");
    wait_until("local and second SSH connection observe B", || {
        [&local, &phone]
            .iter()
            .all(|tab| answers(tab, &sid) == ["Answer to A", "Answer to B"])
    });
    send_turn(&local, "c", Some(sid.clone()), "C");
    wait_until("peer observes C", || answers(&peer, &sid).len() == 3);
    leave();
    peer.close_session();
    send_turn(&phone, "d", Some(sid.clone()), "D");
    wait_until("leaving one SSH view does not detach the other", || {
        answers(&local, &sid).len() == 4 && answers(&phone, &sid).len() == 4
    });
    let rejoin = peer.subscribe_wake(Arc::new(|| {})).unwrap();
    wait_until("peer reconciles missed turn", || {
        answers(&peer, &sid)
            .last()
            .is_some_and(|s| s == "Answer to D")
    });
    let failed = send_turn(
        &peer,
        "e",
        Some(sid.clone()),
        "fail with: service unavailable",
    );
    assert_eq!(failed.state, DurableRunState::Failed);
    wait_until("failure reaches both other views", || {
        [&local, &phone].iter().all(|tab| {
            tab.status(Some(&sid)).exceptional_message.as_deref() == Some("service unavailable")
        })
    });
    off();
    detach();
    rejoin();
    runtime().block_on(engine.shutdown());
}

#[test]
fn ordinary_submits_queue_instead_of_steering_and_controls_do_not_wait_behind_them() {
    let (_tmp, root, db) = restartable_server_dirs();
    let calls = Sandboxes::default();
    let engine = start_observed_engine(db, false, calls.clone());
    let ([local, peer], _) = pair(&engine, &root);
    local.select_provider("codex");
    let sid = send_turn(&local, "a", None, "A").session_id;
    peer.open_saved_session(&sid, Some("codex")).unwrap();
    assert!(local.discover(false).unwrap().supports_queue);
    assert!(peer.discover(false).unwrap().supports_queue);
    let detach = local.subscribe_wake(Arc::new(|| {})).unwrap();
    let leave = peer.subscribe_wake(Arc::new(|| {})).unwrap();
    let active = local.submit(prompt(&sid, "long", "endless")).unwrap();
    let b = peer.submit(prompt(&sid, "b", "B")).unwrap();
    let c = local.submit(prompt(&sid, "c", "C")).unwrap();
    let cancelled = peer.submit(prompt(&sid, "d", "D")).unwrap();
    for run in [&b, &c, &cancelled] {
        assert_eq!(run.state, DurableRunState::Queued, "{run:?}");
    }
    assert_eq!(calls.lock().unwrap().len(), 2);
    for (index, tab) in [&local, &peer].into_iter().enumerate() {
        let start = Instant::now();
        wait_until(
            "both replicas retain the same running target and ordered queue",
            || {
                let mut display = FollowedDisplay::default();
                display.apply(tab.read_display(Some(&sid), 0).unwrap());
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "tab {index}: current {:?} expected {}, messages {:?}, turns {:?}",
                    display.display.running_turn(),
                    active.id,
                    display
                        .display
                        .messages
                        .iter()
                        .map(|m| (&m.text, &m.delivery_status))
                        .collect::<Vec<_>>(),
                    display
                        .display
                        .turns
                        .iter()
                        .map(|t| (&t.id, &t.status))
                        .collect::<Vec<_>>()
                );
                display.display.running_turn() == Some(active.id.as_str())
                    && display
                        .display
                        .messages
                        .iter()
                        .filter(|m| m.delivery_status.as_deref() == Some("queued"))
                        .map(|m| m.text.as_str())
                        .collect::<Vec<_>>()
                        == ["B", "C", "D"]
                    && display
                        .display
                        .turns
                        .iter()
                        .filter(|t| t.status == "running")
                        .count()
                        == 1
            },
        );
    }
    local
        .control(&cancelled.id, SessionControlAction::Stop)
        .unwrap();
    wait_until("cancel only D", || {
        peer.get_runs(&sid)
            .unwrap()
            .iter()
            .any(|r| r.id == cancelled.id && r.state == DurableRunState::Stopped)
    });
    assert_eq!(calls.lock().unwrap().len(), 2);
    peer.control(&active.id, SessionControlAction::Stop)
        .unwrap();
    wait_until("queue drains", || calls.lock().unwrap().len() == 4);
    wait_until("C completed", || {
        peer.get_runs(&sid)
            .unwrap()
            .iter()
            .any(|r| r.id == c.id && r.state == DurableRunState::Succeeded)
    });
    let runs = local.get_runs(&sid).unwrap();
    assert_eq!(
        runs.iter()
            .map(|run| run.request_id.as_str())
            .collect::<Vec<_>>(),
        ["a", "long", "b", "c", "d"]
    );
    assert_eq!(runs[2].assistant_text, "Answer to B");
    assert_eq!(runs[3].assistant_text, "Answer to C");
    let e = send_turn(&local, "e", Some(sid.clone()), "E");
    assert_eq!(
        peer.get_runs(&sid).unwrap().last().unwrap().id,
        e.id,
        "cancelled D stays before E"
    );
    detach();
    leave();
    runtime().block_on(engine.shutdown());
}

#[test]
fn distinct_simultaneous_messages_share_one_bounded_queue_and_replays_do_not_consume_slots() {
    use crate::agent::application::turn::agent_turn_queue::MAX_QUEUED_TURNS;
    let (_tmp, root, db) = restartable_server_dirs();
    let calls = Sandboxes::default();
    let engine = start_observed_engine(db, false, calls.clone());
    let (tabs, _) = pair(&engine, &root);
    tabs[0].select_provider("codex");
    let sid = send_turn(&tabs[0], "a", None, "A").session_id;
    tabs[1].open_saved_session(&sid, Some("codex")).unwrap();
    let live = tabs[0].submit(prompt(&sid, "active", "endless")).unwrap();
    let gate = std::sync::Barrier::new(2);
    let concurrent = std::thread::scope(|scope| {
        [0, 1]
            .map(|i| {
                let (tab, gate, sid) = (&tabs[i], &gate, &sid);
                scope.spawn(move || {
                    gate.wait();
                    tab.submit(prompt(sid, &format!("q{i}"), "same text"))
                        .unwrap()
                })
            })
            .map(|task| task.join().unwrap())
    });
    assert_ne!(concurrent[0].id, concurrent[1].id);
    assert!(
        concurrent
            .iter()
            .all(|r| r.state == DurableRunState::Queued)
    );
    let order = |tab: &AgentClient| {
        tab.get_runs(&sid)
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&tabs[0]), order(&tabs[1]));
    for i in 2..MAX_QUEUED_TURNS {
        let run = tabs[i % 2]
            .submit(prompt(&sid, &format!("q{i}"), "same text"))
            .unwrap();
        assert_eq!(run.state, DurableRunState::Queued);
    }
    let replay = tabs[1].submit(prompt(&sid, "q0", "same text")).unwrap();
    assert_eq!(replay.id, concurrent[0].id);
    let overflow = prompt(&sid, "overflow", "later");
    assert_eq!(
        tabs[0].submit(overflow.clone()).unwrap_err().code,
        SessionPortErrorCode::Conflict
    );
    assert_eq!(order(&tabs[1]).len(), MAX_QUEUED_TURNS + 2);
    tabs[0]
        .control(&concurrent[1].id, SessionControlAction::Stop)
        .unwrap();
    wait_until("a cancelled message releases one slot", || {
        tabs[1]
            .get_runs(&sid)
            .unwrap()
            .iter()
            .any(|r| r.id == concurrent[1].id && r.state == DurableRunState::Stopped)
    });
    assert_eq!(
        tabs[1].submit(overflow).unwrap().state,
        DurableRunState::Queued
    );
    assert_eq!(calls.lock().unwrap().len(), 2);
    tabs[1]
        .control(&live.id, SessionControlAction::Stop)
        .unwrap();
    wait_until("accepted turns only", || {
        calls.lock().unwrap().len() == MAX_QUEUED_TURNS + 2
    });
    wait_until("last request completed", || {
        tabs[0]
            .get_runs(&sid)
            .unwrap()
            .last()
            .is_some_and(|r| r.request_id == "overflow" && r.state == DurableRunState::Succeeded)
    });
    assert_eq!(order(&tabs[0]), order(&tabs[1]));
    runtime().block_on(engine.shutdown());
}

#[test]
fn a_local_and_remote_approval_race_has_one_winner_and_one_shared_result() {
    let (_tmp, root, _) = restartable_server_dirs();
    let driver = || {
        Arc::new(RuntimeAgentExecutor::new_local(Arc::new(
            MockDriver::new(true),
        )))
    };
    let (local, remote) = AgentSessionService::paired_owners(driver(), driver());
    let (tabs, _) = clients(&root, local, remote);
    tabs[0].select_provider("codex");
    let mut first = prompt("", "approval", "request approval");
    first.session_id = None;
    let run = tabs[0].submit(first).unwrap();
    assert_eq!(run.state, DurableRunState::WaitingApproval);
    let sid = &run.session_id;
    tabs[1].open_saved_session(sid, Some("codex")).unwrap();
    let listeners = tabs
        .each_ref()
        .map(|t| t.subscribe_wake(Arc::new(|| {})).unwrap());
    for tab in &tabs {
        wait_until("approval visible", || {
            tab.status(Some(sid)).waiting_approval
        });
    }
    let gate = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        [0, 1]
            .map(|i| {
                let (tab, gate, id) = (&tabs[i], &gate, &run.id);
                scope.spawn(move || {
                    gate.wait();
                    tab.control(
                        id,
                        SessionControlAction::ResolveApproval {
                            call_id: "call-approve-1".into(),
                            decision_id: format!("decision-{i}"),
                            allow: i == 0,
                            decision: None,
                        },
                    )
                })
            })
            .map(|task| task.join().unwrap())
    });
    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    assert_eq!(
        results.iter().find_map(|r| r.as_ref().err()).unwrap().code,
        SessionPortErrorCode::Conflict
    );
    let winner = results.into_iter().find_map(Result::ok).unwrap();
    for tab in &tabs {
        wait_until("both replicas retire the same approval", || {
            let status = tab.status(Some(sid));
            !status.waiting_approval && status.observed_run.is_some_and(|r| r.state == winner.state)
        });
    }
    for detach in listeners {
        detach();
    }
}

#[test]
fn revoking_a_peer_cancels_only_its_waiting_work_not_the_local_turn() {
    let (_tmp, root, db) = restartable_server_dirs();
    let calls = Sandboxes::default();
    let engine = start_observed_engine(db, false, calls.clone());
    let ([local, peer], remote) = pair(&engine, &root);
    let sid = send_turn(&local, "a", None, "A").session_id;
    peer.open_saved_session(&sid, Some("codex")).unwrap();
    let active = local.submit(prompt(&sid, "local", "endless")).unwrap();
    let pending = peer.submit(prompt(&sid, "peer", "B")).unwrap();
    assert_eq!(pending.state, DurableRunState::Queued);
    remote.revoke_remote(Some(FOLDER), None);
    wait_until("revoked work stopped", || {
        local
            .get_runs(&sid)
            .unwrap()
            .iter()
            .any(|r| r.id == pending.id && r.state == DurableRunState::Stopped)
    });
    assert!(
        local
            .get_runs(&sid)
            .unwrap()
            .iter()
            .any(|r| r.id == active.id && r.state == DurableRunState::Running && !r.stop_requested)
    );
    local
        .control(&active.id, SessionControlAction::Stop)
        .unwrap();
    assert_eq!(calls.lock().unwrap().len(), 2);
    runtime().block_on(engine.shutdown());
}
