//! The project this window shows and how it came to show it
//! (`WindowWorkspaceState`, `useWorkspaceSession`, `ProjectNavigation`):
//! entering a folder or a Cloud project, the launch's restore of the last
//! one, the folder picker, a failed or refused opening, the account a
//! hosted Project was opened under, and the wait while one is on its way
//! ([`preparation`]).
//!
//! [`ProjectLifecycle`] is an entity over the window's documents runtime.
//! The window pumps it ([`ProjectLifecycle::pump`]) and hands what came of
//! the pump ([`Pumped`]) to the owners that show it; what the picker finds
//! later arrives as a [`ProjectEvent`].
mod notices;
mod opening_focus;
mod preparation;

use super::session::DocumentSession;
use crate::documents::Intent;
use crate::features::settings::{PreferencesStore, WorkspaceView};
use crate::file_bench::workbench::resource_operations::Outcome;
use crate::file_bench::workbench::runtime::FailedCloudOpen;
use crate::model::Node;
use crate::workspace;
use crate::workspace::Workspace;
use po_client::application::computers::WorkspaceTarget;
use gpui::{prelude::*, *};
use std::{path::PathBuf, sync::Arc};

/// Seeded local Agent chat handoff queued by `AgentProjectStartDialog` until
/// its newly created project folder finishes entering this window.
#[derive(Clone, Debug)]
pub(super) struct PendingAgentStart {
    pub root: PathBuf,
    pub runtime_id: String,
    pub prompt: String,
}

pub(super) enum WorkspaceNotice {
    Message(String),
    Hours { project: String },
}

/// The project this window shows and how it came to show it: its name, the
/// hosted Project and the account it opened under, the launch's restore of
/// the last project, the document to open first, and the notices about the
/// workspace. The documents themselves are the runtime's.
#[derive(Default)]
pub(super) struct WindowProject {
    /// The shown project's name (the Header's project button).
    pub name: String,
    /// The hosted Project this window opened (links, Share, History).
    pub cloud: Option<String>,
    /// The other computer's folder this window opened, and its name.
    pub device: Option<(po_client::cloud_access::catalog::RemoteFolder, String)>,
    /// The account (user, session generation, API) the Cloud this window
    /// opened, prepares or keeps alive belongs to.
    pub authority: Option<String>,
    /// Launch without a project: open the last active one once preferences
    /// load (`readLastActiveWorkspaceComposition`).
    pub restore_last: bool,
    /// The launch's last Project is opening (`RestoringWorkspaceScreen`).
    pub restoring_open: bool,
    /// The project's document to open first (`initialOpenPath`), relative
    /// to the project.
    pub open_first: Option<PathBuf>,
    /// A file a chat named by its path on another computer, to find once that
    /// computer's folder is in.
    pub open_link: Option<(WorkspaceTarget, String)>,
    /// Seeded local Agent session to open once `root` enters.
    pub pending_agent_start: Option<PendingAgentStart>,
    /// A hosted Agent conversation a link named, to show once its Project
    /// (the first) enters this window.
    pub pending_agent_session: Option<(String, String)>,
    /// A hosted Cloud Project whose `+` button was clicked in the Agent sidebar
    /// before that project was active; opens a fresh Team Channel once entered.
    pub pending_new_hosted_chat: Option<String>,
    /// A published import remains owned by its dialog until opening succeeds.
    pub pending_import: Option<(PathBuf, Arc<std::sync::atomic::AtomicBool>)>,
    /// How many projects this window has entered (`workspaceEntryIntent`).
    pub entries: u64,
    /// `workspaceSurfaceError`: the workspace's change subscription failed.
    pub notice: Option<WorkspaceNotice>,
    /// The hosted Project shown is reconnecting on its own after its lease
    /// ended (a quiet notice, no Retry).
    pub reconnecting: bool,
    /// The visual fixture project shows (captures and tests start on it).
    pub fixture: bool,
    /// Only a matching sidebar navigation may suppress the window-wide
    /// preparation surface and focus handoff. A normal project open never does.
    silent_switch: Option<WorkspaceTarget>,
    /// File/folder creation clicked while an optimistic ADE switch or quiet
    /// Cloud lease recovery was still entering the target workspace.
    pub pending_create: Option<(crate::features::create_new::Entry, PathBuf)>,
}

