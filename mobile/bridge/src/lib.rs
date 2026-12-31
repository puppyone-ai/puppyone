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
mod appearance;
mod chat;
mod creation;
mod directory;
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

use po_client::application::computers::cloud::Pace;
use po_client::cloud_access::{account as auth, account::Broker};

pub use account::{AccountInfo, AccountState, AccountTransition, account_transition};
pub use appearance::{
    AppearanceInUse, AppearanceSuggestions, ComputerMarkInfo, ComputerMarks, computer_marks,
    suggest_appearance,
};
pub use creation::{CreationIntent, CreationOptions, CreationProblem, creation_options, prepare_cloud_creation};
pub use directory::{
    DirectoryStatus, ListedSession, MachineTarget, SessionAnchor, SessionPlacement,
    reconcile_chat_directory,
};
pub use agents::{
    AgentModelInfo, AgentStatusInfo, AgentStatusTone, AgentsEvents,
    CliAgentInfo, ComputerAgentsInfo, MobileAgents, debug_demo_agents,
};
pub use chat::{
    ApprovalDecision, ApprovalInfo, ChatEvents, ChatInfo, ChatProgress, ChatUpdate, LiveChat,
    MessageDelivery, OutgoingInfo, StepInfo, StepLane, TurnInfo,
};
pub use file_edit::{FileEditorKind, FileSaveResult, MobileFileEdit, MobileFilePreview, MobileFileWatch, OpenFileEdit};
pub use file_markup::{FileMark, MarkKind, file_markup};
pub use files::{
    ChangeKind, ChangedFile, FileContent, FileEntry, FilesState, VersionInfo, VersionList,
    file_display_kind,
};
pub use markdown::{
    MdAlign, MdBlockInfo, MdCellInfo, MdFileKind, MdSpanInfo, MdSpanKind, MdTableRowInfo,
    parse_markdown,
};
pub use clients::AccessDevice;
pub use server_catalog::{ServerAgent, ServerAgentCatalog, ServerAgentChoice, ServerAgentFeed, ServerAgentState, ServerDraft, StarterPreference};
pub use personal::{
    MachineSnapshot, PersonalChatProject, PersonalComputerInfo, PersonalHistoryPage, PersonalIssue,
    PersonalHistoryChange, PersonalHistoryUpdate, ServerHistoryFeed, follow_personal_history,
    SharedFolder, SharedFolderInfo,
};
pub use places::{CloudSessionPage, ComputerKind, ComputerInfo, ComputeStatus, LoadState, SessionActivity, SessionInfo, SpaceInfo};
pub use screen::{
    DisplayChoice, LiveScreen, ScreenControl, ScreenEvents, ScreenImage, ScreenState, VideoOutput, VideoSize,
};

uniffi::setup_scaffolding!();

/// What changed; the app reads the new state with the matching getter.
#[derive(uniffi::Enum, Clone, Debug)]
pub enum Change {
    /// Read the latest snapshot and reconcile it against the previous login.
    /// Repeated or coalesced notifications have the same effect.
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
    /// Decisions use `problem`. Only the label uses the translated `reason`.
    Creation { problem: CreationProblem, reason: String },
}
impl std::fmt::Display for MobileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Configuration => f.write_str("cloud configuration is missing or invalid"),
            Self::SecureStorage => f.write_str("no secure storage for the sign-in"),
            Self::Failed { reason } | Self::DirectoryDenied { reason }
            | Self::Creation { reason, .. } => f.write_str(reason),
        }
    }
}
impl std::error::Error for MobileError {}

pub(crate) struct Shared {
    deployment: po_client::application::deployment::DeploymentMonitor,
    // Revoking either directory must leave the other transport running.
    personal_connections: Mutex<po_client::application::computers::access::ComputerAccess>,
    pub broker: Arc<Broker>,
    pub events: Arc<dyn MobileEvents>,
    pub places: Mutex<places::State>,
    /// Each computer whose files were opened, and its saved versions.
    pub files: Mutex<files::Sessions>,
    /// The cloud computers' Agents (built-in PuppyOne Agent and pinned CLIs),
    /// run by each computer's PuppyOne Server.
    pub agents: Arc<agents::AgentsCore>,
}

impl Shared {
    fn directories(&self) -> po_client::application::deployment::ComputerDirectories {
        po_client::application::deployment::ComputerDirectories::offered(self.capabilities())
    }

