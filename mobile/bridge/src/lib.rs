//! PuppyOne Mobile: the phone apps' orchestration (Layer 3 in
//! `desktop/app/src/app/ARCHITECTURE.md`) over the shared core, exported to
//! Swift and Kotlin with UniFFI. The native views only draw what this hands
//! them and send it commands; every rule lives in core, as on desktop.
//!
//! - [`account`]: the auth Broker (Keychain on iOS, the app's store on
//!   Android) and its loopback PKCE sign-in; the app opens the URL it is given.
//! - [`places`]: the account's computers (each Cloud Computer is a Cloud
//!   Project, grouped by Space) and the Agent sessions on each.
//! - [`chat`]: one open chat — desktop's session client over the cloud
//!   computer's PuppyOne Host — and its conversation, projected for a phone.
//! - [`files`]: a computer's files, live from its Cloud Workspace, and its
//!   saved versions from the Control Plane.
//! - [`screen`]: a computer's live screen over core's RFB client, and the
//!   input the user sends once they take over.

mod account;
mod agents;
mod chat;
mod files;
mod markdown;
mod places;
mod runtime;
mod screen;

use std::sync::{Arc, Mutex};

use po_client::features::session_ports::cloud_computer::Pace;
use po_workspace::cloud::auth::{self, Broker};

pub use account::{AccountState, AccountInfo};
pub use agents::{
    AgentModelInfo, AgentStatusAction, AgentStatusInfo, AgentStatusTone, AgentsEvents,
    CliAgentInfo, ComputerAgentsInfo, MobileAgents, debug_demo_agents,
};
pub use chat::{
    ApprovalDecision, ApprovalInfo, ChatEvents, ChatInfo, ChatUpdate, LiveChat, StepInfo, StepLane, TurnInfo,
};
pub use files::{ChangeKind, ChangedFile, FileContent, FileEntry, FilesState, VersionInfo, VersionList};
pub use markdown::{
    MdAlign, MdBlockInfo, MdCellInfo, MdFileKind, MdSpanInfo, MdSpanKind, MdTableRowInfo,
    parse_markdown,
};
pub use places::{ComputerKind, ComputerInfo, ComputeStatus, LoadState, SessionInfo, SpaceInfo};
pub use screen::{LiveScreen, ScreenEvents, ScreenImage, ScreenState};

uniffi::setup_scaffolding!();

/// What changed; the app reads the new state with the matching getter.
#[derive(uniffi::Enum, Clone, Debug)]
pub enum Change {
    /// Clear native handles even if a following sign-in has already completed.
    AccountReset,
    Account,
    /// Open this sign-in page (in-app browser); the core answers its loopback.
    OpenUrl { url: String },
    /// Close the sign-in page (signed in, failed or cancelled).
    CloseBrowser,
    Computers,
    Sessions { computer_id: String },
    /// The computer's files opened, closed or moved to another opening stage.
    Files { computer_id: String },
}

/// The app's listener; called on a background thread.
#[uniffi::export(with_foreign)]
pub trait MobileEvents: Send + Sync {
    fn changed(&self, change: Change);
}

#[derive(uniffi::Error, Debug)]
pub enum MobileError {
    /// The bundled cloud configuration is missing or invalid.
    Configuration,
    /// No secure storage for the sign-in on this device.
    SecureStorage,
    /// (`reason`, as Kotlin exceptions own `message`.)
    Failed { reason: String },
}
impl std::fmt::Display for MobileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Configuration => f.write_str("cloud configuration is missing or invalid"),
            Self::SecureStorage => f.write_str("no secure storage for the sign-in"),
            Self::Failed { reason } => f.write_str(reason),
        }
    }
}
impl std::error::Error for MobileError {}