/// What the picker found, later, and what the notices ask.
pub(super) enum ProjectEvent {
    ReviewHours(String),
    /// The folder picker closed: the window pumps the runtime again.
    Picked,
    Error(String),
    /// The workspace notice's Retry (`resumeWorkspace`).
    Retry,
}

/// What one pump of the runtime brought.
#[derive(Default)]
pub(super) struct Pumped {
    /// A local project that could not open, and why.
    pub failure: Option<(PathBuf, String)>,
    pub device_failure: Option<(WorkspaceTarget, String)>,
    /// A Cloud opening that failed: the Project and why.
    pub cloud_failure: Option<FailedCloudOpen>,
    /// Live server boot stage of an in-flight Cloud opening: `(project_id, stage)`.
    pub cloud_boot_stage: Option<(String, po_client::cloud_access::opening::BootStage)>,
    /// A close a document could not finish (`finishInterceptedClose`).
    pub close_refused: bool,
    /// Resource operations that finished, by owner.
    pub operations: Vec<(String, Outcome)>,
    /// A project was entered: its workspace and first listing.
    pub entered: Option<(Arc<Workspace>, Vec<Node>)>,
    /// Cloud workspaces speculatively pre-warmed off the critical path.
    pub prewarmed: Vec<(Arc<Workspace>, Vec<Node>)>,
    pub failed_prewarms: Vec<FailedCloudOpen>,
    /// Cloud projects whose workspace lease was lost (idle sleep / replacement)
    /// so `MachinePool` resets Compute Plane to `Cold` and detaches stale `workbench_id`.
    pub lost_cloud_projects: Vec<String>,
    /// A folder's listing.
    pub children: Option<(PathBuf, workspace::Result<Vec<Node>>)>,
    /// Another document came to the front: its path in the project.
    pub revealed: Option<PathBuf>,
}

pub(super) struct ProjectLifecycle {
    docs: Entity<DocumentSession>,
    preferences: Entity<PreferencesStore>,
    pub record: WindowProject,
    /// The folder picker is open.
    pub picking: bool,
    /// The person asked for the Homepage over the open project.
    pub home: bool,
    /// The window is a file window: its folder is not a project to
    /// remember.
    pub file_window: bool,
    /// `useHostFolderRestore`: the launch restored nothing else, so the
    /// other computer's folder this account last had open may reopen, once.
    pub device_restore: bool,
    /// The hosted Project's last quiet reopen, so one that keeps losing its
    /// lease asks the person instead of reopening in a loop.
    reopened_at: Option<std::time::Instant>,
    /// It lost its lease again too soon: the notice's Retry is the person's.
    reopen_declined: bool,
    /// A Cloud project chosen while the session was still being restored: it
    /// opens once the session is known, unless the person went elsewhere.
    pub awaiting_session: Option<String>,
    /// Whether `awaiting_session` should open silently in ADE View.
    awaiting_session_silent: bool,
    /// The keyboard while a project opens.
    opening_focus: opening_focus::OpeningFocus,
}

/// `cloudSessionRestoring`: Cloud is on and its session is not known yet.
fn session_restoring(cx: &App) -> bool {
    use po_client::cloud_access::account::Status;
    crate::features::cloud::account::available(cx)
        && matches!(
            crate::features::cloud::account::status(cx),
            None | Some(Status::Restoring)
        )
}

/// A hosted Project that loses its lease again within this long of a quiet
/// reopen is not reopened again on its own.
const QUIET_REOPEN_INTERVAL: std::time::Duration = std::time::Duration::from_secs(120);
impl EventEmitter<ProjectEvent> for ProjectLifecycle {}

