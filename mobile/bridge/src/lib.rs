//! PuppyOne Mobile: the phone apps' orchestration over the shared core, exported to
//! Swift and Kotlin with UniFFI. The native views only draw what this hands
//! them and send it commands; every rule lives in core, as on desktop.
//!
//! - [`account`]: the auth Broker (Keychain on iOS, the app's store on
//!   Android) and its loopback PKCE sign-in; the app opens the URL it is given.
//! - [`places`]: the account's computers (each Cloud Computer is a Cloud
//!   Project, grouped by Space) and the Agent sessions on each.
//! - [`chat`]: one open chat — desktop's session client over the cloud
//!   computer's PuppyOne Server — and its conversation, projected for a phone.
//! - [`files`]: a computer's files, live from its Cloud Workspace, and its
//!   saved versions from the Control Plane.
//! - [`screen`]: a computer's live screen over core's RFB client, and the
//!   input the user sends once they take over.

mod account;
mod agents;
mod chat;
mod files;
mod file_edit;
mod file_markup;
mod markdown;
mod clients;
mod personal;
mod server_catalog;
mod places;
mod push;
mod runtime;
mod screen;

use std::sync::{Arc, Mutex};

use po_client::server_access::agent::cloud_computer::Pace;
use po_client::cloud_access::{account as auth, account::Broker};

pub use account::{AccountState, AccountInfo};
pub use agents::{
    AgentModelInfo, AgentStatusAction, AgentStatusInfo, AgentStatusTone, AgentsEvents,
    CliAgentInfo, ComputerAgentsInfo, MobileAgents, debug_demo_agents,
};
pub use chat::{
    ApprovalDecision, ApprovalInfo, ChatEvents, ChatInfo, ChatUpdate, LiveChat, StepInfo, StepLane, TurnInfo,
};
pub use file_edit::{FileEditorKind, FileSaveResult, MobileFileEdit, MobileFilePreview, MobileFileWatch, OpenFileEdit};
pub use file_markup::{FileMark, MarkKind, file_markup};
pub use files::{ChangeKind, ChangedFile, FileContent, FileEntry, FilesState, VersionInfo, VersionList};
pub use markdown::{
    MdAlign, MdBlockInfo, MdCellInfo, MdFileKind, MdSpanInfo, MdSpanKind, MdTableRowInfo,
    parse_markdown,
};
pub use clients::AccessDevice;
pub use server_catalog::{ServerAgent, ServerAgentCatalog, ServerAgentChoice, ServerAgentFeed, ServerAgentState};
pub use personal::{
    MachineSnapshot, PersonalChatProject, PersonalComputerInfo, PersonalHistoryPage, PersonalIssue,
    SharedFolder, SharedFolderInfo,
};
pub use places::{ComputerKind, ComputerInfo, ComputeStatus, LoadState, SessionActivity, SessionInfo, SpaceInfo};
pub use screen::{
    DisplayChoice, LiveScreen, ScreenEvents, ScreenImage, ScreenState, VideoOutput, VideoSize,
};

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
    /// The in-flight flag changed, independent of a successful directory read.
    SessionLoading { computer_id: String },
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
    /// Do not keep cached project names visible for this grant.
    DirectoryDenied { reason: String },
}
impl std::fmt::Display for MobileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Configuration => f.write_str("cloud configuration is missing or invalid"),
            Self::SecureStorage => f.write_str("no secure storage for the sign-in"),
            Self::Failed { reason } | Self::DirectoryDenied { reason } => f.write_str(reason),
        }
    }
}
impl std::error::Error for MobileError {}

pub(crate) struct Shared {
    deployment: Mutex<auth::deployment::DeploymentCapabilities>,
    pub broker: Arc<Broker>,
    pub events: Arc<dyn MobileEvents>,
    pub places: Mutex<places::State>,
    /// Each computer whose files were opened, and its saved versions.
    pub files: Mutex<std::collections::HashMap<String, files::Slot>>,
    /// The cloud computers' Agents (built-in PuppyOne Agent and pinned CLIs),
    /// run by each computer's PuppyOne Server.
    pub agents: Arc<agents::AgentsCore>,
}

