use super::*;
use po_client::application::computers::cloud::Access;
use po_client::cloud_access::account::model::ApiRequest;
use po_client::cloud_access::account::{responding_account_fixture, sign_in_fixture};
use po_client::cloud_access::{computers, services};
use po_client::server_access::connections::ServerConnections;
use po_server_runtime::testing::{DEVICE, fake};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Condvar, OnceLock};
use std::time::{Duration, Instant};

fn cloud_target(mobile: &Mobile, id: &str) -> MachineTarget {
    mobile.computers().into_iter().find(|row| row.target.id == id)
        .expect("admitted project").target
}

fn sessions(mobile: &Mobile, id: &str) -> Vec<SessionInfo> {
    mobile.session_page(cloud_target(mobile, id)).map(|p| p.rows).unwrap_or_default()
}

#[test]
fn computer_marks_and_suggestions_follow_the_client_catalog_even_for_legacy_ids() {
    let marks = computer_marks();
    let first = suggest_appearance(vec![]);
    assert_eq!(first.shapes, marks.picker_order);
    assert_eq!(first.color, marks.colors[1]);
    for item in &marks.shapes {
        assert!(!item.nickname.is_empty() && !item.nickname.starts_with("puppytwo."));
        assert!(
            matches!((&item.screen, &item.led), (Some(v), None) if v.len() == 4)
                || matches!((&item.screen, &item.led), (None, Some(v)) if v.len() == 2)
        );
    }
    let imac = first.names["imacg3"].clone();
    let next = suggest_appearance(vec![AppearanceInUse {
        shape: "imac".into(),
        color: first.color.to_lowercase(),
        name: format!(" {imac} "),
    }]);
    assert_eq!(next.shapes, first.shapes[1..]);
    assert_eq!(next.color, marks.colors[2]);
    assert_eq!(next.names["imacg3"], format!("{imac} 2"));
    let all = suggest_appearance(
        marks
            .shapes
            .into_iter()
            .map(|mark| AppearanceInUse {
                shape: mark.id,
                color: "missing".into(),
                name: mark.nickname,
            })
            .collect(),
    );
    assert_eq!(all.shapes, marks.picker_order);
}

#[test]
fn only_a_fresh_unambiguous_server_draft_takes_a_default() {
    use StarterPreference::{PreferModel, SoleProvider};
    let fresh = ServerDraft::default();
    use po_contracts::agent::contract::session_port::{
        AgentAvailability, AgentListing, MachineCapabilities, ProviderCapability,
    };
    let mut caps = MachineCapabilities::remote_computer(vec![]);
    caps.agent_list = Some(
        [
            ("hermes", AgentAvailability::Detected),
            ("claude-code", AgentAvailability::SignInRequired),
            ("gemini", AgentAvailability::NotInstalled),
            ("legacy", AgentAvailability::Unavailable),
        ]
        .into_iter()
        .map(|(id, availability)| AgentListing {
            id: id.into(),
            display_name: id.into(),
            icon_key: None,
            availability,
            can_sign_in: false,
        })
        .collect(),
    );
    let summary = ServerAgentCatalog {
        capabilities: caps.clone(),
        checking_logins: false,
    };
    assert!(summary.reconcile(fresh.clone(), SoleProvider).choice.is_none());
    assert!(summary.reconcile(fresh.clone(), PreferModel).choice.is_none());
    assert_eq!(summary.rows().iter().map(|r| r.state).collect::<Vec<_>>(), [
        ServerAgentState::Detected, ServerAgentState::SignInRequired,
        ServerAgentState::NotInstalled, ServerAgentState::Unavailable,
    ]);
    caps.agent_list.as_mut().unwrap()[0].availability = AgentAvailability::Ready;
    caps.providers.push(ProviderCapability {
        id: "hermes".into(), display_name: "Custom Agent".into(), models: vec!["my-model".into()],
        ..Default::default()
    });
    let preview = ServerAgentCatalog { capabilities: caps.clone(), checking_logins: true };
    assert_eq!(preview.rows().len(), 1);
    assert_eq!(preview.rows()[0].id, "hermes");
    assert!(preview.reconcile(fresh.clone(), SoleProvider).choice.is_none());
    assert!(preview.reconcile(fresh.clone(), PreferModel).choice.is_none());
    let live = ServerAgentCatalog { capabilities: caps, checking_logins: false };
    let selected = live.reconcile(fresh, SoleProvider);
    let mut pick = selected.choice.clone().unwrap();
    assert!(preview.reconcile(selected, SoleProvider).choice.is_some());
    assert_eq!(pick.provider, "hermes");
    assert_eq!(pick.model.as_deref(), Some("my-model"));
    assert_eq!(live.rows().len(), 4);
    assert!(live.reconcile(ServerDraft { choice: None, needs_selection: true }, SoleProvider).choice.is_none());
    pick.provider = "removed".into();
    let invalid = live.reconcile(ServerDraft { choice: Some(pick), needs_selection: false }, SoleProvider);
    assert!(invalid.choice.is_none() && invalid.needs_selection);
}