pub(crate) struct Shared {
    pub broker: Arc<Broker>,
    pub events: Arc<dyn MobileEvents>,
    pub places: Mutex<places::State>,
    /// Each computer whose files were opened, and its saved versions.
    pub files: Mutex<std::collections::HashMap<String, files::Slot>>,
    /// The cloud computers' Agents (built-in PuppyOne Agent and pinned CLIs),
    /// run by each computer's PuppyOne Host.
    pub agents: Arc<agents::AgentsCore>,
}

/// One per app process.
#[derive(uniffi::Object)]
pub struct Mobile {
    shared: Arc<Shared>,
}

#[uniffi::export]
impl Mobile {
    /// `cloud_config`: the app's bundled `desktop-cloud.json`
    /// (`{schemaVersion: 1, apiBase, webOrigin}`), the same file desktop ships.
    ///
    /// `data_dir`: where the core keeps its files (Android passes the app's
    /// files folder; iOS passes nothing and uses the app's Library).
    /// `proxy`: the device's HTTP proxy (`http://host:port`) where the core
    /// cannot read it itself (Android); iOS resolves it through CFNetwork.
    #[uniffi::constructor]
    pub fn new(
        cloud_config: String,
        data_dir: Option<String>,
        proxy: Option<String>,
        events: Arc<dyn MobileEvents>,
    ) -> Result<Arc<Self>, MobileError> {
        // Offline product metadata (names, icons, cloud defaults) — zero engine linkage.
        po_provider_catalog::install();
        // SAFETY: set once, before the core starts any thread that reads them.
        if let Some(dir) = data_dir.filter(|d| !d.is_empty()) {
            unsafe { std::env::set_var("PUPPYONE_RUST_DATA_DIR", dir) };
        }
        if let Some(proxy) = proxy.filter(|p| !p.is_empty()) {
            // `reqwest` reads these where the platform has no proxy API; the
            // loopback sign-in callback never goes through a proxy.
            unsafe {
                std::env::set_var("HTTPS_PROXY", &proxy);
                std::env::set_var("HTTP_PROXY", &proxy);
                std::env::set_var("NO_PROXY", "localhost,127.0.0.1,::1");
            }
        }
        let environment = auth::Environment::from_packaged(cloud_config.as_bytes()).map_err(|_| MobileError::Configuration)?;
        let (broker, browser) = Broker::native(environment).map_err(|e| match e {
            auth::Error::Unsupported => MobileError::SecureStorage,
            other => MobileError::Failed { reason: format!("{other:?}") },
        })?;
        let shared = Arc::new(Shared {
            broker,
            events,
            places: Mutex::new(places::State::default()),
            files: Mutex::default(),
            agents: agents::AgentsCore::new(Pace::REAL),
        });
        let weak_shared = Arc::downgrade(&shared);
        shared.agents.set_access_provider(Arc::new(move || {
            let s = weak_shared.upgrade()?;
            agents::capture_access(&s)
        }));
        account::start(&shared, browser);
        Ok(Arc::new(Self { shared }))
    }

    // MARK: account

    pub fn account(&self) -> AccountInfo {
        account::view(&self.shared)
    }
    pub fn sign_in(&self) {
        self.shared.broker.sign_in();
    }
    pub fn cancel_sign_in(&self) {
        self.shared.broker.cancel();
    }
    pub fn sign_out(&self) {
        self.shared.broker.sign_out();
    }

    /// A missing or unconfigured push service never prevents local use.
    /// Capture access *before* scheduling so logout cannot retarget this request.
    pub async fn update_push(&self, platform: String, token: String, approvals: bool, finished: bool) -> bool {
        let Some(access) = self.shared.agents.current_access() else { return false };
        if token.is_empty() || !matches!(platform.as_str(), "apns" | "apns-sandbox" | "fcm") {
            return false;
        }
        runtime::get().spawn(async move {
            let task = tokio::task::spawn_blocking(move || {
                access.client.mobile_push(&platform, &token, approvals, finished).is_ok()
            });
            matches!(tokio::time::timeout(std::time::Duration::from_millis(1500), task).await, Ok(Ok(true)))
        }).await.unwrap_or(false)
    }

