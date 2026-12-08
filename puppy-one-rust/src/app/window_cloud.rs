//! The window's Cloud (`useCloudWorkspace*`, `useWorkspaceAgents`,
//! `useProjectCloudContext`, the publish flow): the account's catalog, the
//! open checkout's association and first publication, who is in a hosted
//! Project, ending a folder's Cloud link and the notices the person put
//! away.
//!
//! [`WindowCloud`] is an entity. What the window shows reaches it as a
//! [`SessionView`] (and which Header card is open); it keeps the Cloud
//! entities current when those change, and asks the window for what is
//! the window's ([`CloudEvent`]). Its Header parts and notice are drawn
//! from a read (`cloud.read(cx).agents_control(..)`,
//! `cloud.read(cx).computer_control(..)`), its dialogs on the
//! dialog layer.
use super::{
    Popover,
    cloud_agents_ui::AgentsAnchor,
    cloud_computer_ui::ComputerAnchor,
    cloud_members_ui::MembersAnchor,
    dialogs::{DialogKey, DialogLayer},
    machine_place::Disconnect,
    session::SessionView,
};
use crate::features::cloud::CloudCatalog;
use crate::features::cloud::CloudPresence;
use crate::features::cloud::CloudPublish;
use crate::features::cloud::CloudScreen;
use crate::features::cloud::CloudScreenEvent;
use crate::features::cloud::RepositoryCloud;
use crate::features::cloud::ScreenLayout;
use crate::features::cloud::{CloudAgents, CloudChats};
use crate::features::settings::{Page, PreferencesStore};
use crate::features::source_control::SourceControl;
use crate::workspace::cloud::livery::{LiverySpec, resolve_machine_livery};
use crate::workspace::cloud::machines::CloudMachine;
use crate::workspace::cloud::opening::Failure;
use crate::workspace::cloud::sandbox::{CloudSandbox, SandboxTarget};
use gpui::{prelude::*, *};
use std::path::{Path, PathBuf};

pub(super) mod sign_in;

/// What the Cloud asks of the window.
pub(super) enum CloudEvent {
    OpenProject(PathBuf),
    OpenCloud(String),
    OpenSettings(Page),
    /// A Header card opened or closed.
    Popover(Option<Popover>),
    Error(String),
    /// `CreateTeamDialog` made this space.
    SpaceCreated(String),
    /// `CloudScreen`'s `Wake it` action asked to wake and reopen the workspace.
    WakeWorkspace,
    /// `CloudScreen` entered or left the main editor area.
    ScreenVisibilityChanged,
    /// Open Settings directly on a CloudMachine's livery picker.
    OpenSpaceLivery(Option<String>),
}

