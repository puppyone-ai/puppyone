use super::*;
use po_client::application::computers::access::ComputerAccess;
use po_contracts::agent::contract::session_port::{
    ProviderCapability, ProviderModelInfo, SessionPortError, SubmitTurn,
};
use po_server_runtime::testing::{ACCOUNT, FOLDER, Fake, agent_peer, fake};

fn choice(provider: &str) -> ServerAgentChoice {
    ServerAgentChoice {
        provider: provider.into(),
        model: None,
        effort: None,
        mode: None,
    }
}

struct Listener;
impl MobileEvents for Listener {
    fn changed(&self, _: Change) {}
}
impl ChatEvents for Listener {
    fn changed(&self) {}
}

fn phone(host: Arc<Fake>) -> Mobile {
    po_provider_catalog::install();
    let (broker, _browser) =
        auth::responding_account_fixture(Arc::new(|_| Err(auth::Error::Http(404))));
    auth::sign_in_again(&broker, ACCOUNT);
    let shared = Arc::new(Shared {
        personal_connections: Mutex::new(ComputerAccess::fixture(host)),
        deployment: po_client::application::deployment::DeploymentMonitor::fixture(
            po_client::cloud_access::account::deployment::DeploymentCapabilities::LEGACY,
        ),
        broker,
        events: Arc::new(Listener),
        places: Mutex::default(),
        files: Mutex::default(),
        agents: agents::AgentsCore::new(Pace::FAST),
    });
    Mobile { shared }
}

#[test]
fn personal_folder_is_scoped_to_the_login_and_does_not_implicitly_grant_agent_access() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.md"), "mobile note").unwrap();
    let host = fake(po_platform::platform::paths::canonical_user_path(dir.path()).unwrap());
    let mobile = phone(host.clone());
    let computers = runtime::get()
        .block_on(mobile.personal_computers())
        .unwrap();
    assert_eq!(computers.len(), 1);
    let grant = &computers[0].folders[0];
    assert_eq!(grant.id, FOLDER);
    assert!(grant.agent_admission.is_none());
    assert!(follow_personal_history(vec![grant.handle.clone()]).is_err());
    assert!(grant.handle.clone().agent_feed(false).is_err());
    assert!(
        grant
            .handle
            .clone()
            .open_chat(None, choice("codex"), Arc::new(Listener))
            .is_err()
    );
    assert!(host.tunnels.lock().unwrap().is_empty());
    let files = runtime::get()
        .block_on(grant.handle.clone().list_files(String::new()))
        .unwrap();
    assert_eq!(files[0].name, "note.md");
    let content = runtime::get()
        .block_on(grant.handle.clone().read_file("note.md".into()))
        .unwrap();
    assert!(matches!(content, FileContent::Text { text, .. } if text == "mobile note"));
    auth::sign_in_again(&mobile.shared.broker, ACCOUNT);
    assert!(
        runtime::get()
            .block_on(grant.handle.clone().list_files(String::new()))
            .is_err()
    );
}