impl Shared {
    fn capabilities(&self) -> auth::deployment::DeploymentCapabilities {
        *self.deployment.lock().unwrap()
    }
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
        let deployment = Mutex::new(environment.initial_capabilities());
        let (broker, browser) = Broker::native(environment).map_err(|e| match e {
            auth::Error::Unsupported => MobileError::SecureStorage,
            other => MobileError::Failed { reason: format!("{other:?}") },
        })?;
        let shared = Arc::new(Shared {
            deployment,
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

    // MARK: computers and sessions

    /// Reloads the account's Spaces and computers.
    pub fn refresh(&self) {
        account::refresh_computers(&self.shared);
    }
    pub fn load_state(&self) -> LoadState {
        self.shared.places.lock().unwrap().load.clone()
    }
    pub fn spaces(&self) -> Vec<SpaceInfo> {
        self.shared.places.lock().unwrap().spaces.clone()
    }
    pub fn machine_snapshot(&self) -> MachineSnapshot {
        personal::snapshot(&self.shared)
    }
    pub fn refresh_personal(&self) { personal::refresh(&self.shared); }
    pub async fn personal_computers(&self) -> Result<Vec<PersonalComputerInfo>, MobileError> {
        personal::catalog(self.shared.clone()).await
    }
    pub fn computers(&self) -> Vec<ComputerInfo> {
        self.shared.places.lock().unwrap().computers.clone()
    }
    /// Older clients create in the default organization only.
    pub async fn create_computer(
        &self,
        name: String,
        shape: String,
        color: String,
        operation: String,
    ) -> Result<String, MobileError> {
        let s = self.shared.clone();
        blocking(move || places::create_computer(&s, &name, &shape, &color, &operation, None)).await
    }
    /// Pin the user's selected organization to the retryable create intent.
    pub async fn create_computer_in_organization(
        &self,
        organization_id: String,
        name: String,
        shape: String,
        color: String,
        operation: String,
    ) -> Result<String, MobileError> {
        let s = self.shared.clone();
        blocking(move || places::create_computer(
            &s, &name, &shape, &color, &operation, Some(&organization_id),
        )).await
    }
    /// Loads (or reloads) the sessions on one computer.
    pub fn load_sessions(&self, computer_id: String) {
        places::load_sessions(&self.shared, computer_id);
    }
    pub fn sessions_loading(&self, computer_id: String) -> bool {
        places::sessions_loading(&self.shared, &computer_id)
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
    /// is with that CLI on the computer's PuppyOne Server (core's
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
            po_client::application::account::wake_policy::ComputeSurface::Files.wake_reason(),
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
    pub fn open_personal_screen(&self, computer_id: String, events: Arc<dyn ScreenEvents>, output: Arc<dyn VideoOutput>) -> Result<Arc<LiveScreen>, MobileError> {
        let flags = self.shared.capabilities();
        if !flags.personal_computers || !flags.screen_relay {
            return Err(MobileError::Failed { reason: "Personal screen relay is disabled.".into() });
        }
        screen::open_personal(&self.shared, computer_id, events, output)
    }

    pub fn open_screen(
        &self,
        computer_id: String,
        rgba: bool,
        events: Arc<dyn ScreenEvents>,
    ) -> Result<Arc<LiveScreen>, MobileError> {
        if !self.shared.capabilities().cloud_screen {
            return Err(MobileError::Failed { reason: "Cloud screens are disabled.".into() });
        }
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
#[path = "../../../tests/regression/workbench/unit/po_mobile/lib.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../tests/regression/workbench/integration/po_mobile/personal.rs"]
mod integration_tests;