pub(super) struct WindowCloud {
    session: SessionView,
    /// The Header card open in this window (the window decides).
    pub popover: Option<Popover>,
    pub(super) preferences: Entity<PreferencesStore>,
    dialogs: WeakEntity<DialogLayer>,
    /// The dialog layer's focus, which the dialogs here keep.
    pub(super) dialog_focus: FocusHandle,
    /// The window's own focus, which takes the keyboard back.
    window_focus: FocusHandle,
    pub(super) weak: WeakEntity<Self>,
    /// The shared Cloud account catalog (Homepage / Header rows).
    pub catalog: Entity<CloudCatalog>,
    /// The first publication of this window's checkout.
    pub publish: Entity<CloudPublish>,
    /// The published Project the association was last refreshed for.
    publish_reported: Option<String>,
    /// The open checkout's Cloud association (Header location).
    pub repository: Entity<RepositoryCloud>,
    /// Who is in the hosted Project (`useWorkspaceAgents`).
    pub agents: Entity<CloudAgents>,
    /// Human CloudMachine members currently on this Cloud Computer (`useCloudWorkspacePresence`).
    pub presence: Entity<CloudPresence>,
    /// The hosted Project's chats (Telegram, Slack, WeCom).
    pub chats: Entity<CloudChats>,
    pub(super) chat_inputs: super::cloud_agents_ui::ChatInputs,
    /// The line just copied in the chat steps ("Copied").
    pub(super) chat_copied: Option<String>,
    /// Cloud Computer Screen (`CloudComputerScreen.tsx`).
    pub screen: Entity<CloudScreen>,
    pub agents_anchor: AgentsAnchor,
    /// The Header's Agents list is open.
    pub(super) agents_panel: bool,
    /// The Agents dialog shows where an Agent can come in from.
    pub(super) agents_choosing: bool,
    /// Explicit Cloud project targeted by the Agents / Add-to-chat dialog when
    /// opened from ADE View (where `session.hosted` may still be `None` or
    /// another project until the right drawer wakes a workbench).
    pub(super) agents_project_override: Option<(String, String)>,
    /// Where the Header's collaborating human members pill sits.
    pub(super) members_anchor: MembersAnchor,
    /// Whether the Header's `"On {CloudMachine} now"` members popover is open.
    pub(super) members_panel: bool,
    /// Active workspace-relative path reported to collaborator presence.
    active_document_path: Option<String>,
    /// Where the Header's Computer button is.
    pub(super) computer_anchor: ComputerAnchor,
    /// The Computer button's live preview shows (the pointer rests on it).
    pub(super) computer_peek: bool,
    pub(super) computer_peek_timer: Option<Task<()>>,
    /// The request card's Deny, which a press on a Header mark reaches.
    pub(super) deny_focus: FocusHandle,
    /// Captures: the Header shows the Cloud tools over a local folder.
    #[cfg(feature = "dev-capture")]
    pub capture_hosted: bool,
    /// `dismissedCloudNoticeKey`: the local folder notice put away.
    pub dismissed_notice: Option<String>,
    /// `CloudLinkDisconnectDialog`, while it is open.
    pub disconnect: Option<Disconnect>,
    /// `HostFolderSharingDialog`, while it is open.
    pub(super) host_sharing: Option<super::host_sharing::HostSharing>,
    /// The open folder's one `puppyone` remote (`canDisconnectCloudLink`),
    /// read on a worker for the folder it names.
    pub(super) cloud_remote: Option<(PathBuf, String)>,
    /// The window's Git status: commits here the Cloud copy has not had.
    pub(super) source_control: Entity<SourceControl>,
    /// `useCloudSpacePublishIntent`: a publication to a space asked for
    /// before its folder was open (path, space, the spaces' authority). It
    /// is consumed only once that exact folder opened under the same
    /// authority; anything else drops it, so it can never fire on a later
    /// visit to the folder.
    pending_publish: Option<(PathBuf, String, String)>,
    /// A Cloud opening that failed: the Project and why, while its
    /// recovery shows.
    pub recovery: Option<(String, Failure)>,
    /// Copy details was pressed on the failure that shows.
    pub(super) recovery_copied: bool,
    /// `CreateTeamDialog`, while it is open.
    pub(super) create_space: Option<super::create_machine::CreateSpace>,
    /// `CloudSignInDialog`, while it is open.
    pub(super) sign_in: Option<sign_in::SignInDialog>,
    /// What the last drop into the hosted Project did, while it shows.
    import_notice: Option<ImportNotice>,
    import_generation: u64,
}

/// How long a drop's notice stays unless it is being read.
const IMPORT_NOTICE_LIFETIME: std::time::Duration = std::time::Duration::from_secs(4);

/// The notice a drop into a hosted Project leaves.
struct ImportNotice {
    generation: u64,
    imported: usize,
    failed: usize,
    hovered: bool,
    /// Its time ran out while the pointer was on it.
    expired: bool,
}
impl EventEmitter<CloudEvent> for WindowCloud {}