struct MemorySecureStore {
    entries: Mutex<HashMap<String, Vec<u8>>>,
}

impl SecureStore for MemorySecureStore {
    fn get(&self, key: String) -> Option<Vec<u8>> {
        self.entries.lock().unwrap().get(&key).cloned()
    }
    fn set(&self, key: String, value: Vec<u8>) -> bool {
        self.entries.lock().unwrap().insert(key, value);
        true
    }
    fn delete(&self, key: String) -> bool {
        self.entries.lock().unwrap().remove(&key).is_some()
    }
}

fn ensure_secure_store() -> Arc<MemorySecureStore> {
    static STORE: OnceLock<Arc<MemorySecureStore>> = OnceLock::new();
    STORE
        .get_or_init(|| {
            let store = Arc::new(MemorySecureStore {
                entries: Mutex::new(HashMap::new()),
            });
            install_secure_store(store.clone());
            store
        })
        .clone()
}

struct RecordingMobileEvents {
    changes: Mutex<Vec<Change>>,
    cond: Condvar,
}

impl RecordingMobileEvents {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            changes: Mutex::new(Vec::new()),
            cond: Condvar::new(),
        })
    }

    fn wait_until(&self, timeout: Duration, mut pred: impl FnMut(&[Change]) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        let mut guard = self.changes.lock().unwrap();
        while !pred(&guard) {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return false;
            }
            let (next, _) = self
                .cond
                .wait_timeout(guard, rem.min(Duration::from_millis(25)))
                .unwrap();
            guard = next;
        }
        true
    }
}

impl MobileEvents for RecordingMobileEvents {
    fn changed(&self, change: Change) {
        self.changes.lock().unwrap().push(change);
        self.cond.notify_all();
    }
}

struct NoopAgentsEvents;
impl AgentsEvents for NoopAgentsEvents {
    fn changed(&self, _computer_id: String) {}
}

struct NoopChatEvents;
impl ChatEvents for NoopChatEvents {
    fn changed(&self) {}
}

struct NoopScreenEvents;
impl ScreenEvents for NoopScreenEvents {
    fn changed(&self) {}
    fn frame(&self) {}
}

fn mobile_from_broker(
    broker: Arc<Broker>,
    browser: async_channel::Receiver<auth::BrowserEvent>,
) -> (Arc<Mobile>, Arc<RecordingMobileEvents>) {
    po_provider_catalog::install();
    let events = RecordingMobileEvents::new();
    let shared = Arc::new(Shared {
        personal_connections: std::sync::Mutex::default(),
        deployment: po_client::application::deployment::DeploymentMonitor::fixture(
            po_client::cloud_access::account::deployment::DeploymentCapabilities::LEGACY,
        ),
        broker,
        events: events.clone(),
        places: Mutex::new(places::State::default()),
        files: Mutex::default(),
        agents: agents::AgentsCore::new(Pace::FAST),
    });
    let weak_shared = Arc::downgrade(&shared);
    shared.agents.set_access_provider(Arc::new(move |project| {
        let s = weak_shared.upgrade()?;
        agents::capture_access(&s, project)
    }));
    account::start(&shared, browser);
    (Arc::new(Mobile { shared }), events)
}