#[test]
fn personal_folder_reports_unsupported_and_denial_without_requesting_flat_history() {
    use po_client::server_access::agent_session::{
        Channel1Handler,
        protocol::{AgentSessionRequest as Request, AgentSessionResponse as Response},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Peer(AtomicUsize);
    impl Channel1Handler for Peer {
        fn handle_with_root(
            &self,
            _: &str,
            _: Option<std::path::PathBuf>,
            request: Request,
        ) -> Result<Response, SessionPortError> {
            assert!(matches!(request, Request::ProjectDirectory { .. }));
            match self.0.fetch_add(1, Ordering::SeqCst) {
                0 => Err(SessionPortError::unsupported("no directory")),
                _ => Err(SessionPortError::permission_denied("denied")),
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(dir.path()).unwrap();
    let peer = Arc::new(Peer(AtomicUsize::new(0)));
    let mobile = phone(po_server_runtime::testing::fake_with_handler(
        root, Some(peer.clone()),
    ));
    let computers = runtime::get().block_on(mobile.personal_computers()).unwrap();
    let grant = &computers[0].folders[0];
    let feed = follow_personal_history(vec![grant.handle.clone()]).unwrap();
    let pending = history_event(&feed).unwrap().unwrap();
    assert_eq!(pending.folder, FOLDER);
    assert_eq!(Some(pending.admission), grant.agent_admission);
    assert!(!pending.loading);
    assert!(pending.issue.is_some_and(|s| !s.is_empty() && s != "no directory"));
    assert!(matches!(pending.change, PersonalHistoryChange::Unavailable));
    let denied = history_event(&feed).unwrap().unwrap();
    assert!(matches!(denied.change, PersonalHistoryChange::Denied));
    assert!(denied.issue.is_some());
    // An explicit denial does not trigger repeated unauthorized requests.
    assert!(history_event(&feed).unwrap().is_none());
    assert_eq!(peer.0.load(Ordering::SeqCst), 2);
}

fn history_event(feed: &ServerHistoryFeed) -> Result<Option<PersonalHistoryUpdate>, MobileError> {
    runtime::get().block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(8), feed.next_history())
            .await
            .expect("history subscription must make progress")
    })
}

#[test]
fn personal_history_stops_without_another_read_and_rechecks_the_signed_in_account() {
    let dir = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(dir.path()).unwrap();
    let host = agent_peer::fake_with_agent(root, Arc::new(Echo));
    let mobile = phone(host.clone());
    let computers = runtime::get().block_on(mobile.personal_computers()).unwrap();
    let folder = &computers[0].folders[0].handle;
    assert!(follow_personal_history(vec![]).is_err());
    assert!(follow_personal_history(vec![folder.clone(), folder.clone()]).is_err());
    assert!(host.tunnels.lock().unwrap().is_empty());
    let feed = follow_personal_history(vec![folder.clone()]).unwrap();
    let initial = history_event(&feed).unwrap().unwrap();
    assert!(!initial.loading && initial.issue.is_none());
    assert!(matches!(initial.change, PersonalHistoryChange::Available { .. }));
    runtime::get().block_on(async {
        let pending = feed.next_history();
        tokio::pin!(pending);
        tokio::select! {
            _ = &mut pending => panic!("a quiet folder must not spin"),
            _ = tokio::time::sleep(std::time::Duration::from_millis(40)) => {}
        }
        feed.stop_history();
        assert!(tokio::time::timeout(std::time::Duration::from_secs(1), pending)
            .await.unwrap().unwrap().is_none());
    });
    feed.stop_history();
    assert!(history_event(&feed).unwrap().is_none());
    let stale = follow_personal_history(vec![folder.clone()]).unwrap();
    auth::sign_in_again(&mobile.shared.broker, ACCOUNT);
    assert!(history_event(&stale).is_err());
    assert!(follow_personal_history(vec![folder.clone()]).is_err());
}

struct Echo;
impl agent_peer::Agent for Echo {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![
            ProviderCapability {
                id: "codex".into(),
                ..Default::default()
            },
            ProviderCapability {
                id: "antigravity".into(),
                display_name: "Antigravity".into(),
                model_infos: vec![ProviderModelInfo {
                    id: "model-b".into(),
                    is_default: true,
                    reasoning_efforts: vec!["low".into(), "high".into()],
                    ..Default::default()
                }, ProviderModelInfo {
                    id: "model-c".into(),
                    ..Default::default()
                }],
                modes: vec!["plan".into(), "act".into()],
                ..Default::default()
            },
        ]
    }
    fn reply(&self, turn: SubmitTurn) -> Result<String, SessionPortError> {
        assert_eq!(turn.provider_id.as_deref(), Some("antigravity"));
        if turn.session_id.is_none() {
            assert_eq!(turn.model_id.as_deref(), Some("model-b"));
            assert_eq!(turn.effort.as_deref(), Some("high"));
            assert_eq!(turn.mode_id.as_deref(), Some("plan"));
            assert_eq!(turn.workspace_mentions(), ["notes/a plan.md"]);
        } else {
            assert!(turn.workspace_mentions().is_empty());
            assert_eq!(turn.model_id.as_deref(), Some("model-c"));
            assert_eq!(turn.effort, None);
        }
        Ok(turn.prompt_text())
    }
}