    // MARK: computers and sessions

    /// Reloads the account's Spaces and computers.
    pub fn refresh(&self) {
        places::refresh(&self.shared);
    }
    pub fn load_state(&self) -> LoadState {
        self.shared.places.lock().unwrap().load.clone()
    }
    pub fn spaces(&self) -> Vec<SpaceInfo> {
        self.shared.places.lock().unwrap().spaces.clone()
    }
    pub fn computers(&self) -> Vec<ComputerInfo> {
        self.shared.places.lock().unwrap().computers.clone()
    }
    /// Makes a new Cloud Computer in the account's own Space and returns its
    /// id. `operation` is one id per intent (a retry reuses it).
    pub async fn create_computer(
        &self,
        name: String,
        shape: String,
        color: String,
        operation: String,
    ) -> Result<String, MobileError> {
        let s = self.shared.clone();
        blocking(move || places::create_computer(&s, &name, &shape, &color, &operation)).await
    }
    /// Loads (or reloads) the sessions on one computer.
    pub fn load_sessions(&self, computer_id: String) {
        places::load_sessions(&self.shared, computer_id);
    }
    pub fn sessions(&self, computer_id: String) -> Vec<SessionInfo> {
        places::sessions(&self.shared, &computer_id)
    }

    // MARK: the cloud computers' own CLIs

    /// Attaches the app's listener for the CLIs' state on each cloud computer.
    pub fn agents(&self, events: Arc<dyn AgentsEvents>) -> Arc<MobileAgents> {
        agents::open(&self.shared, events)
    }

    // MARK: chats

    /// Opens a chat on a computer: the saved session `session_id`, or a new
    /// one when `None` (it exists once its first message is sent). When
    /// `cli_id` is `Some` (e.g. `"codex"`, `"claude"`, `"copilot"`), the chat
    /// is with that CLI on the computer's PuppyOne Host (core's
    /// `CloudComputerSessionPort`).
    pub fn open_chat(
        &self,
        computer_id: String,
        session_id: Option<String>,
        cli_id: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        events: Arc<dyn ChatEvents>,
    ) -> Result<Arc<LiveChat>, MobileError> {
        chat::open(&self.shared, computer_id, session_id, cli_id, model, effort, events)
    }

    // MARK: files and saved versions

    /// Opens the computer's files (may wake it, as opening it on desktop
    /// does); `again` reopens files that are already open. Progress arrives as
    /// [`Change::Files`].
    pub fn open_files(&self, computer_id: String, again: bool) {
        files::open(
            &self.shared,
            computer_id,
            po_client::features::cloud::wake_policy::ComputeSurface::Files.wake_reason(),
            again,
        );
    }
    pub fn files_state(&self, computer_id: String) -> FilesState {
        files::state(&self.shared, &computer_id)
    }
    /// One folder of an open computer (`""` is its root).
    pub async fn list_files(&self, computer_id: String, path: String) -> Result<Vec<FileEntry>, MobileError> {
        let s = self.shared.clone();
        blocking(move || files::list(&s, &computer_id, &path)).await
    }
    pub async fn read_file(&self, computer_id: String, path: String) -> Result<FileContent, MobileError> {
        let s = self.shared.clone();
        blocking(move || files::read(&s, &computer_id, &path)).await
    }
    /// Saved versions, newest first: the first page, or one more when `more`.
    pub async fn versions(&self, computer_id: String, more: bool) -> Result<VersionList, MobileError> {
        let s = self.shared.clone();
        blocking(move || files::versions(&s, &computer_id, more)).await
    }
    /// One saved version with the files it changed.
    pub async fn version(&self, computer_id: String, version_id: String) -> Result<VersionInfo, MobileError> {
        let s = self.shared.clone();
        blocking(move || files::version(&s, &computer_id, &version_id)).await
    }

    // MARK: screen