#[test]
fn install_secure_store_and_mobile_new_validate_config_and_initialize_cleanly() {
    let backing = ensure_secure_store();
    let sys = po_platform::platform::credentials::system();
    sys.set(
        po_platform::platform::credentials::Namespace::CloudSignIn,
        "bridge-test-acct",
        b"tok",
    )
    .unwrap();
    assert_eq!(
        sys.get(
            po_platform::platform::credentials::Namespace::CloudSignIn,
            "bridge-test-acct",
        )
        .unwrap(),
        Some(b"tok".to_vec())
    );
    sys.delete(
        po_platform::platform::credentials::Namespace::CloudSignIn,
        "bridge-test-acct",
    )
    .unwrap();
    assert!(
        !backing
            .entries
            .lock()
            .unwrap()
            .values()
            .any(|v| v == b"tok")
    );

    let events = RecordingMobileEvents::new();
    let bad = Mobile::new("not valid json".into(), None, None, events.clone());
    assert!(matches!(bad, Err(MobileError::Configuration)));

    let cfg = r#"{"schemaVersion":1,"apiBase":"http://127.0.0.1:9090/api/v1","webOrigin":"http://localhost:3000"}"#;
    let mobile = Mobile::new(cfg.into(), None, None, events.clone()).expect("valid Mobile::new");
    assert!(events.wait_until(Duration::from_secs(5), |_| {
        mobile.account().state == AccountState::SignedOut
            && mobile.load_state() == LoadState::Idle
            && mobile.spaces().is_empty()
            && mobile.computers().is_empty()
    }));
    assert_eq!(mobile.account().state, AccountState::SignedOut);
    assert_eq!(mobile.load_state(), LoadState::Idle);
    assert!(mobile.spaces().is_empty());
    assert!(mobile.computers().is_empty());
    assert!(mobile.session_page(MachineTarget::cloud("comp-1".into(), "stale")).is_none());
    assert_eq!(mobile.files_state(MachineTarget::cloud("comp-1".into(), "expired")), FilesState::Closed);

    // Agents handle attaches cleanly via Mobile::agents.
    let agents = mobile.agents(Arc::new(NoopAgentsEvents));
    let target = MachineTarget::cloud("comp-1".into(), "stale");
    assert!(agents.computer_info(target, "Box".into()).is_none());
    agents.leave();
}

#[test]
fn mobile_account_sign_in_cancel_and_sign_out_lifecycle() {
    let (broker, browser, control) = sign_in_fixture();
    let (mobile, events) = mobile_from_broker(broker, browser);
    assert!(events.wait_until(Duration::from_secs(5), |_| {
        mobile.account().state == AccountState::SignedOut
    }));

    mobile.sign_in();
    assert!(events.wait_until(Duration::from_secs(5), |_| {
        mobile.account().state == AccountState::SigningIn
    }));

    mobile.cancel_sign_in();
    assert!(events.wait_until(Duration::from_secs(5), |_| {
        mobile.account().state == AccountState::SignedOut
    }));

    control.complete("alice");
    assert!(events.wait_until(Duration::from_secs(5), |_| {
        mobile.account().state == AccountState::SignedIn && mobile.load_state() != LoadState::Idle
    }));
    assert!(
        mobile
            .account()
            .email
            .as_deref()
            .is_some_and(|e| e.contains("alice"))
    );

    mobile.sign_out();
    assert!(events.wait_until(Duration::from_secs(5), |_| {
        mobile.account().state == AccountState::SignedOut
            && mobile.load_state() == LoadState::Idle
            && mobile.computers().is_empty()
            && mobile.spaces().is_empty()
    }));
    assert!(mobile.computers().is_empty());
    assert!(mobile.spaces().is_empty());
}