    fn capabilities(&self) -> auth::deployment::DeploymentCapabilities {
        self.deployment.current().capabilities()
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
        let (broker, browser) = Broker::native(environment).map_err(|e| match e {
            auth::Error::Unsupported => MobileError::SecureStorage,
            other => MobileError::Failed { reason: format!("{other:?}") },
        })?;
        let deployment = po_client::application::deployment::DeploymentMonitor::start_on(
            &broker, runtime::get().handle(),
        );
        let shared = Arc::new(Shared {
            deployment,
            personal_connections: Mutex::default(),
            broker,
            events,
            places: Mutex::new(places::State::default()),
            files: Mutex::default(),
            agents: agents::AgentsCore::new(Pace::REAL),
        });
        let weak_shared = Arc::downgrade(&shared);
        shared.agents.set_access_provider(Arc::new(move |project| {
            let s = weak_shared.upgrade()?;
            agents::capture_access(&s, project)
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
        self.shared.places().load.clone()
    }
    pub fn spaces(&self) -> Vec<SpaceInfo> {
        if self.shared.directories().cloud() { self.shared.places().spaces.clone() } else { Vec::new() }
    }
    pub fn machine_snapshot(&self) -> MachineSnapshot {
        personal::snapshot(&self.shared)
    }
    pub fn refresh_personal(&self) { personal::refresh(&self.shared); }
    pub async fn personal_computers(&self) -> Result<Vec<PersonalComputerInfo>, MobileError> {
        personal::catalog(self.shared.clone()).await
    }
    pub fn computers(&self) -> Vec<ComputerInfo> {
        if self.shared.directories().cloud() { self.shared.places().computers.clone() } else { Vec::new() }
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
    pub async fn create_cloud_computer(&self, intent: CreationIntent) -> Result<String, MobileError> {
        if !intent.valid_operation() {
            return Err(CreationProblem::Other.into());
        }
        let organization = intent.organization_id.ok_or(CreationProblem::ScopeChanged)?;
        let s = self.shared.clone();
        blocking(move || places::create_computer(
            &s, &intent.name, &intent.shape, &intent.color, &intent.operation, Some(&organization),
        )).await
    }
    /// Loads (or reloads) the sessions on one computer.
    pub fn load_sessions(&self, target: MachineTarget) {
        places::load_sessions(&self.shared, target);
    }
    pub fn sessions_loading(&self, computer_id: String) -> bool {
        places::sessions_loading(&self.shared, &computer_id)
    }
    pub fn session_page(&self, target: MachineTarget) -> Option<CloudSessionPage> {
        places::session_page(&self.shared, &target)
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
        target: MachineTarget,
        session_id: Option<String>,
        cli_id: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        events: Arc<dyn ChatEvents>,
    ) -> Result<Arc<LiveChat>, MobileError> {
        chat::open(&self.shared, target, session_id, cli_id, model, effort, events)
    }

    // MARK: files and saved versions

    /// Opens the computer's files (may wake it, as opening it on desktop
    /// does); `again` reopens files that are already open. Progress arrives as
    /// [`Change::Files`].
    pub fn open_files(&self, target: MachineTarget, again: bool) {
        files::open(
            &self.shared,
            target,
            po_client::application::account::wake_policy::ComputeSurface::Files.wake_reason(),
            again,
        );
    }
    pub fn files_state(&self, target: MachineTarget) -> FilesState {
        files::state(&self.shared, &target)
    }
    /// One folder of an open computer (`""` is its root).
    pub async fn list_files(&self, target: MachineTarget, path: String) -> Result<Vec<FileEntry>, MobileError> {
        let s = self.shared.clone();
        blocking(move || files::list(&s, &target, &path)).await
    }
    pub async fn read_file(&self, target: MachineTarget, path: String) -> Result<FileContent, MobileError> {
        let s = self.shared.clone();
        blocking(move || files::read(&s, &target, &path)).await
    }
    /// Saved versions, newest first: the first page, or one more when `more`.
    pub async fn versions(&self, target: MachineTarget, more: bool) -> Result<VersionList, MobileError> {
        let s = self.shared.clone();
        let project = files::history_project(&s, &target)?;
        blocking(move || files::versions_for(&s, &target, more, project)).await
    }
    /// One saved version with the files it changed.
    pub async fn version(&self, target: MachineTarget, version_id: String) -> Result<VersionInfo, MobileError> {
        let s = self.shared.clone();
        let project = files::history_project(&s, &target)?;
        blocking(move || files::version_for(&s, &target, &version_id, project)).await
    }

    // MARK: screen

    /// Open one admitted screen. Native video is preferred for both personal
    /// displays and Cloud Computers. Only a Cloud ticket can authorize raw frames.
    pub fn open_screen(
        &self,
        target: MachineTarget,
        rgba: bool,
        events: Arc<dyn ScreenEvents>,
        output: Option<Arc<dyn VideoOutput>>,
    ) -> Result<Arc<LiveScreen>, MobileError> {
        screen::open(&self.shared, target, rgba, events, output)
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