#[test]
fn personal_chat_reaches_the_granted_server_and_is_listed_by_that_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(dir.path()).unwrap();
    let host = agent_peer::fake_with_agent(root, Arc::new(Echo));
    let mobile = phone(host.clone());
    let computers = runtime::get()
        .block_on(mobile.personal_computers())
        .unwrap();
    let grant = &computers[0].folders[0];
    assert!(grant.agent_admission.is_some());
    let feed = grant.handle.clone().agent_feed(false).unwrap();
    let catalog = runtime::get()
        .block_on(feed.next_agents())
        .unwrap()
        .unwrap();
    let agents = catalog.rows();
    let fresh = ServerDraft::default();
    assert!(catalog.reconcile(fresh.clone(), StarterPreference::SoleProvider).choice.is_none());
    let default = catalog.reconcile(fresh, StarterPreference::PreferModel).choice.unwrap();
    assert_eq!(default.provider, "antigravity");
    assert_eq!(default.model.as_deref(), Some("model-b"));
    let selected = ServerAgentChoice {
        provider: agents[1].id.clone(),
        model: Some("model-b".into()),
        effort: Some("high".into()),
        mode: Some("plan".into()),
    };
    let explicit = |choice| catalog.reconcile(
        ServerDraft { choice: Some(choice), needs_selection: false },
        StarterPreference::PreferModel,
    );
    assert!(explicit(selected.clone()).choice.is_some());
    for invalid in [
        choice("gone"),
        ServerAgentChoice {
            model: Some("gone".into()),
            ..selected.clone()
        },
        ServerAgentChoice {
            effort: Some("gone".into()),
            ..selected.clone()
        },
        ServerAgentChoice {
            mode: Some("gone".into()),
            ..selected.clone()
        },
    ] {
        let next = explicit(invalid);
        assert!(next.needs_selection && next.choice.is_none());
    }
    assert_eq!(
        agents.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["codex", "antigravity"]
    );
    assert_eq!(agents[1].models[0].id, "model-b");
    feed.stop_following();
    assert!(
        runtime::get()
            .block_on(feed.next_agents())
            .unwrap()
            .is_none()
    );
    assert!(
        grant
            .handle
            .clone()
            .open_chat(None, choice(""), Arc::new(Listener))
            .is_err()
    );
    let live = grant
        .handle
        .clone()
        .open_chat(None, selected, Arc::new(Listener))
        .unwrap();
    assert!(!live.choose(Some("codex".into()), None, None));
    for path in ["../outside", "/absolute", "C:/other", ".", "a//b", "a\\b", "file\nname"] {
        assert!(live.send_workspace_files("edit".into(), vec![path.into()]).is_err());
    }
    assert!(live.info().outgoing.is_none());
    live.send_workspace_files("bound to notes".into(), vec!["notes/a plan.md".into()]).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while live.info().session_id.is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let info = live.info();
    assert!(info.error.is_none(), "{:?}", info.error);
    let page = runtime::get()
        .block_on(grant.handle.clone().sessions())
        .unwrap();
    assert!(page.complete);
    assert_eq!(page.projects.len(), 1);
    assert_eq!(page.projects[0].sessions, [page.rows[0].id.clone()]);
    assert!(!page.projects[0].name.is_empty());
    let rows = page.rows;
    assert_eq!(rows[0].id, info.session_id.unwrap());
    assert_eq!(rows[0].title, "bound to notes @notes/a plan.md");
    assert_eq!(rows[0].agent_id, "antigravity");
    while (live.info().running || live.info().submitting) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(live.choose(Some("antigravity".into()), Some("model-c".into()), None));
    live.send("change model in place".into()).unwrap();
    while (live.info().running || live.info().submitting) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(live.info().error.is_none());
    assert_eq!(live.info().session_id.as_ref(), Some(&rows[0].id));
    live.leave();
    let live = grant
        .handle
        .clone()
        .open_chat(
            Some(rows[0].id.clone()),
            choice(&rows[0].agent_id),
            Arc::new(Listener),
        )
        .unwrap();
    while live.info().loading && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(live.info().error.is_none());
    assert!(!live.choose(Some("codex".into()), Some("model-c".into()), None));
    assert!(live.choose(Some("antigravity".into()), Some("model-c".into()), None));
    live.send("continue on phone".into()).unwrap();
    while live.info().submitting && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(live.info().error.is_none());
    assert_eq!(live.info().session_id.as_ref(), Some(&rows[0].id));
    *host.online.lock().unwrap() = false;
    runtime::get()
        .block_on(mobile.personal_computers())
        .unwrap();
    assert!(live.send("unavailable grant".into()).is_err());
    assert!(live.send_workspace_files("edit".into(), vec!["notes/a plan.md".into()]).is_err());
    *host.online.lock().unwrap() = true;
    runtime::get()
        .block_on(mobile.personal_computers())
        .unwrap();
    auth::sign_in_again(&mobile.shared.broker, ACCOUNT);
    assert!(live.send("old login".into()).is_err());
    live.leave();
}