#[test]
fn mobile_refresh_create_computer_and_async_error_boundaries() {
    // Signed-out Mobile refuses create_computer, open_chat, open_screen, list_files, read_file, versions, version.
    let (out_broker, out_browser, _ctrl) = sign_in_fixture();
    let (out_mobile, _) = mobile_from_broker(out_broker, out_browser);
    runtime::get().block_on(async {
        assert!(
            out_mobile
                .create_computer(
                    "Box".into(),
                    "imacg3".into(),
                    "#5D7D9C".into(),
                    "op-1".into()
                )
                .await
                .is_err()
        );
        assert!(out_mobile.list_files(MachineTarget::cloud("p1".into(), "expired"), "".into()).await.is_err());
        assert!(
            out_mobile
                .read_file(MachineTarget::cloud("p1".into(), "expired"), "README.md".into())
                .await
                .is_err()
        );
        assert!(out_mobile.versions(MachineTarget::cloud("p1".into(), "expired"), false).await.is_err());
        assert!(
            out_mobile
                .version(MachineTarget::cloud("p1".into(), "expired"), "1".repeat(40))
                .await
                .is_err()
        );
    });
    assert!(
        out_mobile
            .open_chat(
                MachineTarget::cloud("p1".into(), "expired"),
                None,
                None,
                None,
                None,
                Arc::new(NoopChatEvents)
            )
            .is_err()
    );
    assert!(
        out_mobile
            .open_screen(MachineTarget::cloud("p1".into(), "expired"), true, Arc::new(NoopScreenEvents), None)
            .is_err()
    );
    out_mobile.open_files(MachineTarget::cloud("p1".into(), "expired"), false);
    assert_eq!(out_mobile.files_state(MachineTarget::cloud("p1".into(), "expired")), FilesState::Closed);

    // Signed-in Mobile with fake Cloud API responder loads spaces, computers, creates a computer, and fetches versions.
    let snap = "b".repeat(64);
    let cid = "3".repeat(40);
    let snap_r = snap.clone();
    let cid_r = cid.clone();
    let created_project = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let created_project_r = created_project.clone();
    let (broker, browser) = responding_account_fixture(Arc::new(move |req| {
        if req.path == "/organizations/" {
            return Ok(json!({
                "data": [{
                    "id": "org-personal",
                    "name": "Personal Machine",
                    "is_default": true,
                    "can_create_projects": true,
                    "can_manage_space": true
                }]
            }));
        }
        if req.path == "/projects/" && req.method.as_str() == "GET" {
            let mut rows = vec![json!({
                "id": "proj-existing",
                "name": "Studio",
                "org_id": "org-personal",
                "updated_at": "2026-12-11T01:00:00Z",
                "capabilities": ["project.settings.manage", "project.delete"]
            })];
            if created_project_r.load(std::sync::atomic::Ordering::SeqCst) {
                rows.push(json!({
                    "id": "proj-created",
                    "name": "Lab",
                    "org_id": "org-personal",
                    "updated_at": "2026-12-11T02:00:00Z",
                    "capabilities": ["project.settings.manage", "project.delete"]
                }));
            }
            return Ok(json!({ "data": rows }));
        }
        if req.path == "/projects/" && req.method.as_str() == "POST" {
            created_project_r.store(true, std::sync::atomic::Ordering::SeqCst);
            return Ok(json!({
                "data": {
                    "id": "proj-created",
                    "name": "Lab",
                    "org_id": "org-personal"
                }
            }));
        }
        if req.path == "/content/proj-existing/commits" {
            return Ok(json!({
                "data": {
                    "project_id": "proj-existing",
                    "snapshot_id": snap_r,
                    "head_commit_id": cid_r,
                    "refs_included": true,
                    "refs": [],
                    "has_more": false,
                    "next_cursor": null,
                    "total": 1,
                    "graph_health": "complete",
                    "unreadable_commit_ids": [],
                    "commits": [{
                        "commit_id": cid_r,
                        "parent_ids": [],
                        "who": "Alice",
                        "message": "Init",
                        "changes": [],
                        "changes_loaded": false,
                        "created_at": "2026-12-11T01:00:00Z"
                    }]
                }
            }));
        }
        if req.path == "/content/proj-existing/commit-detail" {
            return Ok(json!({
                "data": {
                    "commit_id": cid_r,
                    "parent_ids": [],
                    "who": "Alice",
                    "message": "Init",
                    "changes_loaded": true,
                    "created_at": "2026-12-11T01:00:00Z",
                    "changes": [{ "path": "README.md", "action": "add" }]
                }
            }));
        }
        Err(auth::Error::Http(404))
    }));

    let (mobile, events) = mobile_from_broker(broker, browser);
    mobile.refresh();
    assert!(events.wait_until(Duration::from_secs(5), |_| {
        mobile.load_state() == LoadState::Ready
            && !mobile.spaces().is_empty()
            && !mobile.computers().is_empty()
    }));
    assert_eq!(mobile.spaces().len(), 1);
    assert_eq!(mobile.spaces()[0].id, "org-personal");
    assert_eq!(mobile.computers().len(), 1);
    assert_eq!(mobile.computers()[0].target.id, "proj-existing");

    let created_id = runtime::get()
        .block_on(mobile.create_computer(
            "Lab".into(),
            "imacg3".into(),
            "#5D7D9C".into(),
            "op-create-1".into(),
        ))
        .expect("create_computer");
    assert_eq!(created_id, "proj-created");
    assert!(mobile.computers().iter().any(|c| c.target.id == "proj-created"));

    let list = runtime::get()
        .block_on(mobile.versions(cloud_target(&mobile, "proj-existing"), false))
        .expect("versions");
    assert_eq!(list.versions.len(), 1);
    let detail = runtime::get()
        .block_on(mobile.version(cloud_target(&mobile, "proj-existing"), cid))
        .expect("version detail");
    assert_eq!(detail.changes.len(), 1);
    assert_eq!(detail.changes[0].path, "README.md");

    // open_chat and open_screen succeed for a signed-in account.
    let live_chat = mobile
        .open_chat(
            cloud_target(&mobile, "proj-existing"),
            None,
            None,
            None,
            None,
            Arc::new(NoopChatEvents),
        )
        .expect("open_chat");
    assert_eq!(live_chat.info().session_id, None);
    assert!(live_chat.choose(Some("codex".into()), Some("new-model".into()), None));
    assert!(!live_chat.choose(Some("not-a-cli".into()), None, None));
    let first = live_chat.read_update(0);
    assert!(first.reset);
    assert!(!live_chat.read_update(first.revision).reset);
    assert!(live_chat.read_update(first.revision).reset);
    live_chat.leave();

    let live_screen = mobile
        .open_screen(
            cloud_target(&mobile, "proj-existing"),
            true,
            Arc::new(NoopScreenEvents),
            None,
        )
        .expect("open_screen");
    live_screen.leave();
}