    /// Opens the computer's live screen (opening its files first, as
    /// desktop does). `rgba`: hand pictures over as RGBA instead of BGRA.
    pub fn open_screen(
        &self,
        computer_id: String,
        rgba: bool,
        events: Arc<dyn ScreenEvents>,
    ) -> Result<Arc<LiveScreen>, MobileError> {
        screen::open(&self.shared, computer_id, rgba, events)
    }
}

/// Runs a blocking core call on the bridge's pool; the app awaits it on its
/// own executor (Swift `async`, Kotlin `suspend`).
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, MobileError> + Send + 'static,
) -> Result<T, MobileError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    runtime::get().spawn_blocking(move || {
        let _ = tx.send(work());
    });
    rx.await.unwrap_or_else(|_| Err(MobileError::Failed { reason: "Stopped.".into() }))
}

/// Android has no Keychain this crate can reach: the app hands over its
/// Keystore-backed storage before creating [`Mobile`].
#[uniffi::export(with_foreign)]
pub trait SecureStore: Send + Sync {
    fn get(&self, key: String) -> Option<Vec<u8>>;
    fn set(&self, key: String, value: Vec<u8>) -> bool;
    fn delete(&self, key: String) -> bool;
}

#[uniffi::export]
pub fn install_secure_store(store: Arc<dyn SecureStore>) {
    account::install_store(store);
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use po_client::features::session_ports::cloud_computer::Access;
    use po_workspace::cloud::auth::{
        responding_account_fixture, sign_in_fixture,
    };
    use po_workspace::cloud::auth::model::ApiRequest;
    use po_workspace::workspace::cloud::{agent_compute_api, services};
    use po_workspace::workspace::hosts::remote::Hosts;
    use po_workspace::workspace::hosts::testing::{DEVICE, fake};
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::sync::{Condvar, OnceLock};
    use std::time::{Duration, Instant};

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
        fn copy_code(&self, _computer_id: String, _code: String) {}
        fn open_url(&self, _url: String) {}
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
            broker,
            events: events.clone(),
            places: Mutex::new(places::State::default()),
            files: Mutex::default(),
            agents: agents::AgentsCore::new(Pace::FAST),
        });
        let weak_shared = Arc::downgrade(&shared);
        shared.agents.set_access_provider(Arc::new(move || {
            let s = weak_shared.upgrade()?;
            agents::capture_access(&s)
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
        assert!(!backing.entries.lock().unwrap().values().any(|v| v == b"tok"));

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
        assert!(mobile.sessions("comp-1".into()).is_empty());
        assert_eq!(mobile.files_state("comp-1".into()), FilesState::Closed);

        // Agents handle attaches cleanly via Mobile::agents.
        let agents = mobile.agents(Arc::new(NoopAgentsEvents));
        let info = agents.computer_info("comp-1".into(), "Box".into());
        assert_eq!(info.computer_id, "comp-1");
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
            mobile.account().state == AccountState::SignedIn
                && mobile.load_state() != LoadState::Idle
        }));
        assert!(mobile.account().email.as_deref().is_some_and(|e| e.contains("alice")));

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
            assert!(out_mobile.create_computer("Box".into(), "imacg3".into(), "#5D7D9C".into(), "op-1".into()).await.is_err());
            assert!(out_mobile.list_files("p1".into(), "".into()).await.is_err());
            assert!(out_mobile.read_file("p1".into(), "README.md".into()).await.is_err());
            assert!(out_mobile.versions("p1".into(), false).await.is_err());
            assert!(out_mobile.version("p1".into(), "1".repeat(40)).await.is_err());
        });
        assert!(out_mobile.open_chat("p1".into(), None, None, None, None, Arc::new(NoopChatEvents)).is_err());
        assert!(out_mobile.open_screen("p1".into(), true, Arc::new(NoopScreenEvents)).is_err());
        out_mobile.open_files("p1".into(), false);
        assert_eq!(out_mobile.files_state("p1".into()), FilesState::Closed);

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
        assert_eq!(mobile.computers()[0].id, "proj-existing");

        let created_id = runtime::get()
            .block_on(mobile.create_computer(
                "Lab".into(),
                "imacg3".into(),
                "#5D7D9C".into(),
                "op-create-1".into(),
            ))
            .expect("create_computer");
        assert_eq!(created_id, "proj-created");
        assert!(mobile.computers().iter().any(|c| c.id == "proj-created"));

        let list = runtime::get()
            .block_on(mobile.versions("proj-existing".into(), false))
            .expect("versions");
        assert_eq!(list.versions.len(), 1);
        let detail = runtime::get()
            .block_on(mobile.version("proj-existing".into(), cid))
            .expect("version detail");
        assert_eq!(detail.changes.len(), 1);
        assert_eq!(detail.changes[0].path, "README.md");

        // open_chat and open_screen succeed for a signed-in account.
        let live_chat = mobile
            .open_chat("proj-existing".into(), None, None, None, None, Arc::new(NoopChatEvents))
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
            .open_screen("proj-existing".into(), true, Arc::new(NoopScreenEvents))
            .expect("open_screen");
        live_screen.leave();
    }

    #[test]
    fn mobile_load_sessions_and_sessions_expose_host_chats_sorted_newest_first() {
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
                    if self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0 {
                        return Ok(json!({"sessions": []}));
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
                                "provider_id": po_client::features::session_ports::cloud_computer::built_in_agent(),
                                "title": "Newer",
                                "last_state": "completed",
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

        let (broker, browser) = responding_account_fixture(Arc::new(|request| match request.path.as_str() {
            "/organizations/" => Ok(json!({"data":[{"id":"org","name":"Home","is_default":true}]})),
            "/projects/" => Ok(json!({"data":[{"id":"proj-1","name":"Box","org_id":"org"}]})),
            _ => Err(auth::Error::Http(404)),
        }));
        let (mobile, events) = mobile_from_broker(broker, browser);
        mobile.refresh();
        assert!(events.wait_until(Duration::from_secs(5), |_| {
            mobile.load_state() == LoadState::Ready && mobile.computers().len() == 1
        }));
        // Reading history for a paused computer must not open a Host tunnel.
        let host = fake("/workspace".into());
        let access = Access {
            client: agent_compute_api::Client::new(Arc::new(StaticCloud::default())),
            hosts: Hosts::new(host.clone()),
        };
        mobile
            .shared
            .agents
            .set_access_provider(Arc::new(move || Some(access.clone())));

        let draft = mobile.open_chat("proj-1".into(), None, None, None, None, Arc::new(NoopChatEvents)).unwrap();
        assert!(draft.choose(Some("codex".into()), Some("selected".into()), None));
        assert!(!draft.choose(Some("unknown".into()), None, None));
        assert!(draft.choose(None, None, None));
        draft.leave();
        assert!(!draft.choose(Some("codex".into()), None, None));
        assert!(draft.send("closed".into()).is_err());
        let pinned = mobile.open_chat("proj-1".into(), Some("sess-older".into()), Some("codex".into()), None, None, Arc::new(NoopChatEvents)).unwrap();
        assert!(!pinned.choose(None, None, None));
        pinned.leave();
        mobile.load_sessions("proj-1".into());
        assert!(events.wait_until(Duration::from_secs(10), |_| {
            mobile.sessions("proj-1".into()).len() == 2
        }));
        assert_eq!(mobile.computers()[0].compute, ComputeStatus::Asleep);
        let rows = mobile.sessions("proj-1".into());
        assert_eq!(rows[0].id, "sess-newer");
        assert_eq!(rows[1].id, "sess-older");
        assert_eq!(rows[1].agent_id, "codex");
        mobile.load_sessions("proj-1".into());
        assert!(events.wait_until(Duration::from_secs(5), |_| {
            mobile.sessions("proj-1".into()).is_empty()
        }), "a refresh must observe remote deletion even while asleep");
        assert!(host.tunnels.lock().unwrap().is_empty());
    }
}