#[test]
fn phone_edits_the_granted_server_file_and_rechecks_write_independently_of_agent() {
    use po_client::{
        server_access::protocol::Capability, cloud_access::gateway::AccessGateway,
        application::computers::parse_catalog,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    std::fs::write(&path, "# Title\r\n- [ ] test\r\n").unwrap();
    let host = fake(po_platform::platform::paths::canonical_user_path(dir.path()).unwrap());
    let mobile = phone(host.clone());
    let rt = runtime::get();
    let computers = rt.block_on(mobile.personal_computers()).unwrap();
    let grant = &computers[0].folders[0];
    assert!(grant.agent_admission.is_none());
    assert!(grant.write_admission.is_some());
    // The preview intentionally opens a read-only transport, even when the
    // folder can issue a separate writer. It must still advertise editing.
    let preview = rt.block_on(grant.handle.clone().file_preview("note.md".into())).unwrap();
    assert!(preview.read_only_reason.is_none());
    let edit = || rt.block_on(grant.handle.clone().edit_file("note.md".into()));
    let a = edit().unwrap();
    assert_eq!(preview.max_bytes, a.max_bytes);
    let b = edit().unwrap();
    let next = "# Title\n- [x] test\n";
    let saved = rt.block_on(a.handle.save(a.text, next.into())).unwrap();
    assert!(matches!(saved, FileSaveResult::Saved { text } if text == next));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Title\r\n- [x] test\r\n");
    let stale = rt.block_on(b.handle.save(b.text, "old".into())).unwrap();
    assert!(matches!(stale, FileSaveResult::Conflict { current } if current == next));
    let open = edit().unwrap();
    let mut devices = parse_catalog(&host.catalog().unwrap()).unwrap();
    devices[0].folders[0].capabilities.retain(|c| *c != Capability::Write);
    {
        let mut places = mobile.shared.places();
        let run = places.peers.begin().unwrap();
        places.peers.finish(run, Ok(devices)).unwrap();
    }
    assert!(edit().is_err());
    let preview = rt.block_on(grant.handle.clone().file_preview("note.md".into())).unwrap();
    assert!(preview.read_only_reason.is_some());
    assert!(rt.block_on(open.handle.save(open.text, "wrong".into())).is_err());

    // Read access was continuous. A later re-grant of Write can only be
    // exercised by a newly issued handle, even at the same revision.
    let refreshed = rt.block_on(mobile.personal_computers()).unwrap();
    let fresh = &refreshed[0].folders[0];
    assert_eq!(fresh.read_admission, grant.read_admission);
    assert_ne!(fresh.write_admission, grant.write_admission);
    assert!(edit().is_err());
    assert!(rt.block_on(fresh.handle.clone().edit_file("note.md".into())).is_ok());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "# Title\r\n- [x] test\r\n");
}

#[test]
fn open_phone_file_observes_desktop_replacement_then_writes_the_new_revision() {
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(dir.path()).unwrap();
    let path = root.join("note.md");
    std::fs::write(&path, "original").unwrap();
    let mobile = phone(fake(root.clone()));
    let rt = runtime::get();
    let computers = rt.block_on(mobile.personal_computers()).unwrap();
    let folder = &computers[0].folders[0].handle;
    let edit = || rt.block_on(folder.clone().edit_file("note.md".into())).unwrap();
    let stale = edit();
    let watch = rt.block_on(folder.clone().watch_file("note.md".into())).unwrap();
    let next = || rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), watch.next_change(8)).await.unwrap().unwrap()
    });
    assert!(next()); // local subscription registered
    // A real Server may request a full rescan on registration or when the
    // directory changes. Even then a sibling write must leave this file
    // untouched. The path-specific notification contract is tested with
    // explicit events in file_watch_filters_named_changes_but_honors_rescans.
    std::fs::write(root.join("unrelated.md"), "ignore").unwrap();
    rt.block_on(async {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(450);
        while let Ok(event) = tokio::time::timeout_at(deadline, watch.next_change(8)).await {
            assert!(event.unwrap(), "watch stopped before replacement");
            let observed = folder.clone().edit_file("note.md".into()).await.unwrap();
            assert_eq!(observed.text, "original");
        }
    });
    assert_eq!(edit().text, "original");
    let replacement = root.join("staged.tmp");
    std::fs::write(&replacement, "desktop").unwrap();
    std::fs::rename(replacement, &path).unwrap();
    assert!(next());
    let current = edit();
    assert_eq!(current.text, "desktop");
    let conflict = rt.block_on(stale.handle.save(stale.text, "late".into())).unwrap();
    assert!(matches!(conflict, FileSaveResult::Conflict { current } if current == "desktop"));
    let saved = rt.block_on(current.handle.save(current.text, "desktop + phone".into())).unwrap();
    assert!(matches!(saved, FileSaveResult::Saved { .. }));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "desktop + phone");
    watch.stop();
    assert!(!next());
}