#[test]
fn mobile_load_sessions_and_sessions_expose_server_chats_sorted_newest_first() {
    #[derive(Default)]
    struct StaticCloud(std::sync::atomic::AtomicUsize);
    impl services::Transport for StaticCloud {
        fn request(&self, request: ApiRequest) -> Result<Value, services::Error> {
            if request.path.ends_with("/personal-agent") {
                return Ok(json!({"personal_agent": {
                    "id": "wb-1", "state": "paused", "host_device_id": DEVICE,
                }}));
            }
            if request.path == format!("/hosts/devices/{DEVICE}/chat-history/sessions") {
                match self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                    0 | 3 => {}
                    1 => return Err(services::Error::Unavailable),
                    2 => return Err(services::Error::Status(403)),
                    _ => return Ok(json!({"sessions": []})),
                }
                return Ok(json!({
                    "sessions": [
                        {
                            "id": "sess-older",
                            "workspace_root": "/workspace",
                            "provider_id": "codex",
                            "title": "Older",
                            "last_state": "completed",
                            "last_sequence": 1,
                            "created_at": "2026-12-10T00:00:00Z",
                            "updated_at": "2026-12-10T01:00:00Z"
                        },
                        {
                            "id": "sess-newer",
                            "workspace_root": "/workspace",
                            "provider_id": po_client::application::computers::cloud::built_in_agent(),
                            "title": "Newer",
                            "last_state": "needs_approval",
                            "last_sequence": 1,
                            "created_at": "2026-12-11T00:00:00Z",
                            "updated_at": "2026-12-11T02:00:00Z"
                        }
                    ]
                }));
            }
            Err(services::Error::Status(404))
        }
    }

    let (broker, browser) =
        responding_account_fixture(Arc::new(|request| match request.path.as_str() {
            "/organizations/" => Ok(json!({"data":[{
                "id":"org", "name":"Home", "is_default":true, "can_create_projects":false
            }]})),
            "/projects/" => Ok(json!({"data":[{"id":"proj-1","name":"Box","org_id":"org"}]})),
            _ => Err(auth::Error::Http(404)),
        }));
    let (mobile, events) = mobile_from_broker(broker, browser);
    mobile.refresh();
    assert!(events.wait_until(Duration::from_secs(5), |_| {
        mobile.load_state() == LoadState::Ready && mobile.computers().len() == 1
    }));
    // Reading history for a paused computer must not open a Server tunnel.
    let host = fake("/workspace".into());
    let access = Access {
        client: computers::Client::new(Arc::new(StaticCloud::default())),
        servers: ServerConnections::new(host.clone()),
    };
    mobile
        .shared
        .agents
        .set_access_provider(Arc::new(move |_| Some(access.clone())));

    let draft = mobile
        .open_chat(
            cloud_target(&mobile, "proj-1"),
            None,
            None,
            None,
            None,
            Arc::new(NoopChatEvents),
        )
        .unwrap();
    assert!(draft.choose(Some("codex".into()), Some("selected".into()), None));
    assert!(!draft.choose(Some("unknown".into()), None, None));
    assert!(draft.choose(None, None, None));
    // Revocation must invalidate the open handle, including after a new list
    // admits the same id. A fresh handle can choose its own provider.
    let previous = cloud_target(&mobile, "proj-1");
    let cli = mobile.agents(Arc::new(NoopAgentsEvents));
    assert_eq!(cli.computer_info(previous.clone(), "Box".into()).unwrap().target, previous);
    let stale = mobile.open_chat(previous.clone(), None, None, None, None, Arc::new(NoopChatEvents)).unwrap();
    crate::places::clear(&mobile.shared);
    assert!(stale.send("stale".into()).is_err());
    assert!(!stale.choose(None, None, None));
    let reset = stale.read_update(1);
    assert!(reset.reset && reset.order.is_empty() && reset.info.approval.is_none());
    mobile.refresh();
    assert!(events.wait_until(Duration::from_secs(5), |_| {
        mobile.load_state() == LoadState::Ready && mobile.computers().len() == 1
    }));
    assert!(!stale.choose(Some("codex".into()), None, None));
    assert!(stale.send("do not resume".into()).is_err());
    let current = cloud_target(&mobile, "proj-1");
    assert_ne!(previous, current);
    assert!(cli.computer_info(previous.clone(), "Box".into()).is_none());
    let before = cli.computer_info(current.clone(), "Box".into()).unwrap();
    assert!(!cli.probe_status(previous.clone()));
    assert!(!cli.select_agent(previous.clone(), Some("claude".into()), None, None));
    assert!(!cli.retry(previous.clone(), "claude".into()));
    assert_eq!(cli.computer_info(current.clone(), "Box".into()).unwrap(), before);
    let active = mobile.agents(Arc::new(NoopAgentsEvents));
    assert!(!cli.select_agent(current.clone(), Some("claude".into()), None, None));
    assert!(cli.computer_info(current.clone(), "Box".into()).is_none());
    assert_eq!(active.computer_info(current.clone(), "Box".into()).unwrap(), before);
    active.leave();
    assert!(active.computer_info(current, "Box".into()).is_none());
    assert!(mobile.open_chat(previous.clone(), None, None, None, None, Arc::new(NoopChatEvents)).is_err());
    assert!(mobile.session_page(previous).is_none());
    draft.leave();
    assert!(!draft.choose(Some("codex".into()), None, None));
    assert!(draft.send("closed".into()).is_err());
    let pinned = mobile
        .open_chat(
            cloud_target(&mobile, "proj-1"),
            Some("sess-older".into()),
            Some("codex".into()),
            None,
            None,
            Arc::new(NoopChatEvents),
        )
        .unwrap();
    assert!(!pinned.choose(None, None, None));
    pinned.leave();
    mobile.load_sessions(cloud_target(&mobile, "proj-1"));
    assert!(events.wait_until(Duration::from_secs(10), |_| {
        sessions(&mobile, "proj-1").len() == 2
    }));
    assert_eq!(mobile.computers()[0].compute, ComputeStatus::Asleep);
    let rows = sessions(&mobile, "proj-1");
    assert_eq!(rows[0].id, "sess-newer");
    assert_eq!(rows[0].activity, Some(SessionActivity::NeedsReview));
    assert_eq!(rows[1].activity, None);
    assert_eq!(rows[1].id, "sess-older");
    assert_eq!(rows[1].agent_id, "codex");
    let transitions = |changes: &[Change]| changes.iter().filter(|change| {
        matches!(change, Change::SessionLoading { computer_id } if computer_id == "proj-1")
    }).count();
    assert!(events.wait_until(Duration::from_secs(5), |changes| transitions(changes) == 2));
    // A failed refresh ends the tile's progress without discarding the cached rows.
    mobile.load_sessions(cloud_target(&mobile, "proj-1"));
    assert!(events.wait_until(Duration::from_secs(5), |changes| transitions(changes) == 4));
    assert!(!mobile.sessions_loading("proj-1".into()));
    assert_eq!(sessions(&mobile, "proj-1").len(), 2);
    mobile.load_sessions(cloud_target(&mobile, "proj-1"));
    assert!(events.wait_until(Duration::from_secs(5), |changes| transitions(changes) == 6));
    assert!(sessions(&mobile, "proj-1").is_empty(), "a refusal withdraws the old rows");
    assert_eq!(mobile.session_page(cloud_target(&mobile, "proj-1")).unwrap().status, DirectoryStatus::Denied);
    mobile.load_sessions(cloud_target(&mobile, "proj-1"));
    assert!(events.wait_until(Duration::from_secs(5), |changes| transitions(changes) == 8));
    assert_eq!(sessions(&mobile, "proj-1").len(), 2);
    mobile.load_sessions(cloud_target(&mobile, "proj-1"));
    assert!(
        events.wait_until(Duration::from_secs(5), |_| {
            sessions(&mobile, "proj-1").is_empty()
        }),
        "a refresh must observe remote deletion even while asleep"
    );
    assert!(host.tunnels.lock().unwrap().is_empty());
}