impl ProjectLifecycle {
    /// A window's project: the fixture's for captures and tests, else none
    /// yet (a launch's `PUPPYONE_FILE` opens first once one is in).
    pub fn new(
        docs: Entity<DocumentSession>,
        preferences: Entity<PreferencesStore>,
        fixture: bool,
    ) -> Self {
        let record = WindowProject {
            name: if fixture {
                "puppyone".into()
            } else {
                String::new()
            },
            open_first: if cfg!(test) {
                None
            } else {
                std::env::var_os("PUPPYONE_FILE").map(PathBuf::from)
            },
            fixture,
            ..Default::default()
        };
        Self {
            docs,
            preferences,
            record,
            picking: false,
            home: false,
            file_window: false,
            device_restore: false,
            reopened_at: None,
            reopen_declined: false,
            awaiting_session: None,
            awaiting_session_silent: false,
            opening_focus: Default::default(),
        }
    }
    pub(super) fn files<'a>(
        &self,
        cx: &'a App,
    ) -> &'a crate::file_bench::workbench::runtime::Runtime {
        self.docs.read(cx)
    }
    /// The local project this window shows.
    pub fn root(&self, cx: &App) -> Option<PathBuf> {
        self.files(cx)
            .workspace
            .as_ref()
            .and_then(|ws| ws.local_root().map(PathBuf::from))
    }
    /// The hosted Project this window shows (a Cloud workspace, no local root).
    pub fn hosted(&self, cx: &App) -> Option<String> {
        self.files(cx)
            .workspace
            .as_ref()
            .filter(|ws| ws.local_root().is_none() && !Self::on_device(ws))
            .and(self.record.cloud.clone())
    }
    fn on_device(ws: &Workspace) -> bool {
        matches!(
            ws.target(),
            Some(po_client::application::computers::WorkspaceTarget::Remote { .. })
        )
    }
    /// The other computer's folder this window shows.
    pub fn device(&self, cx: &App) -> Option<po_client::cloud_access::catalog::RemoteFolder> {
        let ws = self.files(cx).workspace.as_ref()?;
        let (remote, _) = self.record.device.as_ref()?;
        ws.matches_remote(&remote.device, &remote.folder)
            .then(|| remote.clone())
    }
    /// A project is on its way into this window.
    pub fn opening(&self, cx: &App) -> bool {
        let files = self.files(cx);
        files.cloud_opening().is_some()
            || files.preparing_root().is_some()
            || files.preparing_device().is_some()
    }
    /// The right drawer owns the pending state for Agent sidebar navigation.
    pub fn silent_opening(&self, cx: &App) -> bool {
        let files = self.files(cx);
        match self.record.silent_switch.as_ref() {
            Some(WorkspaceTarget::Local(root)) => files.preparing_root() == Some(root.as_path()),
            Some(WorkspaceTarget::Cloud(id)) => {
                self.record.cloud.as_ref() == Some(id) && files.cloud_opening().is_some()
            }
            Some(WorkspaceTarget::Remote {
                device_id,
                folder_id,
            }) => {
                files.preparing_device() == Some(folder_id.as_str())
                    && self.record.device.as_ref().is_some_and(|(remote, _)| {
                        remote.device == *device_id && remote.folder == *folder_id
                    })
            }
            None => false,
        }
    }
    /// `RestoringWorkspaceScreen`: while the launch reopens the last Project
    /// the window shows a quiet loading mark, never the Homepage.
    pub fn restoring(&self, cx: &App) -> bool {
        self.files(cx).workspace.is_none()
            && (self.record.restore_last || self.record.restoring_open)
    }

    /// Polls the runtime and keeps the record: a project entered names the
    /// window (and is remembered), a failed restore ends the wait, and the
    /// document to open first opens once the project is in.
    pub fn pump(&mut self, cx: &mut Context<Self>) -> Pumped {
        let previous = self.files(cx).opened().map(|(id, _)| id.to_owned());
        let pending_device = self.files(cx).preparing_device().is_some();
        let mut pumped = self.docs.update(cx, |d, _| {
            d.poll();
            Pumped {
                failure: d.root_failure.take(),
                device_failure: None,
                cloud_failure: None,
                cloud_boot_stage: d.cloud_boot_stage(),
                close_refused: std::mem::take(&mut d.close_refused),
                operations: std::mem::take(&mut d.operation_results),
                entered: None,
                prewarmed: d.take_prewarmed(),
                failed_prewarms: std::mem::take(&mut d.failed_prewarms),
                lost_cloud_projects: Vec::new(),
                children: d.children_update.take(),
                revealed: None,
            }
        });
        if pending_device
            && self.files(cx).preparing_device().is_none()
            && let Some(target @ WorkspaceTarget::Remote { .. }) = self.record.silent_switch.clone()
            && self.files(cx).tree_update.is_none()
            // The Files pane owns a silent switch failure. Do not also
            // cover the chat's Retry action with the global file dialog.
            && let Some(message) = self.docs.update(cx, |d, _| d.error.take())
        {
            self.record.silent_switch = None;
            self.record.pending_create = None;
            pumped.device_failure = Some((target, message));
        }
        if pumped.failure.is_some() {
            self.record.restoring_open = false;
            self.record.silent_switch = None;
            self.record.pending_create = None;
        }
        if self.record.restoring_open && self.files(cx).workspace.is_some() {
            self.record.restoring_open = false;
        }
        if let Some(failed) = self.docs.update(cx, |d, _| d.take_cloud_failure())
            && self.record.cloud.as_ref() == Some(&failed.project)
            && crate::features::cloud::account::broker_and_binding(cx).is_some_and(|(_, b)| {
                crate::documents::AuthorityKey::from_binding(&b) == failed.authority
            })
        {
            self.record.silent_switch = None;
            self.record.pending_create = None;
            pumped.cloud_failure = Some(failed);
        }
        if pumped.close_refused {
            self.docs.update(cx, |d, _| d.error = None);
        }
        let (reopened, recovery_failed_project) = self.reopened(cx);
        if let Some(failed_project) = recovery_failed_project {
            self.docs
                .update(cx, |d, _| d.evict_cloud_project(&failed_project));
            pumped.lost_cloud_projects.push(failed_project);
        }
        if let Some(nodes) = self.docs.update(cx, |d, _| d.tree_update.take()) {
            let ws = self.files(cx).workspace.clone().unwrap();
            self.record.name = ws.name().to_owned();
            self.record.silent_switch = None;
            // A quiet reopen rebinds what shows; nothing was entered.
            if !reopened {
                self.record.entries += 1;
                self.record.fixture = false;
                self.home = false;
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or_default();
            // Another computer's folder is remembered as that computer's, for
            // the account (`recordRecentHostFolder`).
            if !cfg!(test)
                && let Some((remote, name)) = self.record.device.clone()
                && ws.matches_remote(&remote.device, &remote.folder)
                && let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx)
            {
                crate::features::computers::remember(crate::features::computers::Recent {
                    deployment: binding.environment.api().to_owned(),
                    account_id: binding.user.clone(),
                    device_id: remote.device,
                    folder_id: remote.folder,
                    name,
                    computer_name: remote.computer_name,
                    writable: remote.writable,
                });
            }
            // A file window's folder is not a project to remember.
            if !cfg!(test)
                && !self.file_window
                && let Some(opened) = ws.local_root().map(PathBuf::from)
            {
                // A remembered folder that moved here is followed, not
                // listed twice (its file-system identity).
                let identity = crate::platform::folder_availability::identity(&opened);
                self.preferences.update(cx, |p, cx| {
                    p.change(
                        |p| {
                            p.remember_found_project(&opened, identity, now, |path| {
                                std::fs::symlink_metadata(path).is_err()
                            })
                        },
                        cx,
                    )
                });
            }
            pumped.entered = Some((ws, nodes));
        }
        if let Some((id, relative)) = self.files(cx).opened()
            && previous.as_deref() != Some(id)
        {
            pumped.revealed = Some(relative.to_path_buf());
        }
        if self.files(cx).workspace.is_some()
            && !self.files(cx).busy()
            && let Some(path) = self.record.open_first.take()
        {
            self.docs.update(cx, |d, _| d.begin(Intent::OpenFile(path)));
        }
        pumped
            .lost_cloud_projects
            .extend(self.docs.update(cx, |d, _| d.prune_lost_cloud_projects()));
        self.reopen_lost(cx);
        pumped
    }
    /// How a quiet reopen ended: `(rebound, failed_project)` where `rebound`
    /// is `true` when it rebound the Project shown, and `failed_project` is
    /// `Some(project_id)` once when recovery failed so `MachinePool` resets
    /// Compute Plane to `Cold` and detaches stale `workbench_id`.
    fn reopened(&mut self, cx: &mut Context<Self>) -> (bool, Option<String>) {
        let Some(outcome) = self.docs.update(cx, |d, _| d.take_recovery()) else {
            return (false, None);
        };
        self.record.reconnecting = false;
        let fields = match &outcome {
            Ok(()) => vec![("outcome", "rebound")],
            Err(error) => vec![("outcome", "failed"), ("error", error.message.as_str())],
        };
        crate::platform::diagnostics::note("[cloud-recovery] quiet reopen ended", &fields);
        match outcome {
            Ok(()) => {
                self.record.notice = None;
                (true, None)
            }
            Err(error) => {
                self.reopen_declined = true;
                let hosted = self.hosted(cx);
                self.record.notice = Some(match &hosted {
                    Some(project)
                        if error.code == Some("workspace-hours-exhausted")
                            && self.hours_target_current(project, cx) =>
                    {
                        WorkspaceNotice::Hours {
                            project: project.clone(),
                        }
                    }
                    _ => WorkspaceNotice::Message(
                        crate::localization::t("native.cloud.reconnectFailed").into(),
                    ),
                });
                cx.notify();
                (false, hosted)
            }
        }
    }
    pub(super) fn hours_target_current(&self, project: &str, cx: &App) -> bool {
        use crate::features::{cloud, flags};
        !self.home
            && !self.opening(cx)
            && flags::payments_enabled(&self.preferences, cx)
            && flags::cloud_enabled(&self.preferences, cx)
            && self.hosted(cx).as_deref() == Some(project)
            && cloud::owner_of(project, cx).is_some()
            && self
                .files(cx)
                .workspace
                .as_ref()
                .and_then(|ws| ws.agent_target())
                .is_some_and(|target| {
                    target.project == project
                        && cloud::account::broker_and_binding(cx)
                            .is_some_and(|(_, current)| current == target.binding)
                })
    }
    /// The service ended the lease of the hosted Project shown (it was
    /// replaced or retired while open): it reopens quietly, its documents
    /// rebound with their drafts. One that loses it again within
    /// [`QUIET_REOPEN_INTERVAL`] asks the person (the notice's Retry); a
    /// signed-out or other account's window is the account's to close.
    pub fn reopen_lost(&mut self, cx: &mut Context<Self>) {
        if !self.files(cx).lease_lost() {
            self.reopen_declined = false;
            return;
        }
        if self.files(cx).recovering() || self.reopen_declined || self.opening(cx) {
            return;
        }
        let Some(project) = self.hosted(cx) else {
            return;
        };
        let account = super::cloud_authority::account_key(cx);
        if account.is_none() || account != self.record.authority {
            return;
        }
        let Some((broker, binding)) = crate::features::cloud::account::broker_and_binding(cx)
        else {
            return;
        };
        let now = std::time::Instant::now();
        if self
            .reopened_at
            .is_some_and(|at| now.duration_since(at) < QUIET_REOPEN_INTERVAL)
        {
            self.reopen_declined = true;
            self.record.reconnecting = false;
            self.record.notice = Some(WorkspaceNotice::Message(
                crate::localization::t("native.cloud.reconnectFailed").into(),
            ));
            crate::platform::diagnostics::note(
                "[cloud-recovery] lease lost again; asking the person",
                &[],
            );
            cx.notify();
            return;
        }
        self.reopened_at = Some(now);
        self.record.reconnecting = true;
        self.record.notice = None;
        crate::platform::diagnostics::note("[cloud-recovery] lease lost; reopening quietly", &[]);
        self.docs
            .update(cx, |d, _| d.recover_cloud(broker, binding, project));
        cx.notify();
    }
    /// Switch to a remembered project (`onSelectProject`): the one shown
    /// leaves the Homepage; another starts opening.
    pub fn open_project(&mut self, path: PathBuf, cx: &mut Context<Self>) -> bool {
        self.open_project_inner(path, false, cx)
    }
    /// Switches the underlying file workspace to local `path` without covering
    /// the live Agent workbench with a full-window preparation screen.
    pub fn open_project_silently(&mut self, path: PathBuf, cx: &mut Context<Self>) -> bool {
        self.open_project_inner(path, true, cx)
    }
    pub fn cancel_superseded(&mut self, next: &WorkspaceTarget, cx: &mut Context<Self>) {
        if self
            .record
            .silent_switch
            .as_ref()
            .is_some_and(|target| target != next)
        {
            self.record.open_first = None;
            self.record.open_link = None;
            self.cancel_workspace_opening(cx);
        }
    }
    /// Returning to the current workspace supersedes any in-flight switch.
    pub fn cancel_workspace_opening(&mut self, cx: &mut Context<Self>) {
        self.awaiting_session = None;
        self.awaiting_session_silent = false;
        self.record.silent_switch = None;
        self.record.pending_agent_session = None;
        self.record.pending_new_hosted_chat = None;
        self.record.pending_create = None;
        self.docs.update(cx, |d, _| d.cancel_workspace_opening());
        cx.notify();
    }
    fn open_project_inner(&mut self, path: PathBuf, silent: bool, cx: &mut Context<Self>) -> bool {
        self.awaiting_session = None;
        self.awaiting_session_silent = false;
        self.record.silent_switch = None;
        self.record.pending_agent_session = None;
        self.record.pending_new_hosted_chat = None;
        if !silent {
            self.record.pending_create = None;
        }
        if self.files(cx).cloud_opening().is_some() {
            self.docs.update(cx, |d, _| d.cancel_cloud());
        }
        let files = self.files(cx);
        if files
            .workspace
            .as_ref()
            .is_some_and(|ws| ws.local_root() == Some(path.as_path()))
        {
            self.home = false;
            self.record.silent_switch = None;
        } else if !self.picking && !files.navigation_blocked() {
            self.home = false;
            self.record.silent_switch = silent.then(|| WorkspaceTarget::Local(path.clone()));
            // `ProjectNavigation.select`: a newer choice replaces the one
            // still opening.
            self.docs
                .update(cx, |d, _| d.begin(Intent::OpenFolder(path)));
        } else {
            return false;
        }
        cx.notify();
        true
    }
    /// A project just created opens here on `open`.
    pub fn open_created(&mut self, path: PathBuf, open: Option<PathBuf>, cx: &mut Context<Self>) {
        self.open_project(path, cx);
        if self.files(cx).busy() {
            self.record.open_first = open;
        }
    }
    /// Explicit Cloud opening of a hosted Project root in this window;
    /// `Err` with what to say when nobody is signed in.
    pub fn open_cloud(&mut self, project: String, cx: &mut Context<Self>) -> Result<(), String> {
        self.open_cloud_inner(project, false, cx)
    }
    /// Connects a Cloud Machine quietly in the background for ADE View without
    /// covering the live Agent canvas with a full-window preparation overlay.
    pub fn open_cloud_silently(
        &mut self,
        project: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.open_cloud_inner(project, true, cx)
    }
    fn open_cloud_inner(
        &mut self,
        project: String,
        silent: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // A link's conversation belongs to the Project it named only.
        if self
            .record
            .pending_agent_session
            .as_ref()
            .is_some_and(|(pending, _)| *pending != project)
        {
            self.record.pending_agent_session = None;
        }
        // `ProjectNavigation.select`: the same target while it is pending
        // joins that opening; another one replaces it.
        // Waits for a session still being restored instead of saying that
        // nobody is signed in.
        if crate::features::cloud::account::broker_and_binding(cx).is_none()
            && session_restoring(cx)
        {
            self.awaiting_session = Some(project);
            self.awaiting_session_silent = silent;
            cx.notify();
            return Ok(());
        }
        self.awaiting_session = None;
        self.awaiting_session_silent = false;
        let account = super::cloud_authority::account_key(cx);
        if self.files(cx).cloud_opening().is_some()
            && self.record.cloud.as_deref() == Some(project.as_str())
            && self.record.authority == account
            && account.is_some()
        {
            self.record.silent_switch = silent.then_some(WorkspaceTarget::Cloud(project));
            cx.notify();
            return Ok(());
        }
        self.record.cloud = Some(project.clone());
        self.record.device = None;
        self.record.authority = account;
        let Some((broker, binding)) = crate::features::cloud::account::broker_and_binding(cx)
        else {
            self.record.silent_switch = None;
            return Err(crate::localization::t("cloud.message.project-sign-in-required").into());
        };
        self.record.silent_switch = silent.then(|| WorkspaceTarget::Cloud(project.clone()));
        self.docs
            .update(cx, |d, _| d.open_cloud(broker, binding, project));
        cx.notify();
        Ok(())
    }
    /// The session became known: a Cloud project chosen while it was being
    /// restored opens now, or says that nobody is signed in.
    pub fn session_settled(&mut self, cx: &mut Context<Self>) -> Option<Result<(), String>> {
        if session_restoring(cx) {
            return None;
        }
        let project = self.awaiting_session.take()?;
        let silent = std::mem::take(&mut self.awaiting_session_silent);
        Some(self.open_cloud_inner(project, silent, cx))
    }
    /// Another of the owner's computers' folder, in this window
    /// (`selectHostFolder`); `Err` with what to say when it cannot be
    /// reached from this account.
    pub fn open_device(
        &mut self,
        device_id: &str,
        folder_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.open_device_inner(device_id, folder_id, false, cx)
    }
    pub fn open_device_silently(
        &mut self,
        device_id: &str,
        folder_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.open_device_inner(device_id, folder_id, true, cx)
    }
    fn open_device_inner(
        &mut self,
        device_id: &str,
        folder_id: &str,
        silent: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx) else {
            return Err(crate::localization::t("cloud.message.project-sign-in-required").into());
        };
        let denied = || crate::localization::t("hosts.folder.denied").to_string();
        let catalog = crate::features::computers::current(cx).ok_or_else(denied)?;
        let (remote, name) = catalog
            .remote_folder_for(device_id, Some(folder_id))
            .ok_or_else(denied)?;
        let servers = catalog.servers().ok_or_else(denied)?;
        self.record.silent_switch = silent.then(|| WorkspaceTarget::Remote {
            device_id: remote.device.clone(),
            folder_id: remote.folder.clone(),
        });
        if self.files(cx).preparing_device() == Some(remote.folder.as_str())
            && self
                .record
                .device
                .as_ref()
                .is_some_and(|(d, _)| d.device == remote.device)
        {
            return Ok(());
        }
        self.awaiting_session = None;
        self.awaiting_session_silent = false;
        let opened = po_client::server_access::files::Opened {
            api: binding.environment.api().to_owned(),
            account: binding.user.clone(),
            device: remote.device.clone(),
            folder: remote.folder.clone(),
            name: name.clone(),
            computer_name: remote.computer_name.clone(),
            writable: remote.writable,
        };
        self.record.cloud = None;
        self.record.device = Some((remote, name));
        self.record.authority = super::cloud_authority::account_key(cx);
        self.docs.update(cx, |d, _| d.open_device(servers, opened));
        cx.notify();
        Ok(())
    }
    /// The folder picker, unless something is already on its way.
    pub fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let files = self.files(cx);
        if self.picking || files.busy() || files.folder_busy {
            return false;
        }
        self.awaiting_session = None;
        self.picking = true;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(crate::localization::t("onboarding.action.openLocalFolder").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = prompt.await;
            let _ = this.update(cx, |s, cx| {
                s.picking = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            s.open_project(path, cx);
                        }
                    }
                    Ok(Err(e)) => cx.emit(ProjectEvent::Error(e.to_string())),
                    Err(e) => cx.emit(ProjectEvent::Error(e.to_string())),
                    _ => {}
                }
                cx.emit(ProjectEvent::Picked);
            });
        })
        .detach();
        cx.notify();
        true
    }
    /// `readLastActiveWorkspaceComposition`: once the preferences load, a
    /// launch without a project opens the last one (`last`, unless it
    /// already shows elsewhere).
    pub fn restore_last(&mut self, last: Option<PathBuf>, cx: &mut Context<Self>) {
        if !self.record.restore_last || !self.preferences.read(cx).loaded {
            return;
        }
        self.record.restore_last = false;
        if let Some(path) = last
            && self.files(cx).workspace.is_none()
        {
            self.open_project(path, cx);
            // Only an opening that started holds the screen (the Project
            // may already show in another window).
            self.record.restoring_open = self.files(cx).opening_root();
        } else {
            self.device_restore = !self.file_window;
        }
    }
    /// Recents remember identity only. Wait for this login's catalog and
    /// resolve permissions again before opening the saved folder.
    pub fn restore_device(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.device_restore {
            return false;
        }
        if self.files(cx).workspace.is_some() || self.opening(cx) {
            self.device_restore = false;
            return false;
        }
        let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx) else {
            return false;
        };
        if !crate::features::flags::personal_computers_available(cx)
            || crate::features::computers::current(cx).is_none()
        {
            return false;
        }
        self.device_restore = false;
        let Some(last) =
            crate::features::computers::last_active(binding.environment.api(), &binding.user)
        else {
            return false;
        };
        self.open_device(&last.device_id, &last.folder_id, cx)
            .is_ok()
    }
    /// Leaving the other computer's folder for the Homepage: it is no longer
    /// what a new window reopens.
    pub fn leave_device(&mut self, cx: &mut Context<Self>) {
        if self.device(cx).is_none() || cfg!(test) {
            return;
        }
        if let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx) {
            crate::features::computers::forget_last_active(binding.environment.api(), &binding.user);
        }
    }
    /// The hosted Project's authority under `current` (the account now, or
    /// `None` with Cloud off). When it no longer holds, the opening in
    /// flight is cancelled; `Some(true)` when an active workspace was
    /// revoked. Only IDE returns to its Homepage.
    pub fn revoke_authority(
        &mut self,
        current: Option<String>,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        if self.record.authority.is_none() || self.record.authority == current {
            return None;
        }
        self.record.authority = None;
        if self.files(cx).preparing_device().is_some() {
            self.cancel_workspace_opening(cx);
        }
        self.docs.update(cx, |d, _| d.cancel_cloud());
        let hosted = self.hosted(cx).is_some() || self.device(cx).is_some();
        if hosted {
            self.docs.update(cx, |d, _| d.deactivate());
            self.home = self.preferences.read(cx).state.workspace_view == WorkspaceView::Files;
        }
        self.record.cloud = None;
        self.record.device = None;
        cx.notify();
        Some(hosted)
    }
}