#[test]
fn a_snapshot_between_login_and_the_async_reset_never_reuses_the_previous_directory() {
    let dir = tempfile::tempdir().unwrap();
    let mobile = phone(fake(dir.path().to_owned()));
    let rt = runtime::get();
    assert_eq!(rt.block_on(mobile.personal_computers()).unwrap().len(), 1);
    assert_eq!(mobile.machine_snapshot().personal.len(), 1);
    // No listener in this fixture. Exercise precisely the gap before the account notification.
    auth::sign_in_again(&mobile.shared.broker, ACCOUNT);
    let current = mobile.machine_snapshot();
    assert!(current.personal.is_empty());
    assert!(!current.personal_loaded);
    assert_eq!(rt.block_on(mobile.personal_computers()).unwrap().len(), 1);
}

#[test]
fn a_new_folder_revision_cannot_reuse_a_previous_mobile_handle() {
    use po_client::server_access::protocol::Capability;
    use po_client::application::computers::parse_catalog;
    use po_client::cloud_access::gateway::AccessGateway;
    let dir = tempfile::tempdir().unwrap();
    let cloud = fake(dir.path().to_owned());
    let mobile = phone(cloud.clone());
    let rows = runtime::get()
        .block_on(mobile.personal_computers())
        .unwrap();
    let previous = &rows[0].folders[0].handle;
    let mut devices = parse_catalog(&cloud.catalog().unwrap()).unwrap();
    devices[0].folders[0].revision += 1;
    {
        let mut places = mobile.shared.places();
        let run = places.peers.begin().unwrap();
        places.peers.finish(run, Ok(devices)).unwrap();
    }
    assert!(previous.current(Capability::Read).is_err());
    let next = mobile.machine_snapshot();
    assert!(
        next.personal[0].folders[0]
            .handle
            .current(Capability::Read)
            .is_ok()
    );
    assert!(cloud.tunnels.lock().unwrap().is_empty());
}

#[test]
fn deployment_can_withdraw_either_directory_without_retiring_the_other_pool() {
    let dir = tempfile::tempdir().unwrap();
    let host = fake(po_platform::platform::paths::canonical_user_path(dir.path()).unwrap());
    let mobile = phone(host);
    let shared = &mobile.shared;
    let mut flags = shared.capabilities();
    flags.cloud_computers = false;
    shared.deployment.set_fixture(flags);
    assert!(agents::capture_access(shared, Some("project")).is_none());
    let computers = runtime::get().block_on(mobile.personal_computers()).unwrap();
    let folder = computers[0].folders[0].handle.clone();
    assert!(runtime::get().block_on(folder.clone().list_files(String::new())).is_ok());

    flags.cloud_computers = true;
    shared.deployment.set_fixture(flags);
    let cloud = agents::capture_access(shared, Some("project")).unwrap().servers;
    flags.personal_computers = false;
    shared.deployment.set_fixture(flags);
    assert!(mobile.machine_snapshot().personal.is_empty());
    assert!(runtime::get().block_on(folder.list_files(String::new())).is_err());
    mobile.refresh_personal();
    assert!(Arc::ptr_eq(&cloud, &agents::capture_access(shared, Some("project")).unwrap().servers));
    assert!(shared.personal_connections.lock().unwrap().binding().is_none());
}