impl WindowCloud {
    pub fn new(
        preferences: Entity<PreferencesStore>,
        catalog: Entity<CloudCatalog>,
        source_control: Entity<SourceControl>,
        dialogs: &Entity<DialogLayer>,
        window_focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let publish = cx.new(|_| CloudPublish::default());
        cx.observe(&publish, |s, publish, cx| {
            // A finished publication resolves the association again; a
            // waiting Header switch then continues to the new Project.
            let published = publish.read(cx).published.clone();
            if published.is_some() && s.publish_reported != published {
                s.publish_reported = published;
                s.repository.update(cx, |r, cx| r.retry(cx));
            }
            s.sync_backup_card(cx);
            cx.notify()
        })
        .detach();
        let repository = cx.new(|_| RepositoryCloud::new());
        cx.observe(&repository, |s, _, cx| s.refresh(cx)).detach();
        // A hidden window defers its association's retries until it shows.
        let shown = repository.downgrade();
        window
            .observe_window_visibility(move |visibility, _, cx| {
                let _ = shown.update(cx, |r, cx| r.set_visible(visibility.is_visible(), cx));
            })
            .detach();
        let agents = cx.new(|_| CloudAgents::new());
        cx.observe(&agents, |s, _, cx| s.refresh(cx)).detach();
        let presence = cx.new(|_| CloudPresence::new());
        cx.observe(&presence, |_, _, cx| cx.notify()).detach();
        let chats = cx.new(|_| CloudChats::new());
        cx.observe(&chats, |s, _, cx| s.refresh(cx)).detach();
        let spaces = crate::features::cloud::global_machines(cx);
        cx.observe(&spaces, |_, _, cx| cx.notify()).detach();
        let chat_inputs = super::cloud_agents_ui::ChatInputs::new(window, cx);
        let screen = cx.new(|cx| CloudScreen::new(preferences.clone(), window, cx));
        cx.subscribe(&screen, |_, _, event: &CloudScreenEvent, cx| match event {
            CloudScreenEvent::WakeWorkspace => cx.emit(CloudEvent::WakeWorkspace),
            CloudScreenEvent::VisibilityChanged => cx.emit(CloudEvent::ScreenVisibilityChanged),
        })
        .detach();
        cx.observe(&screen, |_, _, cx| cx.notify()).detach();
        cx.observe(&catalog, |_, _, cx| cx.notify()).detach();
        cx.observe(&source_control, |_, _, cx| cx.notify()).detach();
        // Cloud turned on or off, Share, the account: everything follows.
        cx.observe(&preferences, |s, _, cx| s.refresh(cx)).detach();
        crate::features::cloud::account::observe(window, cx, |s, _, cx| s.refresh(cx)).detach();
        // What this computer's host shared or stopped is remembered with
        // the folder, and the window follows its sharing.
        let link = crate::features::hosts::host_link(cx);
        cx.observe(&link, |s, link, cx| {
            let marks = link.update(cx, |l, _| l.take_marks());
            if !marks.is_empty() {
                s.preferences.update(cx, |p, cx| {
                    p.change(
                        |p| {
                            for (root, folder) in marks {
                                p.mark_shared(&root, folder);
                            }
                        },
                        cx,
                    )
                });
            }
            cx.notify();
        })
        .detach();
        // A hidden window is not polled for its Agents, and catches up
        // when it returns.
        let hidden = agents.downgrade();
        let hidden_chats = chats.downgrade();
        let hidden_presence = presence.downgrade();
        window
            .observe_window_visibility(move |visibility, _, cx| {
                let _ = hidden.update(cx, |a, cx| a.set_visible(visibility.is_visible(), cx));
                let _ = hidden_chats.update(cx, |c, cx| c.set_visible(visibility.is_visible(), cx));
                let _ =
                    hidden_presence.update(cx, |p, cx| p.set_visible(visibility.is_visible(), cx));
            })
            .detach();
        Self {
            session: SessionView::default(),
            popover: None,
            preferences,
            dialogs: dialogs.downgrade(),
            dialog_focus: dialogs.read(cx).focus_handle().clone(),
            window_focus,
            weak: cx.weak_entity(),
            catalog,
            publish,
            publish_reported: None,
            repository,
            agents,
            presence,
            chats,
            chat_inputs,
            chat_copied: None,
            screen,
            agents_anchor: Default::default(),
            agents_panel: false,
            agents_choosing: false,
            agents_project_override: None,
            members_anchor: Default::default(),
            members_panel: false,
            active_document_path: None,
            computer_anchor: Default::default(),
            computer_peek: false,
            computer_peek_timer: None,
            deny_focus: cx.focus_handle(),
            #[cfg(feature = "dev-capture")]
            capture_hosted: false,
            dismissed_notice: None,
            disconnect: None,
            host_sharing: None,
            cloud_remote: None,
            source_control,
            pending_publish: None,
            recovery: None,
            recovery_copied: false,
            create_space: None,
            sign_in: None,
            import_notice: None,
            import_generation: 0,
        }
    }
    /// What the window shows changed.
    pub fn set_session(&mut self, session: SessionView, cx: &mut Context<Self>) {
        if self.session != session {
            self.session = session;
            self.settle_pending_publish(cx);
            self.refresh(cx);
        }
    }
    /// The spaces' authority now (account, deployment, generation).
    fn spaces_authority(&self, cx: &App) -> Option<String> {
        crate::features::cloud::global_machines_read(cx)
            .and_then(|s| s.authority().map(str::to_owned))
    }
    /// A drop on a team's group, or Copy to a team from a folder's menu:
    /// open that exact folder, then its publication to `space`.
    pub fn request_publish(&mut self, path: PathBuf, space: String, cx: &mut Context<Self>) {
        let Some(authority) = self.spaces_authority(cx) else {
            return;
        };
        if self.root().as_ref() == Some(&path) {
            self.pending_publish = None;
            self.publish_to(space, cx);
            return;
        }
        self.pending_publish = Some((path.clone(), space, authority));
        cx.emit(CloudEvent::OpenProject(path));
    }
    /// A folder's "Who can open it": open that exact folder to my other
    /// computers, after the owner's confirmation (the other computers'
    /// sharing, `useHomepageFolderSharing`).
    pub fn request_device_sharing(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self
            .preferences
            .read(cx)
            .state
            .recent_projects
            .iter()
            .find(|p| p.path == path)
            .map(|p| p.name.clone())
            .filter(|n| !n.trim().is_empty())
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        self.open_host_sharing(
            super::host_sharing::Target::Share { root: path, name },
            false,
            window,
            cx,
        );
    }
    /// A shared folder's settings, or straight to stopping it.
    pub(super) fn device_settings(
        &mut self,
        folder: String,
        path: &std::path::Path,
        stop: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = crate::features::hosts::read_link(cx)
            .and_then(|l| l.status.as_ref())
            .and_then(|s| s.folders.iter().find(|f| f.folder_id == folder))
            .map(|f| f.name.clone())
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        self.open_host_sharing(
            super::host_sharing::Target::Settings { folder, name },
            stop,
            window,
            cx,
        );
    }
    /// The intent meets the folder it named, or is dropped.
    fn settle_pending_publish(&mut self, cx: &mut Context<Self>) {
        let Some((path, space, authority)) = self.pending_publish.clone() else {
            return;
        };
        let root = self.root();
        if root.as_ref() == Some(&path) {
            self.pending_publish = None;
            if self.spaces_authority(cx).as_ref() == Some(&authority) {
                self.publish_to(space, cx);
            }
        } else if root.is_some() && !self.session.opening && !self.session.busy {
            // Another folder opened instead: the intent is not carried over.
            self.pending_publish = None;
        }
    }
    /// The first publication of the open folder to `space`, confirmed on
    /// its page; a run already under way keeps its own space.
    fn publish_to(&mut self, space: String, cx: &mut Context<Self>) {
        // The publication follows the folder first, so that following it
        // later does not drop the space.
        self.sync_cloud_publish(cx);
        let pending = self.publish.read(cx).header_status().is_some();
        if !pending {
            self.publish
                .update(cx, |p, cx| p.set_target(Some(space), cx));
        }
        self.show_popover(None, cx);
        if !self.dialog_open(DialogKey::CloudPublish, cx) {
            self.open_dialog(DialogKey::CloudPublish, cx);
        }
        self.refresh(cx);
    }
    /// The Header card the window shows changed.
    pub fn set_popover(&mut self, popover: Option<Popover>, cx: &mut Context<Self>) {
        if self.popover != popover {
            self.popover = popover;
            self.refresh(cx);
        }
    }
    /// Opens or closes a Header card: the window decides.
    pub(super) fn show_popover(&mut self, popover: Option<Popover>, cx: &mut Context<Self>) {
        self.popover = popover;
        cx.emit(CloudEvent::Popover(popover));
        cx.notify();
    }
    /// The association, the publication and the Agents follow the window,
    /// the account and the preferences.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.sync_sign_in(cx);
        self.sync_repository_cloud(cx);
        self.sync_cloud_remote(cx);
        self.sync_cloud_publish(cx);
        self.sync_cloud_agents(cx);
        self.sync_cloud_presence(cx);
        cx.notify();
    }
    /// Update the active opened document path for collaborator presence.
    pub(super) fn set_active_document_path(
        &mut self,
        path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.active_document_path != path {
            self.active_document_path = path;
            self.sync_cloud_presence(cx);
        }
    }
    fn sync_cloud_presence(&mut self, cx: &mut Context<Self>) {
        let project = if self.session().file_mode || !self.cloud_enabled(cx) {
            None
        } else if self.session().opening {
            self.session()
                .cloud_opening
                .then(|| self.session().cloud_project.clone())
                .flatten()
        } else {
            self.hosted()
        };
        if project.is_none() {
            self.members_panel = false;
        }
        let org_id = project
            .as_deref()
            .and_then(|p| crate::features::cloud::owner_of(p, cx));
        let active_path = self.active_document_path.clone();
        self.presence.update(cx, |p, cx| {
            p.sync(
                project.as_deref(),
                org_id.as_deref(),
                active_path.as_deref(),
                cx,
            )
        });
    }
    /// Resolve the CloudMachine owning the active (or opening) Cloud Computer project.
    /// Applies to EVERY Cloud Computer — both Personal CloudMachine and Team Spaces.
    pub(super) fn active_cloud_space(&self, cx: &App) -> Option<CloudMachine> {
        let project = if self.session.opening && self.session.cloud_opening {
            self.session.cloud_project.as_deref()
        } else {
            self.session.hosted.as_deref().or_else(|| {
                self.capture_hosted()
                    .then_some(self.session.cloud_project.as_deref())
                    .flatten()
            })
        }?;
        let org_id = crate::features::cloud::owner_of(project, cx);
        let spaces = crate::features::cloud::global_machines_read(cx)
            .map(|s| s.machines())
            .unwrap_or(&[]);
        if let Some(org) = org_id.as_deref()
            && let Some(found) = spaces.iter().find(|s| s.id == org)
        {
            return Some(found.clone());
        }
        // Fallback before spaces finish hydrating so Cloud opening/booting wears
        // a stable deterministic livery immediately.
        let fallback_id = org_id.unwrap_or_else(|| project.to_owned());
        Some(CloudMachine {
            id: fallback_id,
            name: crate::localization::t("cloud.home.location.cloud").to_owned(),
            ..Default::default()
        })
    }
    /// Resolve `(LiverySpec, space_display_name, optional_space_id)` for the active
    /// or opening Cloud Computer workspace. Returns `None` for plain local folders.
    pub(super) fn active_cloud_livery(
        &self,
        cx: &App,
    ) -> Option<(LiverySpec, String, Option<String>)> {
        if self.session.home || self.session.file_mode {
            return None;
        }
        let space = self.active_cloud_space(cx)?;
        let spec = resolve_machine_livery(&space.id, space.livery_family, space.livery_seed);
        let real_space = crate::features::cloud::global_machines_read(cx)
            .is_some_and(|s| s.machines().iter().any(|sp| sp.id == space.id));
        let label = if real_space {
            crate::features::cloud::machine_name(&space)
        } else {
            space.name.clone()
        };
        Some((spec, label, real_space.then_some(space.id)))
    }
    pub(super) fn cloud_enabled(&self, cx: &App) -> bool {
        crate::features::flags::cloud_enabled(&self.preferences, cx)
    }
    pub(super) fn root(&self) -> Option<PathBuf> {
        self.session.root.clone()
    }
    pub(super) fn hosted(&self) -> Option<String> {
        self.session.hosted.clone()
    }
    pub(super) fn session(&self) -> &SessionView {
        &self.session
    }
    /// Commits here that the open folder's upstream has not had
    /// (`gitTitlebarStatus.outgoing`).
    pub(super) fn unsent(&self, cx: &App) -> u32 {
        self.source_control
            .read(cx)
            .snapshot
            .as_ref()
            .map_or(0, |s| s.ahead)
    }
    /// Reads the open folder's `puppyone` remote again when the folder or
    /// its association changed; a late answer for another folder is dropped.
    fn sync_cloud_remote(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self
            .root()
            .filter(|_| self.local_folder_notice(cx).is_some())
        else {
            self.cloud_remote = None;
            return;
        };
        let task = cx.background_executor().spawn({
            let root = root.clone();
            async move {
                use crate::cloud::publication::git::{Cli, GitOps as _, Remote};
                match (Cli { helper: None }).remote(&root) {
                    Ok(Remote::Exact(url)) => Some(url),
                    _ => None,
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let url = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.root().as_ref() == Some(&root) {
                    let next = url.map(|url| (root, url));
                    if s.cloud_remote != next {
                        s.cloud_remote = next;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
    /// A handler for a part drawn from a read (the Header, the notices).
    pub(super) fn listener<E: ?Sized>(
        &self,
        f: impl Fn(&mut Self, &E, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        crate::ui::listener(&self.weak, f)
    }
    pub(super) fn focus_window(&self, window: &mut Window, cx: &mut App) {
        self.window_focus.focus(window, cx);
    }
    /// Captures: the Header shows the Cloud tools.
    pub fn capture_hosted(&self) -> bool {
        #[cfg(feature = "dev-capture")]
        return self.capture_hosted;
        #[cfg(not(feature = "dev-capture"))]
        false
    }
    /// `useHomepageCloudProjects`: load or revalidate the account catalog and
    /// Cloud Machines (`Personal Machine` / `Team Machine`).
    pub fn refresh_catalog(&mut self, retry: bool, cx: &mut Context<Self>) {
        let enabled = self.cloud_enabled(cx);
        self.catalog
            .update(cx, |c, cx| c.ensure(enabled, retry, cx));
        crate::features::cloud::global_machines(cx)
            .update(cx, |m, cx| m.ensure(enabled, true, retry, cx));
    }
    /// Opens the Cloud publish activation dialog from a standalone HTML File
    /// Mode window's `Share` card, targeting the file's parent directory.
    pub(super) fn open_file_mode_publish(
        &mut self,
        root: PathBuf,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.session.root = Some(root);
        self.session.workspace = true;
        self.session.name = name;
        self.sync_cloud_publish(cx);
        if !self.dialog_open(DialogKey::CloudPublish, cx) {
            self.open_dialog(DialogKey::CloudPublish, cx);
        }
        self.refresh(cx);
    }

    /// A returning window may probe the Cloud association once.
    pub fn probe(&mut self, cx: &mut Context<Self>) {
        self.repository.update(cx, |r, cx| r.probe(cx));
    }

    // --------------------------------------------------------- computer screen
    /// Where the screen is this frame over the main area at `stage`
    /// (sampled once per frame).
    pub fn screen_layout(
        &self,
        stage: crate::geometry::Rect,
        animate: bool,
        cx: &App,
    ) -> ScreenLayout {
        self.screen.read(cx).layout(stage, animate, cx)
    }
    pub fn screen_live(&self, layout: &ScreenLayout, cx: &App) -> Option<AnyElement> {
        self.screen.read(cx).render_live(&self.screen, layout, cx)
    }
    pub fn screen_shown(&self, cx: &App) -> bool {
        self.screen.read(cx).is_shown(cx)
    }
    pub fn screen_expanded(&self, cx: &App) -> bool {
        self.screen.read(cx).is_expanded()
    }
    pub fn set_screen_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.screen.update(cx, |s, cx| s.set_expanded(expanded, cx));
    }
    pub fn screen_interactive(&self, cx: &App) -> bool {
        self.screen.read(cx).is_interactive(cx)
    }
    pub fn release_screen_control(&mut self, cx: &mut Context<Self>) {
        self.screen.update(cx, |s, cx| s.release_control(cx));
    }
    pub fn close_screen(&mut self, cx: &mut Context<Self>) {
        self.screen.update(cx, |s, cx| s.close(cx));
    }
    /// Computer Mode: the window's local workspace, whose computer (if it
    /// is one) the screen shows.
    pub fn set_screen_local(&mut self, root: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        self.screen
            .update(cx, |s, cx| s.set_local_workspace(root, cx));
    }
    pub fn set_screen_target(&mut self, target: Option<SandboxTarget>, cx: &mut Context<Self>) {
        self.screen.update(cx, |s, cx| s.set_target(target, cx));
    }
    pub fn sync_sandbox(&mut self, project: &str, sandbox: CloudSandbox, cx: &mut Context<Self>) {
        self.screen
            .update(cx, |s, cx| s.sync_sandbox(project, sandbox, cx));
    }

    // -------------------------------------------------------------- dialogs
    pub(super) fn open_dialog(&mut self, key: DialogKey, cx: &mut Context<Self>) {
        let owner = self.weak.clone();
        let _ = self.dialogs.update(cx, |d, cx| {
            d.open_for(key, owner, Self::render_dialog, Self::dismiss_dialog, cx)
        });
        if key == DialogKey::CloudPublish {
            self.publish.update(cx, |p, cx| p.set_watching(true, cx));
        }
    }
    pub(super) fn close_dialog(&mut self, key: DialogKey, cx: &mut Context<Self>) -> bool {
        if key == DialogKey::CloudPublish {
            self.publish.update(cx, |p, cx| p.set_watching(false, cx));
        }
        if key == DialogKey::Agents {
            self.agents_project_override = None;
        }
        self.dialogs
            .update(cx, |d, cx| d.close(key, cx))
            .unwrap_or(false)
    }
    pub(super) fn dialog_open(&self, key: DialogKey, cx: &App) -> bool {
        self.dialogs
            .upgrade()
            .is_some_and(|d| d.read(cx).contains(key))
    }
    fn render_dialog(
        &mut self,
        key: DialogKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match key {
            DialogKey::CloudPublish => Some(self.cloud_publish_dialog(cx).into_any_element()),
            DialogKey::ConfirmPublish => {
                Some(self.publish_confirmation_dialog(cx).into_any_element())
            }
            DialogKey::CloudDisconnect => self
                .disconnect
                .as_ref()
                .map(|d| self.disconnect_dialog(d, cx).into_any_element()),
            DialogKey::CloudRecovery => self.recovery.as_ref().map(|(project, failure)| {
                self.cloud_open_recovery_dialog(project, failure, cx)
                    .into_any_element()
            }),
            DialogKey::Agents => Some(self.agents_dialog(cx).into_any_element()),
            DialogKey::HostSharing => self
                .host_sharing
                .is_some()
                .then(|| self.host_sharing_dialog(cx).into_any_element()),
            DialogKey::CreateSpace => self
                .create_space
                .as_ref()
                .map(|state| self.create_space_dialog(state, cx).into_any_element()),
            DialogKey::SignIn => self
                .sign_in
                .is_some()
                .then(|| self.sign_in_dialog(window, cx)),
            _ => None,
        }
        .unwrap_or_else(|| Empty.into_any_element())
    }
    /// Escape on one of the Cloud's dialogs, each with its own cancel.
    fn dismiss_dialog(&mut self, key: DialogKey, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            DialogKey::CloudPublish | DialogKey::ConfirmPublish => {
                self.close_dialog(key, cx);
            }
            // Ending a link on its way cannot be dismissed.
            DialogKey::CloudDisconnect => {
                if !self.disconnect.as_ref().is_some_and(|d| d.busy) {
                    self.close_disconnect(cx);
                }
            }
            DialogKey::CloudRecovery => self.close_cloud_recovery(cx),
            DialogKey::Agents => self.close_agents_dialog(window, cx),
            DialogKey::HostSharing => self.close_host_sharing(cx),
            DialogKey::CreateSpace => self.close_create_space(cx),
            DialogKey::SignIn => self.close_sign_in(window, cx),
            _ => {}
        }
        cx.notify();
    }
    /// `ProjectNavigationFailure` for a Cloud opening of `project`.
    pub fn show_recovery(&mut self, project: String, failure: Failure, cx: &mut Context<Self>) {
        self.recovery = Some((project, failure));
        self.recovery_copied = false;
        self.open_dialog(DialogKey::CloudRecovery, cx);
    }

    // --------------------------------------------------------- dropped files
    /// A drop into the hosted Project finished: say how many files came in
    /// and how many did not, once per drop.
    pub(in crate::app) fn files_imported(
        &mut self,
        imported: usize,
        failed: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if imported + failed == 0 {
            return;
        }
        self.import_generation += 1;
        let generation = self.import_generation;
        self.import_notice = Some(ImportNotice {
            generation,
            imported,
            failed,
            hovered: false,
            expired: false,
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IMPORT_NOTICE_LIFETIME).await;
            let _ = this.update(cx, |s, cx| s.import_notice_timeout(generation, cx));
        })
        .detach();
        cx.notify();
    }
    fn import_notice_timeout(&mut self, generation: u64, cx: &mut Context<Self>) {
        match &mut self.import_notice {
            Some(n) if n.generation == generation && n.hovered => n.expired = true,
            Some(n) if n.generation == generation => self.import_notice = None,
            _ => return,
        }
        cx.notify();
    }
    pub(in crate::app) fn import_notice_hover(&mut self, over: bool, cx: &mut Context<Self>) {
        let Some(n) = &mut self.import_notice else {
            return;
        };
        n.hovered = over;
        if !over && n.expired {
            self.import_notice = None;
        }
        cx.notify();
    }
    /// The drop's notice, in the paste-complete notice's corner.
    pub(in crate::app) fn import_notice_stack(
        &self,
        width: f32,
        explorer: f32,
        cx: &App,
    ) -> Option<crate::ui::components::NoticeStack> {
        use crate::localization::{t, tf};
        use crate::ui::components::{
            FloatingNotice, NoticeAction, NoticePlacement, NoticeStack, NoticeTone,
        };
        let n = self.import_notice.as_ref()?;
        let mut parts = vec![];
        if n.imported > 0 {
            parts.push(tf(
                "native.cloudImport.added",
                &[("count", n.imported.into())],
            ));
        }
        if n.failed > 0 {
            parts.push(tf(
                "native.cloudImport.failed",
                &[("count", n.failed.into())],
            ));
        }
        // Chat apps: a manager is offered the chat that can see the files now,
        // or to put the project in one. Others, and partial failures, get the count.
        let chats = self.chats.read(cx);
        let mut action = None;
        if n.failed == 0 && chats.can_manage && chats.available() {
            let in_chats: Vec<_> = chats
                .active()
                .map(|c| (c.id.clone(), super::cloud_agents_ui::chat_title(c)))
                .collect();
            let host = self.weak.clone();
            let (line, label, target) = match in_chats.as_slice() {
                [] => (
                    t("native.chatApps.importAsk").to_string(),
                    "native.chatApps.addToChat",
                    None,
                ),
                [(id, name)] => (
                    tf(
                        "native.chatApps.importSee",
                        &[("chat", name.clone().into())],
                    ),
                    "native.chatApps.open",
                    Some(Some(id.clone())),
                ),
                many => (
                    tf(
                        "native.chatApps.importSee",
                        &[(
                            "chat",
                            tf(
                                "native.chatApps.chatsCount",
                                &[("n", many.len().to_string().into())],
                            )
                            .into(),
                        )],
                    ),
                    "native.chatApps.open",
                    Some(None),
                ),
            };
            parts.push(line);
            action = Some(NoticeAction::new(
                "cloud-import-chat",
                t(label),
                move |window, cx| {
                    let target = target.clone();
                    let _ = host.update(cx, |s, cx| {
                        s.import_notice = None;
                        match target {
                            // Several chats: the roster, where they all are.
                            Some(None) => s.open_chat_roster(window, cx),
                            Some(chat) => s.open_chat(chat, window, cx),
                            None => s.open_chat(None, window, cx),
                        }
                    });
                },
            ));
        }
        let weak = self.weak.clone();
        let hover = self.weak.clone();
        let notice = FloatingNotice::new("cloud-import-notice", parts.join(" "))
            .tone(if n.failed > 0 {
                NoticeTone::Warning
            } else {
                NoticeTone::Success
            })
            .on_hover(move |over, _, cx| {
                let _ = hover.update(cx, |s, cx| s.import_notice_hover(over, cx));
            })
            .on_dismiss(move |_, cx| {
                let _ = weak.update(cx, |s, cx| {
                    s.import_notice = None;
                    cx.notify();
                });
            });
        let notice = match action {
            Some(action) => notice.action(action),
            None => notice,
        };
        Some(
            NoticeStack::new(
                NoticePlacement::BottomEnd,
                16.,
                16.,
                (width - explorer - 40.).min(400.),
            )
            .child(notice),
        )
    }

    // ----------------------------------------------------------------- links
    /// `cloudWorkspaceShareResource`: the selected folder, else the active
    /// document, else the authorized root.
    pub fn copy_link(&mut self, path: &Path, folder: bool, cx: &mut Context<Self>) {
        let link = crate::features::cloud::account::broker_and_binding(cx)
            .zip(self.session.cloud_project.clone())
            .ok_or("Cloud link unavailable")
            .and_then(|((_, binding), project)| {
                crate::workspace::cloud::locator::resource_url(
                    binding.environment.web(),
                    &project,
                    &path.to_string_lossy(),
                    folder,
                )
            });
        match link {
            Ok(link) => cx.write_to_clipboard(ClipboardItem::new_string(link)),
            Err(detail) => cx.emit(CloudEvent::Error(crate::localization::tf(
                "workspace.node.error.operationFailedDetail",
                &[("detail", detail.into())],
            ))),
        }
    }
}
