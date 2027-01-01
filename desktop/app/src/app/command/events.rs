//! What the window's owners ask of it: their events routed to the window
//! and to each other.
use super::super::*;
pub(in crate::app) use po_client::application::account::wake_policy::{
    ComputePlaneSnapshot, ComputeSurface, WakeDecision, WakeReason, decide_wake,
};

/// What the window's owners ask of it.
impl Shell {
    /// Applies initial preferences and hydrates preloaded launch state on window build.
    pub(in crate::app) fn hydrate_initial_preferences(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(stored) = self.prefs.apply_initial(window, cx)
            && !self.file_mode()
        {
            self.panes.update(cx, |p, cx| p.restore(stored, cx));
        }
        // Saved preferences may already be loaded synchronously before the
        // first window subscribes to `PreferencesChanged`; hydrate the launch
        // restore and Cloud catalog immediately instead of waiting for an
        // event that will never fire.
        if self.prefs.store.read(cx).loaded {
            self.refresh_cloud_catalog(false, cx);
            self.restore_last_if_ready(cx);
        }
    }
    /// Starts restoring the launch's last active project once preferences are
    /// loaded; returns `true` when it ran.
    pub(in crate::app) fn restore_last_if_ready(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.session.project.read(cx).record.restore_last || !self.prefs.store.read(cx).loaded {
            return false;
        }
        let last = windows::last_active_project_in(&self.prefs.store, cx);
        self.session.project.update(cx, |p, cx| {
            p.restore_last(last, cx);
            p.restore_device(cx);
        });
        true
    }
    /// Observes the preference slices consumed by the first-class Context and
    /// Agent cores (`hidden_agent_ids`, routing, payments, Git layout, icons).
    pub(in crate::app) fn wire_core_preferences(&mut self, cx: &mut Context<Self>) {
        use crate::features::settings::{
            AgentRoutingPreferences, GitSidebarLayout, Preferences, observe_slice,
        };
        #[derive(Clone, PartialEq)]
        struct CoreShown {
            hidden: Vec<String>,
            routing: AgentRoutingPreferences,
            payments: bool,
            layout: GitSidebarLayout,
            icons: String,
        }
        impl CoreShown {
            fn of(p: &Preferences) -> Self {
                Self {
                    hidden: p.local_agents.hidden_agent_ids.clone(),
                    routing: p.agent_routing.clone(),
                    payments: p.experimental.payments,
                    layout: p.git_sidebar_layout,
                    icons: p.file_icon_theme.clone(),
                }
            }
        }
        let apply = |s: &mut Self, shown: &CoreShown, cx: &mut Context<Self>| {
            s.agent.apply_preferences(
                shown.hidden.clone(),
                shown.routing.clone(),
                shown.payments,
                cx,
            );
            s.context
                .apply_preferences(shown.layout, shown.icons.clone(), cx);
            cx.notify();
        };
        let initial = CoreShown::of(&self.prefs.store.read(cx).state);
        apply(self, &initial, cx);
        observe_slice(
            &self.prefs.store.clone(),
            |store| CoreShown::of(&store.state),
            apply,
            cx,
        )
        .detach();
    }
    /// Applies an outer workspace shell transition (`Files` ↔ `Agent`) cleanly
    /// across theme, first-class Context/Agent cores, right shells, and editor gates.
    pub(in crate::app) fn apply_workspace_view(
        &mut self,
        view: WorkspaceView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_mode() {
            return;
        }
        // A focused ADE control (including the update popover) disappears
        // on the switch. Keep the shell on the keyboard dispatch path.
        if self.applied_view == WorkspaceView::Agent
            && view == WorkspaceView::Files
            && !self.modal(cx)
        {
            self.frame.focus.focus(window, cx);
        }
        if view != WorkspaceView::Agent {
            self.dismiss_overview(cx);
            self.agent.overview.cancel_flight();
        }
        self.applied_view = view;
        let is_agent = view == WorkspaceView::Agent;
        // Clear any transient IDE/Homepage popovers and context menus on every
        // top-level shell transition so no stale menu crosses IDE <-> ADE.
        self.set_popover(None, cx);
        self.explorer.view.update(cx, |e, cx| e.dismiss_menu(cx));
        let project_actions = self.chrome.read(cx).project_actions.clone();
        project_actions.update(cx, |a, cx| a.close(cx));
        if is_agent {
            self.session.project.update(cx, |p, cx| {
                if p.home {
                    p.home = false;
                    cx.notify();
                }
            });
        }
        let workspace = self.files(cx).workspace.clone();
        self.explorer
            .view
            .update(cx, |e, cx| e.set_embedded_under_header(is_agent, cx));
        self.editor
            .update(cx, |e, cx| e.set_embedded_under_header(is_agent, cx));
        // The folder can be the right side's own. The chat keeps its place.
        let kept = is_agent && self.sidebar.read(cx).own_place(cx).is_some();
        self.agent.apply_workspace_view(
            is_agent,
            workspace.as_ref().filter(|ws| {
                !kept || ws.target().as_ref() == self.active_context(cx).workspace()
            }),
            cx,
        );
        if kept
            && let Some(root) = self
                .active_context(cx)
                .workspace()
                .and_then(|t| t.local_root())
                .map(PathBuf::from)
        {
            self.agent
                .launcher
                .update(cx, |l, cx| l.ensure_local_root(root, cx));
        }
        if !is_agent && let Some(root) = workspace.as_deref().and_then(|ws| ws.local_root()) {
            self.context.set_local_root(root.to_owned(), cx);
        }
        self.sidebar
            .update(cx, |s, cx| s.set_workspace_view(view, cx));
        let bench = self.agent.bench.clone();
        views::install_agent_bench_top_chrome(
            &bench,
            &self.chrome,
            &self.agent.bench_top_state,
            is_agent,
            cx,
        );
        if is_agent {
            self.refresh_cloud_catalog(false, cx);
            self.agent
                .sessions
                .update(cx, |s, cx| s.ensure_started(window, cx));
        } else {
            self.agent.bench_has_header = false;
        }
        // A direct view command may consume the preference change before
        // its observer runs. Apply the pane projection on that path too.
        if let Some(stored) = self.prefs.changed(window, cx).1
            && !self.file_mode()
        {
            self.panes.update(cx, |p, cx| p.restore(stored, cx));
        }
        self.sync_computers(cx);
        self.gate_editors(window, cx);
        self.push_explorer_host(window, cx);
        self.sync_session_view(cx);
        self.constrain_window(window, cx);
        self.chrome.update(cx, |_, cx| cx.notify());
        cx.notify();
    }
    /// The preferences changed: the appearance (the whole window renders
    /// again) and the pane layout, when they did.
    pub(in crate::app) fn preferences_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (appearance, panes) = self.prefs.changed(window, cx);
        if self.agent.overview.open()
            && !crate::features::flags::ade_overview_enabled(&self.prefs.store, cx)
        {
            self.dismiss_overview(cx);
        }
        let desired_view = self.prefs.store.read(cx).state.workspace_view;
        if self.applied_view != desired_view {
            self.apply_workspace_view(desired_view, window, cx);
        } else if appearance {
            self.gate_editors(window, cx);
        }
        if let Some(stored) = panes
            && !self.file_mode()
        {
            self.panes.update(cx, |p, cx| p.restore(stored, cx));
        }
        self.sync_computers(cx);
    }
    /// The window appearance or an installed Sub Theme changed.
    pub(in crate::app) fn apply_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prefs.apply(window, cx);
        // A hot-reloaded sidebar or Studio preview can change the initial
        // geometry without writing anything to preferences.
        if !self.file_mode() && self.prefs.store.read(cx).loaded {
            let prefs = self.prefs.store.read(cx).state.clone();
            if let Some(stored) = self.prefs.pane_changes(&prefs) {
                self.panes.update(cx, |p, cx| p.restore(stored, cx));
            }
        }
        self.gate_editors(window, cx);
    }
    /// The Header card or menu that is open: one at a time.
    ///
    /// IDE-only project/place popovers (`Popover::Project`, `Popover::Place`)
    /// are rejected throughout ADE View.
    pub(in crate::app) fn set_popover(&mut self, popover: Option<Popover>, cx: &mut Context<Self>) {
        let popover = match popover {
            Some(Popover::Project | Popover::Place) if self.is_agent_view(cx) => None,
            other => other,
        };
        if self.chrome.read(cx).popover != popover {
            self.chrome.update(cx, |c, cx| c.set_popover(popover, cx));
            self.sync_session_view(cx);
            cx.notify();
        }
    }
    /// What the Header and the rail ask of the window.
    pub(in crate::app) fn chrome_event(
        &mut self,
        event: &chrome::ChromeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use chrome::ChromeEvent;
        match event {
            ChromeEvent::Command(command) => self.command(*command, window, cx),
            ChromeEvent::Popover(popover) => self.set_popover(*popover, cx),
            ChromeEvent::OpenItem(item) => self.open_item(item, window, cx),
            ChromeEvent::OpenProject(path) => self.open_project(path.clone(), window, cx),
            ChromeEvent::RefreshCatalog => self.refresh_cloud_catalog(true, cx),
            ChromeEvent::ComputerTool(tool) => {
                let tool = *tool;
                self.sidebar
                    .update(cx, |s, cx| s.toggle_computer_tool(tool, window, cx));
            }
            ChromeEvent::Navigate(navigate) => self.navigate(navigate.clone(), window, cx),
            // The project rail takes room from the panes.
            ChromeEvent::RailChanged => {
                self.constrain_window(window, cx);
                self.push_explorer_host(window, cx);
            }
        }
    }
    pub(super) fn open_capacity_billing(
        &mut self,
        intent: crate::features::settings::BillingIntent,
        cx: &mut Context<Self>,
    ) {
        self.dialogs
            .read(cx)
            .settings
            .clone()
            .update(cx, |s, cx| s.open_billing(intent, None, cx));
    }
    fn open_screen_billing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::features::{
            computers,
            settings::{BillingIntent, Page},
        };
        use po_client::application::computers::ConnectionTarget;
        if !crate::features::flags::payments_enabled(&self.prefs.store, cx) {
            self.open_settings(Page::Account, window, cx);
            return;
        }
        let screen = self.cloud.read(cx).screen.clone();
        let Some(target) = screen.read(cx).bound_machine() else {
            return;
        };
        let name = match &target {
            ConnectionTarget::Local => return,
            ConnectionTarget::Remote(device) => computers::current(cx)
                .and_then(|h| h.other_device(device).map(|d| h.device_label(d)))
                .unwrap_or_else(|| crate::localization::t("hosts.settings.others").to_owned()),
            ConnectionTarget::Cloud(project) => self.resolve_cloud_computer_identity(project, cx).0,
        };
        let intent = match &target {
            ConnectionTarget::Cloud(project) if screen.read(cx).needs_hours() => {
                BillingIntent::Hours(project.clone())
            }
            _ => BillingIntent::Screen {
                target: target.clone(),
                name,
            },
        };
        let resume = std::rc::Rc::new(move |cx: &mut App| {
            screen.update(cx, |s, cx| s.resume_paid_screen(&target, cx))
        });
        self.dialogs
            .read(cx)
            .settings
            .clone()
            .update(cx, |s, cx| s.open_billing(intent, Some(resume), cx));
    }
    /// What the Cloud asks of the window.
    pub(in crate::app) fn cloud_event(
        &mut self,
        event: &window_cloud::CloudEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use window_cloud::CloudEvent;
        match event {
            CloudEvent::OpenCloud(project) => {
                self.open_cloud_entry(project.clone(), window, cx);
            }
            CloudEvent::NewCloudMachine => self.open_new_cloud_machine(window, cx),
            CloudEvent::ScreenBilling => self.open_screen_billing(window, cx),
            CloudEvent::HoursBilling(project) => {
                let cloud = self.cloud.downgrade();
                let id = project.clone();
                let resume = std::rc::Rc::new(move |cx: &mut App| {
                    let _ = cloud.update(cx, |_, cx| cx.emit(CloudEvent::OpenCloud(id.clone())));
                });
                self.dialogs.read(cx).settings.clone().update(cx, |s, cx| {
                    s.open_billing(
                        crate::features::settings::BillingIntent::Hours(project.clone()),
                        Some(resume),
                        cx,
                    )
                });
            }
            CloudEvent::StorageFull(org) => self.open_capacity_billing(
                crate::features::settings::BillingIntent::Storage(org.clone()),
                cx,
            ),
            CloudEvent::ReviewSpacePlan(org) => self.show_settings(
                Some(crate::features::settings::Page::Plan),
                Some(org.clone()),
                false,
                window,
                cx,
            ),
            CloudEvent::OpenSettings(page) => return self.open_settings(*page, window, cx),
            CloudEvent::Popover(popover) => return self.set_popover(*popover, cx),
            CloudEvent::Error(error) => self.show_error(error.clone(), cx),
            // `onCreated`: the spaces read again, then the new one's
            // Members, ready for an invitation.
            CloudEvent::SpaceCreated(space) => {
                crate::features::cloud::global_machines(cx)
                    .update(cx, |spaces, cx| spaces.after_creation(space.clone(), cx));
                return self.open_space_settings(space.clone(), true, window, cx);
            }
            CloudEvent::WakeWorkspace => {
                if self.agent.overview.owns_screen()
                    && let Some(sessions::Machine::Cloud(project_id)) =
                        self.agent.overview.focused_machine().cloned()
                    && (self.computers_shown(cx)
                        || self.hosted_project(cx).as_deref() != Some(project_id.as_str()))
                {
                    self.agent
                        .overview
                        .lookup_screen(project_id, true, &self.prefs.store, cx);
                } else {
                    self.retry_workspace_surface(cx);
                }
            }
            CloudEvent::ScreenVisibilityChanged => {
                if self.is_agent_view(cx)
                    && !self.agent.overview.open()
                    && self.sidebar.read(cx).open(cx)
                    && self.cloud.read(cx).screen_shown(cx)
                    && !self.right_shows(Surface::Screen, cx)
                {
                    self.sidebar.update(cx, |s, cx| s.reveal_screen(cx));
                }
                self.push_explorer_host(window, cx);
                self.gate_editors(window, cx);
                return cx.notify();
            }
            CloudEvent::OpenSpaceLivery(space) => {
                return self.open_space_livery_settings(space.clone(), window, cx);
            }
        }
        self.receive(window, cx);
        cx.notify();
    }
    /// `closeWorkspaceSidebars`: collapse the right sidebar and release the
    /// focus it held; drafts, widths and sessions stay.
    pub(in crate::app) fn close_workspace_sidebars(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar.update(cx, |s, cx| s.collapse(cx));
        self.set_popover(None, cx);
        self.frame.focus.focus(window, cx);
    }
    /// The hosted Project's authority: when it no longer holds, the opening
    /// in flight is cancelled and a Cloud project on screen leaves for the
    /// Homepage.
    pub(in crate::app) fn guard_cloud_authority(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let device = match self.sidebar.read(cx).own_place(cx) {
            Some((machine, _)) => machine.is_remote(),
            None => self.active_context(cx).machine().is_remote(),
        };
        let enabled = if device {
            crate::features::flags::personal_computers_available(cx)
        } else {
            crate::features::flags::cloud_enabled(&self.prefs.store, cx)
        };
        let current = if enabled {
            cloud_authority::account_key(cx)
        } else {
            None
        };
        if current.is_none() {
            self.session.docs.update(cx, |d, _| {
                d.clear_hosted_drafts();
                d.clear_cloud_pool();
            });
        }
        let Some(hosted) = self
            .session
            .project
            .update(cx, |p, cx| p.revoke_authority(current, cx))
        else {
            return;
        };
        if hosted {
            self.session.docs.update(cx, |d, _| d.clear_cloud_pool());
            self.agent.leave_hosted(cx);
            self.dialogs
                .update(cx, |d, cx| d.set_cloud_project(None, cx));
            self.close_workspace_sidebars(window, cx);
            self.receive(window, cx);
        }
        cx.notify();
    }
    /// What the Homepage asks for.
    pub(in crate::app) fn home_event(
        &mut self,
        event: &home::HomeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            home::HomeEvent::OpenProject(path) => {
                return self.open_project(path.clone(), window, cx);
            }
            home::HomeEvent::OpenImported { path, attempt } => {
                if !self.home.read(cx).owns_import_attempt(attempt) {
                    return;
                }
                self.set_popover(None, cx);
                let accepted = self.session.project.update(cx, |p, cx| {
                    p.record.pending_import = Some((path.clone(), attempt.clone()));
                    p.open_project(path.clone(), cx)
                });
                if !accepted {
                    self.finish_import_opening(path, false, cx);
                } else if self.workspace_root(cx).as_ref() == Some(path) {
                    self.finish_import_opening(path, true, cx);
                }
                self.receive(window, cx);
            }
            home::HomeEvent::ProjectLimit(org) => self.open_capacity_billing(
                crate::features::settings::BillingIntent::Projects(org.clone()),
                cx,
            ),
            home::HomeEvent::CloudCreated {
                project,
                organization,
                authority,
            } => {
                // The create endpoint already validated this exact ID and
                // destination. Do not wait on an eventually consistent listing.
                let current = crate::features::cloud::current_memberships(cx);
                if current.is_some_and(|m| {
                    m.authority() == Some(authority.as_str())
                        && m.active_organization()
                            .is_some_and(|org| org.id == *organization)
                }) && self.home_visible(cx)
                {
                    self.set_popover(None, cx);
                    self.open_cloud(project.clone(), cx);
                }
            }
            home::HomeEvent::OpenCloud(project) => {
                if self.cloud.read(cx).catalog.read(cx).is_creating(project) {
                    self.show_creating_cloud_machine_status(window, cx);
                    return;
                }
                self.set_popover(None, cx);
                self.open_cloud_entry(project.clone(), window, cx);
            }
            home::HomeEvent::ShowCreatingMachineStatus => {
                self.show_creating_cloud_machine_status(window, cx);
            }
            home::HomeEvent::OpenDevice(device_id, folder_id) => {
                self.set_popover(None, cx);
                self.open_device(device_id, folder_id, cx);
            }
            home::HomeEvent::OpenCreated {
                path,
                open,
                new_window,
            } => {
                let (path, open) = (path.clone(), open.clone());
                if *new_window {
                    cx.defer(move |cx| {
                        if let Err(error) = windows::open_created(path, open, cx) {
                            po_platform::diagnosticln!("Could not open the new window: {error:#}");
                        }
                    });
                    return;
                }
                self.set_popover(None, cx);
                self.session
                    .project
                    .update(cx, |p, cx| p.open_created(path, open, cx));
            }
            home::HomeEvent::OpenAgentCreated {
                path,
                runtime_id,
                prompt,
            } => {
                let (path, runtime_id, prompt) = (path.clone(), runtime_id.clone(), prompt.clone());
                self.set_popover(None, cx);
                self.session.project.update(cx, |p, cx| {
                    p.record.pending_agent_start = Some(project::PendingAgentStart {
                        root: path.clone(),
                        runtime_id,
                        prompt,
                    });
                    p.open_created(path, None, cx);
                });
            }
            home::HomeEvent::OpenSettings(page) => {
                return self.open_settings(*page, window, cx);
            }
            home::HomeEvent::ShareFolder { path } => {
                let path = path.clone();
                self.cloud
                    .update(cx, |c, cx| c.request_device_sharing(path, window, cx));
            }
            home::HomeEvent::Command(command) => return self.command(*command, window, cx),
            home::HomeEvent::ManageSpace(space) => {
                return self.open_space_settings(space.clone(), false, window, cx);
            }
            home::HomeEvent::CreateSpace => {
                self.cloud
                    .update(cx, |c, cx| c.open_create_space(window, cx));
            }
            home::HomeEvent::SignIn => {
                self.cloud.update(cx, |c, cx| c.open_sign_in(window, cx));
            }
            // A file error of that folder says why.
            home::HomeEvent::WindowFolder => {}
        }
        self.receive(window, cx);
        cx.notify();
    }
    /// A row of a Homepage project's "Who can open it": open its Cloud copy,
    /// or open it to my devices.
    pub(in crate::app) fn home_audience_action(
        &mut self,
        action: audience::AudienceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use audience::AudienceAction as A;
        match action {
            A::OpenCloud(project) => {
                self.set_popover(None, cx);
                self.open_cloud_entry(project, window, cx);
            }
            other => self
                .cloud
                .update(cx, |c, cx| c.run_audience_action(other, window, cx)),
        }
        self.receive(window, cx);
        cx.notify();
    }
    /// Opens an entry of the Header's project menu in this window: a local
    /// folder, or a Cloud project (`selectCloudProject`).
    pub(in crate::app) fn open_item(
        &mut self,
        item: &po_client::cloud_access::catalog::Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_popover(None, cx);
        match (&item.local_path, &item.cloud_project) {
            (Some(path), _) => self.open_project(PathBuf::from(path), window, cx),
            (None, Some(project)) => self.open_cloud_entry(project.clone(), window, cx),
            _ => {}
        }
        cx.notify();
    }
    /// `ProjectFolderNotices` and `LocalFolderCloudNotice`: what is said
    /// about the window's folder, the one that cannot be opened first.
    pub(in crate::app) fn folder_notices(
        &self,
        cx: &App,
    ) -> Vec<crate::ui::components::FloatingNotice> {
        self.home
            .read(cx)
            .folder_notice()
            .into_iter()
            .chain(self.cloud.read(cx).local_folder_notice_view(cx))
            .collect()
    }
    /// The Settings page `page`, opened.
    pub(in crate::app) fn open_settings(
        &mut self,
        page: crate::features::settings::Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_settings(Some(page), None, false, window, cx);
    }
    /// `openSpaceSettings`: Settings › Members of one space; `invite` puts
    /// the keyboard in its invitation field.
    pub(in crate::app) fn open_space_settings(
        &mut self,
        space: String,
        invite: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !invite
            && !crate::features::cloud::active_organization(cx).is_some_and(|org| org.id == space)
        {
            return;
        }
        let page = crate::features::settings::Page::Space;
        self.show_settings(Some(page), Some(space), invite, window, cx);
    }
    /// Open per-computer appearance & livery settings: pushes directly to the
    /// right-drawer `Appearance` subview in ADE View, or `Settings › Cloud Computer`
    /// when a Cloud project is active in IDE View.
    pub(in crate::app) fn open_space_livery_settings(
        &mut self,
        space: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::settings::Page;
        if self.is_agent_view(cx) {
            self.sidebar
                .update(cx, |s, cx| s.open_computer_appearance(cx));
            cx.notify();
            return;
        }
        let target_page = if self.hosted_project(cx).is_some()
            && crate::features::flags::cloud_computer_settings_enabled(&self.prefs.store, cx)
        {
            Page::CloudComputer
        } else {
            Page::General
        };
        self.show_settings(Some(target_page), space, false, window, cx);
    }
    /// Resolves `(display_name, ComputerIdentity)` for a Cloud Computer id using
    /// the same catalog ordering as `AgentBenchLauncher` and `ContextDrawer`.
    pub(in crate::app) fn resolve_cloud_computer_identity(
        &self,
        project_id: &str,
        cx: &App,
    ) -> (String, crate::ui::components::ComputerIdentity) {
        let mut cloud_entries: Vec<(String, String)> = {
            let catalog = self.cloud.read(cx).catalog.read(cx);
            let list = catalog.visible_projects(cx);
            list.into_iter().map(|e| (e.id, e.name)).collect()
        };
        if !cloud_entries.iter().any(|(id, _)| id == project_id) {
            cloud_entries.insert(
                0,
                (
                    project_id.to_owned(),
                    crate::localization::t("cloud.home.location.cloud").to_owned(),
                ),
            );
        }
        let cloud_ids: Vec<&str> = cloud_entries.iter().map(|(id, _)| id.as_str()).collect();
        let identities = self
            .agent
            .sessions
            .read(cx)
            .library()
            .resolve_computer_identities(&cloud_ids);
        let identity = identities
            .get(project_id)
            .cloned()
            .unwrap_or_else(crate::ui::components::ComputerIdentity::local_default);
        let default_name = cloud_entries
            .iter()
            .find(|(id, _)| id == project_id)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| crate::localization::t("cloud.home.location.cloud").to_owned());
        let label = identity
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(default_name);
        (label, identity)
    }

    /// Opens Settings with a fresh `resolveSettingsSpace` context: `space`
    /// locks Settings to one Space (`openSpaceSettings`); `None` (`openSettingsDialog`
    /// / `Command::Settings`) clears any earlier Space lock so Settings follows
    /// the open hosted Project or the account's default Space.
    pub(in crate::app) fn show_settings(
        &mut self,
        page: Option<crate::features::settings::Page>,
        space: Option<String>,
        invite: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::super::dialogs::{Modal, Task};
        let from_feedback = self.dialogs.read(cx).task() == Some(Task::Feedback);
        self.set_popover(None, cx);
        self.explorer.view.update(cx, |e, cx| e.dismiss_menu(cx));
        let root = self.workspace_root(cx);
        let hosted = (!self.home_visible(cx))
            .then(|| self.hosted_project(cx))
            .flatten();
        let cloud_identity = hosted
            .as_deref()
            .map(|pid| self.resolve_cloud_computer_identity(pid, cx));
        let handle = invite.then(|| window.window_handle());
        self.dialogs.update(cx, |d, cx| {
            if from_feedback {
                d.feedback.update(cx, |f, cx| f.reset(cx));
            }
            d.set_root(root, cx);
            d.settings.update(cx, |settings, cx| {
                settings.set_space_context(hosted, space, handle, cx);
                let (label, identity) = match cloud_identity {
                    Some((l, id)) => (Some(l), Some(id)),
                    None => (None, None),
                };
                settings.set_cloud_computer_identity(label, identity, cx);
                if let Some(page) = page {
                    settings.select_page(page, cx);
                }
            });
            d.open(Modal::Task(Task::Settings), cx);
        });
        if from_feedback {
            self.frame.focus.focus(window, cx);
        } else {
            self.focus_dialogs(window, cx);
        }
    }
    /// `WindowNavigationRows`: what a row of the place menu asks.
    pub(in crate::app) fn navigate(
        &mut self,
        navigate: chrome::navigation::Navigate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::settings::Page;
        use chrome::navigation::Navigate;
        if self.is_agent_view(cx) && matches!(navigate, Navigate::Home | Navigate::ShowPlace(_)) {
            return;
        }
        self.set_popover(None, cx);
        match navigate {
            Navigate::Home => self.command(Command::Home, window, cx),
            // `showHomepagePlace`: the Homepage scrolls to the place, from
            // wherever the window was.
            Navigate::ShowPlace(place) => {
                self.home.update(cx, |h, cx| h.focus_place(&place, cx));
                if !self.home_visible(cx) {
                    self.command(Command::Home, window, cx);
                }
            }
            Navigate::CreateSpace => self
                .cloud
                .update(cx, |c, cx| c.open_create_space(window, cx)),
            Navigate::OpenAccount => self.open_settings(Page::Account, window, cx),
            Navigate::OpenSettings => self.open_settings(Page::General, window, cx),
            Navigate::ProjectSettings => self.open_settings(Page::Project, window, cx),
            Navigate::SignIn => self.cloud.update(cx, |c, cx| c.open_sign_in(window, cx)),
        }
        cx.notify();
    }
    /// What the dialog layer asks of the window.
    pub(in crate::app) fn dialog_event(
        &mut self,
        event: &DialogEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DialogEvent::Command(command) => return self.command(*command, window, cx),
            DialogEvent::ReplayOnboarding => self.preview_onboarding(window, cx),
            DialogEvent::DesignStyle(path, prompt) => {
                if !self.agent.sessions.update(cx, |s, cx| {
                    s.design_style(path.clone(), prompt.clone(), window, cx)
                }) {
                    self.show_error(
                        crate::localization::t("settings.templates.draftBusy").to_string(),
                        cx,
                    );
                }
            }
            DialogEvent::OpenSlack(id) => {
                let Some(name) = self
                    .cloud
                    .read(cx)
                    .catalog
                    .read(cx)
                    .projects()
                    .iter()
                    .find(|p| p.id == *id)
                    .map(|p| p.name.clone())
                else {
                    return;
                };
                let target = crate::app::cloud_agents_ui::AddTarget::Chat(
                    po_client::cloud_access::chat_apps::Platform::Slack,
                );
                self.cloud.update(cx, |c, cx| {
                    c.open_agents_add_for_project(id.clone(), name, Some(target), window, cx)
                });
            }
            DialogEvent::OpenImport => {
                self.home.update(cx, |h, cx| h.begin_import(window, cx));
            }
            DialogEvent::CreateSpace => self
                .cloud
                .update(cx, |c, cx| c.open_create_space(window, cx)),
            DialogEvent::RequestSignIn => self.cloud.update(cx, |c, cx| {
                if crate::features::cloud::account::has_account(cx)
                    && crate::features::computers::read(cx).is_some_and(|catalog| catalog.reauth)
                {
                    c.open_ade_sign_in(window_cloud::sign_in::Reason::VerifyAccess, window, cx);
                } else {
                    c.open_sign_in(window, cx);
                }
            }),
            DialogEvent::Computer(action) => {
                use crate::features::settings::ComputerAction;
                match action {
                    ComputerAction::AddCloud => self.open_new_cloud_machine(window, cx),
                    ComputerAction::AddPersonal => self.cloud.update(cx, |c, cx| {
                        c.open_ade_sign_in(window_cloud::sign_in::Reason::AddComputer, window, cx);
                    }),
                    ComputerAction::FolderPermission {
                        folder,
                        name,
                        writable,
                        agent,
                    } => {
                        if crate::features::flags::personal_computers_available(cx) {
                            let target = super::super::computer_sharing::Target::Settings {
                                folder: folder.clone(),
                                name: name.clone(),
                            };
                            self.cloud.update(cx, |c, cx| {
                                c.open_computer_sharing(target, false, window, cx);
                                c.choose_folder_permission(*writable, *agent, cx);
                            });
                        }
                    }
                    ComputerAction::SetShape { management, shape } => {
                        let project = management.project();
                        if management.can_rename()
                            && self
                                .cloud
                                .read(cx)
                                .catalog
                                .read(cx)
                                .management(project, cx)
                                .as_ref()
                                == Some(management)
                        {
                            let (_, mut identity) =
                                self.resolve_cloud_computer_identity(project, cx);
                            identity.shape = *shape;
                            self.agent.sessions.update(cx, |s, cx| {
                                s.set_computer_identity(project.to_owned(), identity, cx)
                            });
                        }
                    }
                    ComputerAction::DeleteCloud { management, name } => {
                        if self
                            .cloud
                            .read(cx)
                            .catalog
                            .read(cx)
                            .delete_permission(management.project(), cx)
                            .as_ref()
                            .ok()
                            == Some(management)
                        {
                            self.confirm_delete_cloud_computer(
                                management.clone(),
                                name.clone(),
                                window,
                                cx,
                            );
                        }
                    }
                }
            }
            DialogEvent::AddSharedFolder => {
                if crate::features::flags::personal_computers_available(cx) {
                    self.cloud
                        .update(cx, |c, cx| c.choose_shared_folder(window, cx));
                }
            }
            DialogEvent::FolderSharing { folder, name } => {
                let target = super::super::computer_sharing::Target::Settings {
                    folder: folder.clone(),
                    name: name.clone(),
                };
                self.cloud
                    .update(cx, |c, cx| c.open_computer_sharing(target, false, window, cx));
            }
            DialogEvent::Closed => self.frame.focus.focus(window, cx),
            DialogEvent::Error(error) => {
                self.show_error(error.clone(), cx);
                self.frame.focus.focus(window, cx);
            }
            DialogEvent::ModelConfigurationChanged => {
                self.agent.reload_configuration(cx);
            }
            DialogEvent::CloudSandboxChanged { project, sandbox } => {
                let (project, sandbox) = (project.clone(), sandbox.clone());
                self.cloud
                    .update(cx, |c, cx| c.sync_sandbox(&project, sandbox, cx));
            }
            DialogEvent::CloudComputerBannerChanged { project, banner } => {
                let project = project.clone();
                let banner = *banner;
                let (_, mut identity) = self.resolve_cloud_computer_identity(&project, cx);
                identity.set_banner(banner);
                self.agent.sessions.update(cx, |s, cx| {
                    s.set_computer_identity(project, identity, cx);
                });
            }
            DialogEvent::ForgetProject(path) => {
                let path = path.clone();
                self.prefs
                    .store
                    .update(cx, |p, cx| p.change(|p| p.forget_project(&path), cx));
                if self.workspace_root(cx).as_deref() == Some(path.as_path()) {
                    return self.command(Command::Home, window, cx);
                }
            }
            DialogEvent::Rename { path, name } => {
                let (path, name) = (path.clone(), name.clone());
                self.explorer
                    .session
                    .update(cx, |session, cx| session.rename(path, name, cx));
                self.frame.focus.focus(window, cx);
            }
            DialogEvent::Created {
                workspace,
                parent,
                path,
                folder,
                nodes,
            } => {
                self.frame.focus.focus(window, cx);
                let same_ws = self.files(cx).workspace.as_ref().is_some_and(|ws| {
                    std::sync::Arc::ptr_eq(ws, workspace)
                        || matches!(
                            (
                                ws.resource_id(std::path::Path::new("")),
                                workspace.resource_id(std::path::Path::new("")),
                            ),
                            (Ok(a), Ok(b)) if a == b
                        )
                });
                if !same_ws {
                    return;
                }
                if let Err(error) = nodes {
                    self.show_error(
                        crate::localization::tf(
                            "native.create.refreshFailed",
                            &[("error", error.to_string().into())],
                        ),
                        cx,
                    );
                }
                let listing = nodes.as_ref().ok().cloned();
                let (parent, path) = (parent.clone(), path.clone());
                self.explorer
                    .session
                    .update(cx, |e, cx| e.entry_created(&parent, listing, &path, cx));
                if workspace.local_root().is_none() {
                    self.explorer
                        .session
                        .update(cx, |e, cx| e.refresh_published(cx));
                }
                if parent.as_os_str().is_empty() {
                    self.sync_cloud_home_previews(cx);
                }
                if !folder && !self.files(cx).allow_quit {
                    self.cloud.update(cx, |c, cx| c.close_screen(cx));
                    self.session
                        .docs
                        .update(cx, |d, _| d.begin(Intent::OpenFile(path)));
                    if self.is_agent_view(cx) {
                        self.sidebar.update(cx, |s, cx| s.open_preview(cx));
                    }
                }
            }
        }
        self.receive(window, cx);
        cx.notify();
    }
    /// Open the create form for `kind` in `parent` (the Explorer's menus).
    pub(in crate::app) fn start_create(
        &mut self,
        kind: crate::features::create_new::Entry,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.files(cx).is_quitting() || self.modal(cx) || !kind.available() {
            crate::platform::diagnostics::note(
                "[create-entry] blocked",
                &[
                    (
                        "quitting",
                        if self.files(cx).is_quitting() {
                            "true"
                        } else {
                            "false"
                        },
                    ),
                    ("modal", if self.modal(cx) { "true" } else { "false" }),
                    ("available", if kind.available() { "true" } else { "false" }),
                ],
            );
            return;
        }
        // In ADE View, `ExplorerSession::begin_switch` can render a cached empty
        // tree before the backing workspace has entered; wake/connect the target
        // machine and run the create automatically as soon as it lands.
        if let Some(target) = self.explorer.session.read(cx).preview_target().cloned() {
            let already_active = match &target {
                explorer::SwitchingTarget::Cloud { project_id, .. } => {
                    self.hosted_project(cx).as_deref() == Some(project_id.as_str())
                        && self.files(cx).cloud_opening().is_none()
                }
                explorer::SwitchingTarget::Local(root) => {
                    self.workspace_root(cx).as_deref() == Some(root.as_path())
                }
                explorer::SwitchingTarget::Remote {
                    device_id,
                    folder_id,
                    ..
                } => self
                    .files(cx)
                    .workspace
                    .as_ref()
                    .is_some_and(|ws| ws.matches_remote(device_id, folder_id)),
            };
            if !already_active {
                self.session.project.update(cx, |p, _| {
                    p.record.pending_create = Some((kind, parent.clone()));
                });
                let kept = self.sidebar.read(cx).own_place(cx).is_some();
                match target {
                    // The tree in view is the right side's own.
                    target if kept => self.bind_folder(
                        target.into_workspace(),
                        Some(WakeReason::ComputeSurfaceVisible),
                        window,
                        cx,
                    ),
                    explorer::SwitchingTarget::Cloud { project_id, .. } => {
                        self.sync_cloud_workspace_silently(
                            project_id,
                            Some(WakeReason::ComputeSurfaceVisible),
                            window,
                            cx,
                        );
                    }
                    explorer::SwitchingTarget::Local(root) => {
                        self.sync_local_workspace_silently(root, window, cx);
                    }
                    explorer::SwitchingTarget::Remote {
                        device_id,
                        folder_id,
                        ..
                    } => {
                        self.sync_remote_workspace_silently(device_id, Some(folder_id), window, cx);
                    }
                }
                self.sync_dialog_status(cx);
                return;
            }
        }
        if self.files(cx).is_preparing() {
            if self.is_agent_view(cx) && self.session.project.read(cx).silent_opening(cx) {
                self.session.project.update(cx, |p, _| {
                    p.record.pending_create = Some((kind, parent.clone()));
                });
                self.sync_dialog_status(cx);
            }
            return;
        }
        let Some(ws) = self.files(cx).workspace.clone() else {
            crate::platform::diagnostics::note(
                "[create-entry] blocked",
                &[("reason", "no_workspace")],
            );
            return;
        };
        if ws.lost() {
            self.session.project.update(cx, |p, cx| {
                p.record.pending_create = Some((kind, parent.clone()));
                p.reopen_lost(cx);
            });
            if self.files(cx).recovering() || self.opening(cx) {
                self.sync_dialog_status(cx);
                return;
            }
            self.session.project.update(cx, |p, _| {
                p.record.pending_create = None;
            });
        }
        if !ws.capabilities().create || self.explorer.session.read(cx).switching_target().is_some()
        {
            return;
        }
        let known_children = self.explorer.session.read(cx).known_children(&parent);
        // A file is made at once as `Untitled` and opened, to be renamed
        // whenever; a folder still asks for its name.
        self.dialogs.update(cx, |d, cx| {
            if kind == crate::features::create_new::Entry::Folder {
                d.create_entry(ws, parent, kind, window, cx)
            } else {
                d.create_untitled(ws, parent, kind, known_children, window, cx)
            }
        });
        self.sync_dialog_status(cx);
    }
    pub(in crate::app) fn active_context<'a>(
        &self,
        cx: &'a App,
    ) -> &'a super::super::active_context::ActiveContext {
        self.agent.sessions.read(cx).context()
    }

    fn browse_workspace(
        &mut self,
        target: super::super::active_context::WorkspaceTarget,
        cx: &mut Context<Self>,
    ) {
        self.agent
            .sessions
            .update(cx, |s, cx| s.browse_workspace(target, cx));
    }

    /// The chat goes to `target`. Whether the window's folder goes with it: not
    /// while the right side keeps another one.
    fn chat_takes_folder(
        &mut self,
        target: &super::super::active_context::WorkspaceTarget,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.active_context(cx).workspace() != Some(target) {
            self.sidebar.update(cx, |s, cx| s.close_home_detail(cx));
            self.browse_workspace(target.clone(), cx);
        }
        !self.sidebar.read(cx).keeps_another(target, cx)
    }

    /// The three providers share one handoff. Cancel the previous preparation
    /// even if the new computer can show its chat without opening any files.
    fn begin_workspace_switch(
        &mut self,
        target: super::super::active_context::WorkspaceTarget,
        label: Option<String>,
        cx: &mut Context<Self>,
    ) {
        use super::super::active_context::WorkspaceTarget;
        self.session
            .project
            .update(cx, |p, cx| p.cancel_superseded(&target, cx));
        if !self.is_agent_view(cx) {
            return;
        }
        let cloud = target.cloud_project().map(str::to_owned);
        let pending = match target {
            WorkspaceTarget::Local(path) => explorer::SwitchingTarget::Local(path),
            WorkspaceTarget::Cloud(project_id) => {
                explorer::SwitchingTarget::Cloud { project_id, label }
            }
            WorkspaceTarget::Remote {
                device_id,
                folder_id,
            } => explorer::SwitchingTarget::Remote {
                device_id,
                folder_id,
                label,
            },
        };
        // Selecting another conversation in a ready workspace changes only
        // the chat. A pending file load, authority change or retry still binds.
        if self.sidebar_computers(cx)
            && self.explorer.session.read(cx).showing_target(&pending)
            && self.sidebar.read(cx).same_destination(cloud.as_deref(), cx)
        {
            return;
        }
        self.explorer
            .session
            .update(cx, |e, cx| e.begin_switch(pending, cx));
        self.sidebar
            .update(cx, |s, cx| s.begin_context_switch(cloud, cx));
    }

    /// Quietly syncs the file workspace without blocking the Agent view.
    fn sync_local_workspace_silently(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_mode() {
            return;
        }
        let target = super::super::active_context::WorkspaceTarget::Local(root.clone());
        if self.chat_takes_folder(&target, cx) {
            self.bind_local_folder(root, window, cx);
        } else {
            self.agent
                .launcher
                .update(cx, |l, cx| l.ensure_local_root(root, cx));
        }
    }
    /// The window opens `root`.
    fn bind_local_folder(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_workspace_switch(
            super::super::active_context::WorkspaceTarget::Local(root.clone()),
            None,
            cx,
        );
        if self.workspace_root(cx).as_deref() == Some(root.as_path()) {
            let mut cancelled = false;
            self.session.project.update(cx, |p, cx| {
                if p.opening(cx) || p.awaiting_session.is_some() {
                    p.cancel_workspace_opening(cx);
                    cancelled = true;
                }
                if p.home {
                    p.home = false;
                    cx.notify();
                }
            });
            if cancelled {
                self.receive(window, cx);
            }
            return;
        }
        let accepted = self
            .session
            .project
            .update(cx, |p, cx| p.open_project_silently(root, cx));
        if accepted {
            self.receive(window, cx);
        }
    }
    /// Quietly binds the window's file workspace (Right Context Drawer / Explorer)
    /// to a remote physical computer's shared folder over Channel 2 (`DeviceFolder`)
    /// without leaving ADE View or disturbing live Agent tabs.
    fn sync_remote_workspace_silently(
        &mut self,
        device_id: String,
        folder_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_mode() {
            return;
        }
        let Some((remote, _)) = self.shared_folder(&device_id, folder_id.as_deref(), cx) else {
            return;
        };
        let target = super::super::active_context::WorkspaceTarget::Remote {
            device_id: device_id.clone(),
            folder_id: remote.folder.clone(),
        };
        let follow = self.chat_takes_folder(&target, cx);
        self.agent.sessions.update(cx, |sessions, cx| {
            sessions.load_remote_history(&device_id, &remote.folder, cx);
        });
        if follow {
            self.bind_shared_folder(device_id, remote.folder, window, cx);
        }
    }
    /// A folder another computer shares with this one now.
    fn shared_folder(
        &mut self,
        device_id: &str,
        folder_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<(po_client::cloud_access::catalog::RemoteFolder, String)> {
        let resolved = crate::features::computers::current(cx)
            .and_then(|c| c.remote_folder_for(device_id, folder_id));
        if resolved.is_none() {
            self.session
                .project
                .update(cx, |p, _| p.record.pending_create = None);
            // Ensure catalog refreshes in case the remote folder list was not yet loaded.
            let enabled = crate::features::flags::personal_computers_available(cx);
            crate::features::computers::global(cx)
                .update(cx, |c, cx| c.ensure(enabled, true, true, cx));
        }
        resolved
    }
    /// The window opens a folder another computer shares.
    fn bind_shared_folder(
        &mut self,
        device_id: String,
        folder_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((remote, name)) = self.shared_folder(&device_id, Some(&folder_id), cx) else {
            return;
        };
        let resolved_folder = remote.folder.clone();
        self.begin_workspace_switch(
            super::super::active_context::WorkspaceTarget::Remote {
                device_id: device_id.clone(),
                folder_id: resolved_folder.clone(),
            },
            Some(name),
            cx,
        );
        let already_bound = self
            .files(cx)
            .workspace
            .as_ref()
            .is_some_and(|ws| ws.matches_remote(&device_id, &resolved_folder));
        if already_bound {
            self.session.project.update(cx, |p, cx| {
                if p.opening(cx) || p.awaiting_session.is_some() {
                    p.cancel_workspace_opening(cx);
                }
            });
            return;
        }
        if let Err(error) = self.session.project.update(cx, |p, cx| {
            p.open_device_silently(&remote.device, &remote.folder, cx)
        }) {
            self.explorer.session.update(cx, |e, cx| {
                e.fail_device(&device_id, &resolved_folder, error, cx)
            });
        }
        self.receive(window, cx);
    }

    /// Reconciles remote computer session statuses from the Cloud status table
    /// when the user expands a remote computer in the sidebar. Opens ZERO SSH
    /// tunnels so computers with >16 shared folders never hit `MAX_TUNNELS_PER_DEVICE`.
    /// Only the active path loads its history over the Server connection.
    fn sync_remote_sessions(&mut self, _device_id: String, cx: &mut Context<Self>) {
        if self.file_mode() || !crate::features::flags::personal_computers_available(cx) {
            return;
        }
        crate::features::computers::server_status_feed(cx).update(cx, |f, _| f.reconcile_now());
    }

    /// Keeps `DesktopComputerDirectory` and `ServerStatusFeed` (P3/P5 SSE + reconcile) running
    /// whenever `personal_computers_available` is on and the user is signed in.
    fn ensure_server_status_feed(&mut self, cx: &mut Context<Self>) {
        let enabled = crate::features::flags::personal_computers_available(cx);
        crate::features::computers::discover(&self.prefs.store, false, cx);
        crate::features::computers::server_status_feed(cx)
            .update(cx, |f, cx| f.ensure(enabled, cx));
    }

    /// Attaches the zero-latency Chat Plane and probes Cloud Computer Server
    /// sessions for `project_id` with ZERO sandbox/compute wake.
    pub(in crate::app) fn sync_cloud_sessions(
        &mut self,
        project_id: String,
        cx: &mut Context<Self>,
    ) {
        if self.file_mode() || !self.is_agent_view(cx) {
            return;
        }
        self.agent.launcher.update(cx, |l, cx| {
            l.ensure_cloud_chat_plane(&project_id, cx);
        });
        crate::features::cloud::global_computer_agents(cx)
            .update(cx, |store, cx| store.probe_status(&project_id, cx));
        crate::features::cloud::global_chat_sessions(cx)
            .update(cx, |idx, cx| idx.refresh_project(&project_id, cx));
    }
    /// Whether `project_id` already has a live, authorized `Arc<Workspace>` in
    /// `WorkspacePool` (0ms warm hit without waking compute).
    fn has_warm_cloud(&self, project_id: &str, cx: &App) -> bool {
        let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx) else {
            return false;
        };
        self.session
            .docs
            .read(cx)
            .has_warm_cloud(&binding, project_id)
    }
    /// Speculatively warms a Cloud Machine (`WorkspacePool` + `ExplorerSession`
    /// retained tree + `MachinePool` Compute Plane) on the low-priority
    /// background lane without altering the window's active context or focus.
    pub(in crate::app) fn prewarm_cloud_machine(
        &mut self,
        project_id: String,
        cx: &mut Context<Self>,
    ) {
        if self.file_mode() || !self.is_agent_view(cx) {
            return;
        }
        self.agent.launcher.update(cx, |l, cx| {
            l.ensure_cloud_chat_plane(&project_id, cx);
        });
        if self.agent.launcher.read(cx).is_cloud_live(&project_id)
            && self.hosted_project(cx).as_deref() == Some(project_id.as_str())
        {
            return;
        }
        let Some((broker, binding)) = crate::features::cloud::account::broker_and_binding(cx)
        else {
            return;
        };
        self.session
            .docs
            .update(cx, |d, _| d.prewarm_cloud(broker, binding, project_id));
        self.sync_cloud_attempts(cx);
    }
    /// `IntentWakeRouter`: wakes a Cloud
    /// Machine's Compute / Sandbox Plane only for explicit compute intents
    /// (`NewChat`, debounced `TypingIntent`, open right-drawer compute surface,
    /// or `Submit`) while keeping read-only history browsing zero-cost.
    pub(in crate::app) fn wake_cloud_compute(
        &mut self,
        project_id: String,
        reason: WakeReason,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_mode() {
            return;
        }
        self.agent.launcher.update(cx, |l, cx| {
            l.ensure_cloud_chat_plane(&project_id, cx);
        });
        let snapshot = ComputePlaneSnapshot {
            compute_live: self.agent.launcher.read(cx).is_cloud_live(&project_id),
            workspace_warm: self.has_warm_cloud(&project_id, cx),
            compute_surface_visible: self.sidebar.read(cx).needs_cloud_compute(cx),
            files_primary: !self.is_agent_view(cx),
        };
        match decide_wake(Some(reason), snapshot) {
            WakeDecision::OpenWorkspace => {
                self.sync_cloud_workspace_silently(project_id, Some(reason), window, cx);
            }
            WakeDecision::PrewarmBackground => {
                self.prewarm_cloud_machine(project_id.clone(), cx);
                if reason == WakeReason::Submit {
                    self.mark_cloud_action(&project_id, cx);
                }
            }
            WakeDecision::DoNotWake => {}
        }
    }
    fn mark_cloud_action(&self, project: &str, cx: &mut App) {
        let generation = self.active_context(cx).generation();
        self.session
            .docs
            .update(cx, |d, _| d.mark_cloud_action(project, generation));
    }
    /// Syncs `ActiveContext`, Control Plane (`Hub` @ `0ms`), and right-drawer
    /// state for `project_id`, waking the Cloud Compute / Sandbox Plane ONLY
    /// when `wake_reason` carries an explicit compute intent, the right drawer
    /// displays a compute surface (`Files | Preview | Screen | CloudHistory`),
    /// the machine is already warm in `WorkspacePool` (`0ms` hit), or we are in
    /// IDE View.
    fn sync_cloud_workspace_silently(
        &mut self,
        project_id: String,
        wake_reason: Option<WakeReason>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_mode() {
            return;
        }
        self.agent.launcher.update(cx, |l, cx| {
            l.ensure_cloud_chat_plane(&project_id, cx);
        });
        let target = super::super::active_context::WorkspaceTarget::Cloud(project_id.clone());
        if self.chat_takes_folder(&target, cx) {
            return self.bind_cloud_workspace(project_id, wake_reason, window, cx);
        }
        // The chat wakes its computer on its own; the folder on the right stays.
        if matches!(
            wake_reason,
            Some(WakeReason::NewChat | WakeReason::TypingIntent | WakeReason::Submit)
        ) {
            self.prewarm_cloud_machine(project_id.clone(), cx);
            if wake_reason != Some(WakeReason::TypingIntent) {
                self.mark_cloud_action(&project_id, cx);
            }
        }
    }
    /// The window opens a Cloud computer's workspace, waking it when
    /// `wake_reason` or what is in view needs that.
    fn bind_cloud_workspace(
        &mut self,
        project_id: String,
        wake_reason: Option<WakeReason>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = match &self.cloud.read(cx).catalog.read(cx).state {
            crate::features::cloud::CatalogState::Ready(entries) => entries
                .iter()
                .find(|e| e.id == project_id)
                .map(|e| e.name.clone()),
            _ => None,
        };
        self.begin_workspace_switch(
            super::super::active_context::WorkspaceTarget::Cloud(project_id.clone()),
            label,
            cx,
        );
        let nav_gen = self.active_context(cx).generation();
        crate::platform::diagnostics::note(
            "[context-switch] cloud",
            &[
                ("project", &project_id),
                ("generation", &nav_gen.to_string()),
            ],
        );
        if self.hosted_project(cx).as_deref() == Some(project_id.as_str())
            && self.files(cx).cloud_opening().is_none()
        {
            if !self.agent.launcher.read(cx).is_cloud_live(&project_id)
                && let Some(ws) = self.files(cx).workspace.clone()
            {
                self.agent.enter_workspace(&ws, self.is_agent_view(cx), cx);
            }
            return;
        }
        let already_opening = self.files(cx).cloud_opening().is_some()
            && self.session.project.read(cx).record.cloud.as_deref() == Some(project_id.as_str());
        let explicit = matches!(
            wake_reason,
            Some(WakeReason::ComputeSurfaceVisible | WakeReason::Submit | WakeReason::NewChat)
        );
        if already_opening {
            if explicit {
                self.mark_cloud_action(&project_id, cx);
            }
            return;
        }
        let snapshot = ComputePlaneSnapshot {
            compute_live: self.agent.launcher.read(cx).is_cloud_live(&project_id),
            workspace_warm: self.has_warm_cloud(&project_id, cx),
            compute_surface_visible: self.sidebar.read(cx).needs_cloud_compute(cx),
            files_primary: !self.is_agent_view(cx),
        };
        if self.is_agent_view(cx) {
            if decide_wake(wake_reason, snapshot) != WakeDecision::OpenWorkspace {
                return;
            }
            if !snapshot.compute_live {
                // Files opened beside a chat never retarget its composer.
                let chat = self.active_context(cx).matches_cloud(&project_id);
                self.agent.launcher.update(cx, |l, cx| {
                    if chat {
                        l.begin_cloud_switch(project_id.clone(), cx);
                    }
                });
            }
            self.open_cloud_silently(project_id.clone(), cx);
            if explicit {
                self.mark_cloud_action(&project_id, cx);
            }
        } else {
            self.open_cloud(project_id, cx);
        }
        self.receive(window, cx);
    }
    /// The window opens `target` without asking the chat.
    fn bind_folder(
        &mut self,
        target: super::super::active_context::WorkspaceTarget,
        wake: Option<WakeReason>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::super::active_context::WorkspaceTarget;
        if self.file_mode() {
            return;
        }
        match target {
            WorkspaceTarget::Local(root) => self.bind_local_folder(root, window, cx),
            WorkspaceTarget::Cloud(project) => {
                self.agent.launcher.update(cx, |l, cx| {
                    l.ensure_cloud_chat_plane(&project, cx);
                });
                self.bind_cloud_workspace(project, wake, window, cx);
            }
            WorkspaceTarget::Remote {
                device_id,
                folder_id,
            } => self.bind_shared_folder(device_id, folder_id, window, cx),
        }
    }

    /// The folder the right side opens on `machine`: the one it had, the
    /// chat's, or the usual one. None while the computer shares none.
    fn folder_on(
        &self,
        machine: &sessions::Machine,
        cx: &App,
    ) -> Option<super::super::active_context::WorkspaceTarget> {
        use super::super::active_context::WorkspaceTarget;
        let context = self.active_context(cx);
        let known = self
            .sidebar
            .read(cx)
            .kept_folder(machine)
            .or_else(|| context.workspace().filter(|t| t.machine() == *machine))
            .cloned();
        match machine {
            sessions::Machine::Cloud(project) => Some(WorkspaceTarget::Cloud(project.clone())),
            sessions::Machine::Local => known.or_else(|| {
                let root = self.inspect_local_root(cx);
                Some(WorkspaceTarget::Local(root))
            }),
            sessions::Machine::Remote(device) => {
                let sessions = self.agent.sessions.read(cx);
                let folder = known
                    .as_ref()
                    .and_then(|t| Some(t.remote_target()?.1.to_owned()))
                    .or_else(|| sessions.selected_remote_folder(device));
                let catalog = crate::features::computers::current(cx)?;
                let host = catalog
                    .other_device(device)
                    .filter(|host| catalog.reachable(host, cx))?;
                Some(WorkspaceTarget::Remote {
                    device_id: device.clone(),
                    folder_id: host.entry_project(folder.as_deref())?.id.clone(),
                })
            }
        }
    }

    /// The Cloud computer whose folder the window has open or is opening.
    pub(super) fn folder_project(&self, cx: &App) -> Option<String> {
        let (_, folder) = self.sidebar.read(cx).place(cx)?;
        folder?.cloud_project().map(str::to_owned)
    }

    /// The right side goes to `folder` of `machine`. The chat stays.
    pub(in crate::app) fn keep_on_right(
        &mut self,
        machine: sessions::Machine,
        folder: Option<super::super::active_context::WorkspaceTarget>,
        wake: Option<WakeReason>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.computers_shown(cx) {
            return;
        }
        self.sidebar
            .update(cx, |s, cx| s.keep_place((machine, folder.clone()), cx));
        match folder {
            Some(folder) => self.bind_folder(folder, wake, window, cx),
            None => self.leave_folder(cx),
        }
    }

    /// The computer in view has nothing open.
    fn leave_folder(&mut self, cx: &mut Context<Self>) {
        self.session.project.update(cx, |p, cx| {
            p.cancel_workspace_opening(cx);
            p.revoke_authority(None, cx);
        });
        // A folder of this Mac stays open, out of sight, to come back to.
        if self.workspace_root(cx).is_none() {
            self.explorer
                .session
                .update(cx, |e, cx| e.clear_workspace(cx));
        }
        self.sidebar
            .update(cx, |s, cx| s.begin_context_switch(None, cx));
    }

    /// The Files tab of any computer.
    fn open_computer_files(
        &mut self,
        machine: &sessions::Machine,
        show: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.computers_shown(cx) {
            return;
        }
        let folder = self.folder_on(machine, cx);
        let wake = show.then_some(WakeReason::ComputeSurfaceVisible);
        self.keep_on_right(machine.clone(), folder, wake, window, cx);
        if show {
            self.sidebar.update(cx, |s, cx| s.open_files(cx));
        }
    }

    /// A file the chat names. Following it is the one time the right side goes
    /// to the chat's folder.
    fn open_linked_file(
        &mut self,
        root: &std::path::Path,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::super::active_context::WorkspaceTarget;
        use po_client::application::computers::ConnectionTarget;
        let target = if let Some((device, folder)) =
            sessions::Machine::remote_target_from_tab_root(root)
        {
            let Some((remote, _)) = self.shared_folder(device, Some(folder), cx) else {
                return;
            };
            WorkspaceTarget::Remote {
                device_id: remote.device,
                folder_id: remote.folder,
            }
        } else if let Some(project) = ConnectionTarget::cloud_project_from_tab_root(root) {
            WorkspaceTarget::Cloud(project.to_owned())
        } else {
            WorkspaceTarget::Local(root.to_owned())
        };
        let local = matches!(target, WorkspaceTarget::Local(_));
        let (path, found) = if local {
            let path = match path.strip_prefix("~/") {
                Some(rest) => crate::platform::paths::home_dir()
                    .join(rest)
                    .to_string_lossy()
                    .into_owned(),
                None => path,
            };
            let Some(found) = resolve_local_agent_file_relative(root, &path) else {
                let file = PathBuf::from(&path);
                if file.is_absolute() && file.is_file() {
                    let _ = crate::app::windows::open_file(file, cx);
                }
                return;
            };
            (path, Some(found))
        } else {
            (path, None)
        };
        let wake = ComputeSurface::Preview.wake_reason();
        self.keep_on_right(target.machine(), Some(target.clone()), wake, window, cx);
        let files = self.files(cx);
        let ready = files.cloud_opening().is_none()
            && files.workspace.as_ref().and_then(|ws| ws.target()).as_ref() == Some(&target);
        if ready {
            let rows = &self.explorer.session.read(cx).tree().rows;
            let Some(file) = found.or_else(|| resolve_cloud_agent_file_relative(&path, rows))
            else {
                return;
            };
            self.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFile(file)));
        } else {
            self.session.project.update(cx, |p, _| match found {
                Some(file) => p.record.open_first = Some(file),
                None => p.record.open_link = Some((target, path)),
            });
        }
        self.sidebar.update(cx, |s, cx| s.open_preview(cx));
        self.receive(window, cx);
    }

    /// The other computer's folder is in: find the file the chat named.
    pub(super) fn settle_linked_file(
        &mut self,
        entered: &super::super::active_context::WorkspaceTarget,
        cx: &mut Context<Self>,
    ) {
        let link = self
            .session
            .project
            .update(cx, |p, _| p.record.open_link.take());
        if let Some((target, path)) = link
            && target == *entered
            && let Some(file) = resolve_cloud_agent_file_relative(
                &path,
                &self.explorer.session.read(cx).tree().rows,
            )
        {
            self.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFile(file)));
        }
    }

    /// The right side gave its own folder up.
    fn follow_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use super::super::active_context::WorkspaceTarget;
        if !self.is_agent_view(cx) {
            // The IDE view has one folder for everything: the one it shows.
            if let Some(target) = self.files(cx).workspace.as_ref().and_then(|ws| ws.target()) {
                self.browse_workspace(target, cx);
            }
            return;
        }
        let context = self.active_context(cx);
        let machine = context.machine().clone();
        match (context.workspace().cloned(), machine) {
            (Some(WorkspaceTarget::Local(root)), _) => {
                self.sync_local_workspace_silently(root, window, cx);
            }
            (Some(WorkspaceTarget::Cloud(project)), _) => {
                self.sync_cloud_workspace_silently(project, None, window, cx);
            }
            (
                Some(WorkspaceTarget::Remote {
                    device_id,
                    folder_id,
                }),
                _,
            ) => {
                self.sync_remote_workspace_silently(device_id, Some(folder_id), window, cx);
            }
            (None, sessions::Machine::Remote(device)) => {
                self.show_remote_machine(&device, window, cx);
            }
            (None, _) => {}
        }
    }

    /// The computer whose files the right side keeps open can stop sharing
    /// them, go offline and come back.
    fn guard_kept_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.sidebar.read(cx).own_place(cx).cloned();
        let Some((machine @ sessions::Machine::Remote(_), folder)) = place else {
            return;
        };
        if !self.computers_shown(cx) {
            return;
        }
        let next = self.folder_on(&machine, cx);
        if next != folder {
            self.keep_on_right(machine, next, None, window, cx);
        }
    }

    /// A chat or folder change ends the input lease, not the visible ADE
    /// monitor on the same computer. Home owns a separate screen selection.
    fn prepare_workspace_screen(&mut self, machine: &sessions::Machine, cx: &mut Context<Self>) {
        if self.agent.overview.open() {
            return;
        }
        // The right side keeps the computer it looks at, whatever the chat does.
        if self.computers_shown(cx) {
            return self
                .cloud
                .update(cx, |c, cx| c.release_screen_control(cx));
        }
        let keep = self.is_agent_view(cx)
            && self.sidebar.read(cx).viewing_screen(cx)
            && self.cloud.read(cx).screen.read(cx).bound_machine().as_ref() == Some(machine);
        self.cloud.update(cx, |c, cx| {
            if keep {
                c.release_screen_control(cx);
                c.set_screen_expanded(false, cx);
            } else {
                c.close_screen(cx);
            }
        });
    }

    /// What the Agent-view session store tells the window.
    pub(in crate::app) fn sessions_event(
        &mut self,
        event: &sessions::SessionsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::super::active_context::WorkspaceTarget;
        use sessions::SessionsEvent;
        match event {
            SessionsEvent::RetryRemote { generation } => {
                if let Some((device, folder)) = self
                    .agent
                    .sessions
                    .update(cx, |s, cx| s.retry_remote(*generation, cx))
                {
                    self.sync_remote_workspace_silently(device, Some(folder), window, cx);
                }
            }
            SessionsEvent::LocalSubmitted { session } => {
                self.agent
                    .sidebar
                    .update(cx, |sidebar, cx| sidebar.reveal_submission(session, cx));
            }
            SessionsEvent::Activated { generation } => {
                let in_overview = self.agent.overview.open();
                if !self.active_context(cx).is_current(*generation) {
                    return;
                }
                if in_overview {
                    let current = self.agent.sessions.read(cx).shown();
                    let previous = self.agent.overview.chat().map(|(_, id)| id.as_str());
                    if previous != current {
                        self.sidebar.update(cx, |s, cx| s.close_home_detail(cx));
                        self.cloud.update(cx, |c, cx| c.release_screen_control(cx));
                    }
                    self.open_overview_chat(cx);
                }
                let active = self.active_context(cx);
                let target = active.workspace().cloned();
                let is_draft = matches!(
                    active.intent(),
                    super::super::active_context::ContextIntent::NewDraft
                ) && self.agent.overview.restoring_generation.take()
                    != Some(*generation)
                    && !self.agent.sidebar.read(cx).browsing_device(*generation);
                self.set_popover(None, cx);
                if !in_overview {
                    self.prepare_workspace_screen(
                        &self.agent.sessions.read(cx).active_machine(),
                        cx,
                    );
                }
                match target {
                    Some(WorkspaceTarget::Local(folder)) => {
                        if self.files(cx).workspace.is_some()
                            || self.session.project.read(cx).opening(cx)
                            || self.session.project.read(cx).awaiting_session.is_some()
                            || self.sidebar.read(cx).hosted_project(cx).is_some()
                        {
                            self.sync_local_workspace_silently(folder, window, cx);
                        }
                    }
                    None => return,
                    Some(WorkspaceTarget::Cloud(project_id)) => {
                        self.sync_cloud_workspace_silently(
                            project_id.clone(),
                            is_draft.then_some(WakeReason::NewChat),
                            window,
                            cx,
                        );
                    }
                    Some(WorkspaceTarget::Remote {
                        device_id,
                        folder_id,
                    }) => {
                        self.sync_remote_workspace_silently(
                            device_id.clone(),
                            Some(folder_id.clone()),
                            window,
                            cx,
                        );
                    }
                }
            }
        }
        cx.notify();
    }
    /// What Puppy Two's left Agent sidebar asks of the window.
    /// Subscribes `Shell` to all first-class `AgentCore` entities (keeping
    /// `src/app/mod.rs` under its composition-root size ceiling).
    pub(in crate::app) fn wire_agent_events(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.wire(
            &self.agent.bench.clone(),
            Self::agent_bench_event,
            window,
            cx,
        );
        self.wire(
            &self.agent.launcher.clone(),
            Self::agent_launcher_event,
            window,
            cx,
        );
        self.wire(
            &self.agent.sessions.clone(),
            Self::sessions_event,
            window,
            cx,
        );
        self.wire(
            &self.agent.sidebar.clone(),
            Self::agent_sidebar_event,
            window,
            cx,
        );
        self.wire(
            &self.agent.new_machine.clone(),
            Self::new_cloud_machine_event,
            window,
            cx,
        );
        cx.observe(&self.agent.sidebar, |s, _, cx| s.retire_removed_screen(cx))
            .detach();
        cx.observe(&self.sidebar, |s, _, cx| s.sync_computers(cx))
            .detach();
        self.ensure_server_status_feed(cx);
        let prefs = self.prefs.store.clone();
        cx.observe(&prefs, |s, _, cx| s.ensure_server_status_feed(cx))
            .detach();
        let local_server = crate::features::computers::local_server(cx);
        cx.observe(&local_server, |s, _, cx| s.ensure_server_status_feed(cx))
            .detach();
        crate::features::cloud::account::observe(window, cx, |s, _, cx| {
            s.ensure_server_status_feed(cx);
        })
        .detach();
    }

    /// Brings the live provisioning status sheet for the currently creating
    /// Cloud Machine to the foreground without switching workspaces.
    pub(in crate::app) fn show_creating_cloud_machine_status(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_popover(None, cx);
        self.agent
            .new_machine
            .update(cx, |m, cx| m.show_creating_status(window, cx));
        cx.notify();
    }

    /// Opens ADE View's own "New cloud machine" sheet (`ade-new-machine/v1.html`),
    /// completely separate from IDE View's `CreateProject` dialog.
    pub(in crate::app) fn open_new_cloud_machine(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !crate::features::flags::cloud_setup_visible(cx) {
            return;
        }
        self.set_popover(None, cx);
        let signed_in = matches!(
            super::super::user_account::state(cx),
            super::super::user_account::UserAccountState::SignedIn { .. }
        );
        let account_available = crate::features::flags::account_available(cx);
        if account_available && !signed_in {
            self.cloud.update(cx, |c, cx| {
                c.open_ade_sign_in(window_cloud::sign_in::Reason::NewCloud, window, cx)
            });
        } else if !crate::features::flags::cloud_enabled(&self.prefs.store, cx) {
            use crate::features::settings::Page;
            if !self.is_agent_view(cx) {
                self.open_settings(Page::Experimental, window, cx);
            } else if account_available {
                self.open_settings(Page::Account, window, cx);
            } else {
                self.show_error(
                    crate::localization::t("onboarding.error.cloudCreationUnavailable"),
                    cx,
                );
            }
        } else {
            self.agent
                .new_machine
                .update(cx, |m, cx| m.open(window, cx));
        }
        cx.notify();
    }

    pub(in crate::app) fn new_cloud_machine_event(
        &mut self,
        event: &agent_bench::NewCloudMachineEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use agent_bench::NewCloudMachineEvent;
        match event {
            NewCloudMachineEvent::ProjectLimit(org) => self.open_capacity_billing(
                crate::features::settings::BillingIntent::Projects(org.clone()),
                cx,
            ),
            NewCloudMachineEvent::SeatReview(org) => self.open_capacity_billing(
                crate::features::settings::BillingIntent::SeatReview(org.clone()),
                cx,
            ),
            NewCloudMachineEvent::BackgroundConnect(project_id) => {
                self.prewarm_cloud_machine(project_id.clone(), cx);
            }
            NewCloudMachineEvent::Connect { project_id } => {
                self.cloud.update(cx, |c, cx| c.close_screen(cx));
                if self.is_agent_view(cx) {
                    self.prewarm_cloud_machine(project_id.clone(), cx);
                } else {
                    self.wake_cloud_compute(project_id.clone(), WakeReason::NewChat, window, cx);
                }
            }
            NewCloudMachineEvent::Ready {
                project_id,
                switch_on_ready,
            } => {
                self.agent
                    .sidebar
                    .update(cx, |s, cx| s.flash_new_machine(project_id.clone(), cx));
                if *switch_on_ready {
                    self.agent
                        .launcher
                        .update(cx, |l, cx| l.begin_cloud_switch(project_id.clone(), cx));
                    self.sync_cloud_workspace_silently(project_id.clone(), None, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Sidebar, launcher and template actions share one transition. Validate
    /// the exact grant before switching panes or creating a fresh draft.
    fn enter_remote_path(
        &mut self,
        device: &str,
        folder: &str,
        new_chat: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use po_client::server_access::protocol::Capability;
        let need = if new_chat {
            Capability::Agent
        } else {
            Capability::Read
        };
        if !crate::features::flags::personal_computers_available(cx)
            || crate::features::computers::current(cx)
                .and_then(|c| {
                    let host = c.other_device(device)?;
                    c.reachable(host, cx).then_some(())?;
                    host.resolve_folder(Some(folder), need)
                })
                .is_none()
        {
            self.show_error(
                crate::localization::t("hosts.folder.denied").to_string(),
                cx,
            );
            return;
        }
        self.set_popover(None, cx);
        self.prepare_workspace_screen(&sessions::Machine::remote(device), cx);
        self.browse_workspace(
            super::super::active_context::WorkspaceTarget::Remote {
                device_id: device.to_owned(),
                folder_id: folder.to_owned(),
            },
            cx,
        );
        let generation = self.active_context(cx).generation();
        let sessions = self.agent.sessions.clone();
        if new_chat {
            sessions.update(cx, |s, cx| {
                s.new_session_on(sessions::Machine::remote(device), None, window, cx);
            });
        } else if sessions.read(cx).shown().is_none() {
            sessions.update(cx, |s, cx| {
                s.open_machine(sessions::Machine::remote(device), window, cx);
            });
        }
        // A newly activated card already owns file preparation via Activated.
        if self.active_context(cx).is_current(generation) {
            self.sync_remote_workspace_silently(
                device.to_owned(),
                Some(folder.to_owned()),
                window,
                cx,
            );
        }
        if !sessions.read(cx).chat_visible(cx) {
            self.frame.focus.focus(window, cx);
        }
        self.sync_remote_sessions(device.to_owned(), cx);
    }

    /// Best local folder to inspect when clicking `This Mac` in the left sidebar.
    fn inspect_local_root(&self, cx: &App) -> PathBuf {
        if self.sidebar.read(cx).own_place(cx).is_none()
            && self.hosted_project(cx).is_none()
            && let Some(root) = self.workspace_root(cx)
        {
            return root;
        }
        if let Some(root) = self
            .agent
            .sessions
            .read(cx)
            .last_local_root()
            .filter(|p| p.is_dir())
        {
            return root;
        }
        if let Some(recent) = self
            .prefs
            .store
            .read(cx)
            .state
            .recent_projects
            .iter()
            .find(|r| r.path.is_dir())
        {
            return recent.path.clone();
        }
        crate::platform::paths::home_dir()
    }

    pub(in crate::app) fn agent_sidebar_event(
        &mut self,
        event: &agent_sidebar::AgentSidebarEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use agent_sidebar::{AgentSidebarEvent, InspectComputerSurface};
        match event {
            AgentSidebarEvent::ToggleOverview => {
                return self.command(Command::ToggleOverview, window, cx);
            }
            AgentSidebarEvent::EnterComputer(machine) => self.enter_computer(machine, window, cx),
            AgentSidebarEvent::NewThread => {
                return self.command(Command::NewThread, window, cx);
            }
            AgentSidebarEvent::NewCloudMachine => {
                return self.open_new_cloud_machine(window, cx);
            }
            AgentSidebarEvent::ShowCreatingMachineStatus => {
                return self.show_creating_cloud_machine_status(window, cx);
            }
            AgentSidebarEvent::SelectRemoteMachine {
                device,
                authority,
                generation,
            } => {
                if self.active_context(cx).is_current(*generation)
                    && super::super::cloud_authority::account_key(cx).as_ref() == Some(authority)
                    && crate::features::flags::personal_computers_available(cx)
                    && crate::features::computers::current(cx)
                        .and_then(|c| c.other_device(device))
                        .is_some()
                {
                    self.show_remote_machine(device, window, cx);
                }
            }
            AgentSidebarEvent::OpenRemoteProject {
                device,
                folder,
                authority,
                generation,
            } => {
                if self.active_context(cx).is_current(*generation)
                    && super::super::cloud_authority::account_key(cx).as_ref() == Some(authority)
                {
                    self.enter_remote_path(device, folder, false, window, cx);
                }
            }
            AgentSidebarEvent::OpenSharedFolder {
                device,
                folder,
                authority,
            } => {
                let machine = sessions::Machine::remote(device);
                if super::super::cloud_authority::account_key(cx).as_ref() == Some(authority)
                    && self.sidebar.read(cx).place(cx).is_some_and(|(m, _)| m == machine)
                {
                    let folder = super::super::active_context::WorkspaceTarget::Remote {
                        device_id: device.clone(),
                        folder_id: folder.clone(),
                    };
                    self.keep_on_right(machine, Some(folder), None, window, cx);
                }
            }
            AgentSidebarEvent::InspectComputer { machine, surface } => {
                self.dismiss_overview(cx);
                if let sessions::Machine::Cloud(project_id) = machine
                    && self.cloud.read(cx).catalog.read(cx).is_creating(project_id)
                {
                    self.show_creating_cloud_machine_status(window, cx);
                    return;
                }
                self.set_popover(None, cx);
                let sessions = self.agent.sessions.clone();
                // Inspecting this computer does not select a new chat or workspace.
                if matches!(surface, InspectComputerSurface::Settings) {
                    if self.computers_shown(cx) {
                        let folder = self.folder_on(machine, cx);
                        self.keep_on_right(machine.clone(), folder, None, window, cx);
                        self.sidebar
                            .update(cx, |s, cx| s.open_switched_computer_settings(cx));
                        return;
                    }
                    if sessions.read(cx).active_machine() == *machine {
                        self.sidebar.update(cx, |s, cx| s.open_computer_settings(cx));
                        return;
                    }
                }
                self.prepare_workspace_screen(machine, cx);
                if !machine.is_remote()
                    && (sessions.read(cx).active_machine() != *machine
                        || sessions.read(cx).shown().is_none())
                {
                    sessions.update(cx, |s, cx| s.open_machine(machine.clone(), window, cx));
                }
                match machine {
                    sessions::Machine::Cloud(project_id) => {
                        self.sync_cloud_workspace_silently(project_id.clone(), None, window, cx);
                    }
                    sessions::Machine::Remote(device_id) => {
                        let Some(host) = crate::features::computers::current(cx)
                            .and_then(|catalog| catalog.other_device(device_id))
                        else {
                            return;
                        };
                        if matches!(surface, InspectComputerSurface::Settings) {
                            self.select_remote_machine(device_id, true, window, cx);
                            return;
                        }
                        let selected = sessions.read(cx).selected_remote_folder(device_id);
                        if let Some(folder) = host
                            .entry_project(selected.as_deref())
                            .map(|project| project.id.clone())
                        {
                            self.enter_remote_path(device_id, &folder, false, window, cx);
                        } else {
                            self.show_remote_machine(device_id, window, cx);
                        }
                        return;
                    }
                    sessions::Machine::Local => {
                        let local_root = sessions
                            .read(cx)
                            .last_local_root()
                            .unwrap_or_else(|| self.inspect_local_root(cx));
                        self.sync_local_workspace_silently(local_root, window, cx);
                    }
                }
                if *surface == InspectComputerSurface::Settings {
                    self.sidebar
                        .update(cx, |s, cx| s.open_switched_computer_settings(cx));
                }
            }
            AgentSidebarEvent::OpenCloudProject {
                project_id,
                new_chat,
            } => {
                if self.cloud.read(cx).catalog.read(cx).is_creating(project_id) {
                    self.show_creating_cloud_machine_status(window, cx);
                    return;
                }
                self.set_popover(None, cx);
                self.prepare_workspace_screen(&sessions::Machine::cloud(project_id), cx);
                let chat_ready = self.is_agent_view(cx)
                    && self
                        .agent
                        .launcher
                        .update(cx, |l, cx| l.ensure_cloud_chat_plane(project_id, cx));
                if chat_ready {
                    if *new_chat {
                        self.agent.sessions.update(cx, |s, cx| {
                            s.new_hosted_team_chat(Some(project_id), window, cx)
                        });
                    }
                    self.sync_cloud_workspace_silently(
                        project_id.clone(),
                        new_chat.then_some(WakeReason::NewChat),
                        window,
                        cx,
                    );
                    cx.notify();
                    return;
                }
                self.session.project.update(cx, |p, _| {
                    p.record.pending_new_hosted_chat = new_chat.then(|| project_id.clone());
                });
                self.sync_cloud_workspace_silently(
                    project_id.clone(),
                    new_chat.then_some(WakeReason::NewChat),
                    window,
                    cx,
                );
            }
            AgentSidebarEvent::SyncCloudSessions(project_id) => {
                self.sync_cloud_sessions(project_id.clone(), cx);
                return;
            }
            AgentSidebarEvent::SyncRemoteSessions(device_id) => {
                self.sync_remote_sessions(device_id.clone(), cx);
                return;
            }
            AgentSidebarEvent::DeleteCloudComputer { management, name } => {
                return self.confirm_delete_cloud_computer(
                    management.clone(),
                    name.clone(),
                    window,
                    cx,
                );
            }
            AgentSidebarEvent::RefreshCloudCatalog => {
                self.refresh_cloud_catalog(true, cx);
            }
            AgentSidebarEvent::SignIn => {
                self.set_popover(None, cx);
                self.cloud.update(cx, |c, cx| {
                    c.open_ade_sign_in(window_cloud::sign_in::Reason::Account, window, cx)
                });
            }
            AgentSidebarEvent::Members {
                organization,
                invite,
            } => {
                self.open_space_settings(organization.clone(), *invite, window, cx);
            }
            AgentSidebarEvent::ManagePlan(org) => self.show_settings(
                Some(crate::features::settings::Page::Plan),
                Some(org.clone()),
                false,
                window,
                cx,
            ),
            AgentSidebarEvent::CreateOrganization => {
                self.cloud
                    .update(cx, |c, cx| c.open_create_space(window, cx));
            }
            AgentSidebarEvent::OpenSettings(page) => {
                return self.open_settings(*page, window, cx);
            }
        }
        cx.notify();
    }
    fn open_credit_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !crate::features::cloud::account::has_account(cx) {
            self.cloud.update(cx, |c, cx| {
                c.open_ade_sign_in(window_cloud::sign_in::Reason::Model, window, cx)
            });
        } else if crate::features::flags::payments_enabled(&self.prefs.store, cx) {
            self.dialogs.read(cx).settings.clone().update(cx, |s, cx| {
                s.open_billing(crate::features::settings::BillingIntent::Credit, None, cx)
            });
        } else {
            self.open_settings(crate::features::settings::Page::Account, window, cx);
        }
    }
    /// Events emitted directly by the first-class `AgentBench` kernel.
    pub(in crate::app) fn agent_bench_event(
        &mut self,
        event: &crate::features::agent_bench::AgentBenchEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::features::agent_bench::AgentBenchEvent;
        use crate::features::settings::Page;
        match event {
            AgentBenchEvent::OpenModelConnections => {
                self.open_settings(Page::ModelConnections, window, cx)
            }
            AgentBenchEvent::OpenAccount => self.open_credit_sheet(window, cx),
            AgentBenchEvent::ShowComputer => self.look_at_chat_computer(window, cx),
            AgentBenchEvent::OpenAgentFile { .. } | AgentBenchEvent::OpenAgentUrl(_)
                if self.agent.overview.open() && !self.agent.overview.showing_chat() => {}
            AgentBenchEvent::OpenAgentFile { root, path } => {
                let clean = crate::features::chat_session::strip_file_line_anchor(path);
                if self.is_agent_view(cx) {
                    let active = self.active_context(cx);
                    if &sessions::Machine::from_tab_root(root) != active.machine()
                        || !self.agent.sessions.read(cx).chat_visible(cx)
                    {
                        return;
                    }
                    // The launcher can still point at home while a local project
                    // is open. Accept the visible project or the focused tab.
                    if active.machine().is_local()
                        && self.agent.bench.read(cx).root() != Some(root)
                        && !active.matches_local(root)
                        && !active.matches_local(
                            &crate::platform::paths::canonical_user_path_or_self(root),
                        )
                    {
                        return;
                    }
                }
                if self.computers_shown(cx) {
                    self.open_linked_file(root, clean, window, cx);
                    cx.notify();
                    return;
                }
                if let Some((device, folder)) = sessions::Machine::remote_target_from_tab_root(root)
                {
                    let explorer = self.explorer.session.read(cx);
                    if self.active_context(cx).matches_remote(device, folder)
                        && explorer
                            .workspace()
                            .is_some_and(|w| w.matches_remote(device, folder))
                        && let Some(path) =
                            resolve_cloud_agent_file_relative(&clean, &explorer.tree().rows)
                    {
                        self.session
                            .docs
                            .update(cx, |d, _| d.begin(Intent::OpenFile(path)));
                        self.sidebar.update(cx, |s, cx| s.open_preview(cx));
                        self.receive(window, cx);
                    }
                    return;
                }
                if let Some(project_id) =
                    po_client::application::computers::ConnectionTarget::cloud_project_from_tab_root(
                        root,
                    )
                {
                    let rows = &self.explorer.session.read(cx).tree().rows;
                    if let Some(rel_path) = resolve_cloud_agent_file_relative(&clean, rows) {
                        self.cloud.update(cx, |c, cx| c.close_screen(cx));
                        let is_ready = |s: &Self, cx: &App| {
                            s.hosted_project(cx).as_deref() == Some(project_id)
                                && s.files(cx).workspace.is_some()
                                && s.files(cx).cloud_opening().is_none()
                        };
                        if !is_ready(self, cx) {
                            self.sync_cloud_workspace_silently(
                                project_id.to_owned(),
                                ComputeSurface::Preview.wake_reason(),
                                window,
                                cx,
                            );
                        }
                        if is_ready(self, cx) {
                            self.session
                                .docs
                                .update(cx, |d, _| d.begin(Intent::OpenFile(rel_path)));
                        } else {
                            self.session
                                .project
                                .update(cx, |p, _| p.record.open_first = Some(rel_path));
                        }
                        if self.is_agent_view(cx) {
                            self.sidebar.update(cx, |s, cx| s.open_preview(cx));
                        }
                        self.receive(window, cx);
                    }
                } else {
                    let expanded = if let Some(rest) = clean.strip_prefix("~/") {
                        crate::platform::paths::home_dir()
                            .join(rest)
                            .to_string_lossy()
                            .into_owned()
                    } else {
                        clean
                    };
                    if let Some(rel_path) = resolve_local_agent_file_relative(root, &expanded) {
                        self.cloud.update(cx, |c, cx| c.close_screen(cx));
                        let is_ready = |s: &Self, cx: &App| {
                            s.workspace_root(cx).as_deref() == Some(root.as_path())
                                && s.files(cx).workspace.is_some()
                        };
                        if !is_ready(self, cx) {
                            self.sync_local_workspace_silently(root.clone(), window, cx);
                        }
                        if is_ready(self, cx) {
                            self.session
                                .docs
                                .update(cx, |d, _| d.begin(Intent::OpenFile(rel_path)));
                        } else {
                            self.session
                                .project
                                .update(cx, |p, _| p.record.open_first = Some(rel_path));
                        }
                        if self.is_agent_view(cx) {
                            self.sidebar.update(cx, |s, cx| s.open_preview(cx));
                        }
                        self.receive(window, cx);
                    } else {
                        let candidate = std::path::PathBuf::from(&expanded);
                        if candidate.is_absolute() && candidate.is_file() {
                            let _ = crate::app::windows::open_file(candidate, cx);
                        }
                    }
                }
                cx.notify();
            }
            AgentBenchEvent::OpenAgentUrl(url) => {
                if self.is_agent_view(cx) {
                    self.cloud.update(cx, |c, cx| c.close_screen(cx));
                    self.sidebar.update(cx, |s, cx| s.open_url(url.clone(), cx));
                } else {
                    cx.open_url(url);
                }
                cx.notify();
            }
            AgentBenchEvent::ClosedLastTab => {
                if self.agent.overview.open() && !self.agent.sessions.read(cx).has_pending_card() {
                    self.close_overview_chat(window, cx);
                } else if self.is_agent_view(cx) {
                    // Never spawn a ghost blank composer while a clicked
                    // historical Cloud Card is awaiting its Machine connection.
                    if !self.agent.sessions.read(cx).has_pending_card() {
                        self.agent.bench.update(cx, |b, cx| b.ensure_open_tab(cx));
                    }
                } else {
                    self.sidebar.update(cx, |s, cx| s.collapse(cx));
                    self.frame.focus.focus(window, cx);
                }
                cx.notify();
            }
            AgentBenchEvent::ActiveProjectChanged(root) => {
                // Only the focused tab can retarget a launcher. Remote roots are
                // opaque tab identities, never paths on the viewing computer.
                if self.agent.bench.read(cx).root() != Some(root)
                    || sessions::Machine::remote_target_from_tab_root(root).is_some()
                    || matches!(
                        self.active_context(cx).machine(),
                        sessions::Machine::Remote(_)
                    )
                {
                    return;
                }
                if self.is_agent_view(cx) && !self.agent.sessions.read(cx).has_pending_card() {
                    if let Some(project_id) =
                        po_client::application::computers::ConnectionTarget::cloud_project_from_tab_root(
                            root,
                        )
                    {
                        self.sync_cloud_workspace_silently(project_id.to_owned(), None, window, cx);
                    } else if *root != crate::platform::paths::home_dir()
                        || self.hosted_project(cx).is_some()
                        || self.files(cx).cloud_opening().is_some()
                        || self.session.project.read(cx).awaiting_session.is_some()
                    {
                        self.sync_local_workspace_silently(root.clone(), window, cx);
                    }
                }
                cx.notify();
            }
            // Sessions routes private follow-ups using the source's own computer.
            AgentBenchEvent::PrivateCloudChat { .. } => {}
            AgentBenchEvent::ForkCloudTask {
                title, owner_name, ..
            } => {
                if !self.is_agent_view(cx) {
                    let seed = match owner_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                    {
                        Some(name) => crate::localization::tf(
                            "cloud.agent.task.forkSeed",
                            &[
                                ("name", crate::localization::Arg::Text(name.to_owned())),
                                ("title", crate::localization::Arg::Text(title.clone())),
                            ],
                        ),
                        None => crate::localization::tf(
                            "cloud.agent.task.forkSeedAnon",
                            &[("title", crate::localization::Arg::Text(title.clone()))],
                        ),
                    };
                    self.agent
                        .launcher
                        .update(cx, |l, cx| l.fork_cloud_task_isolated(seed, window, cx));
                }
            }
            AgentBenchEvent::CloudComputeIntent { root, submit } => {
                if self.is_agent_view(cx) && self.agent.bench.read(cx).root() != Some(root) {
                    return;
                }
                if let Some(project_id) =
                    po_client::application::computers::ConnectionTarget::cloud_project_from_tab_root(
                        root,
                    )
                {
                    let reason = if *submit {
                        WakeReason::Submit
                    } else {
                        WakeReason::TypingIntent
                    };
                    self.wake_cloud_compute(project_id.to_owned(), reason, window, cx);
                }
            }
            // The Agent sidebar (`Sessions`) arranges panes and cards.
            AgentBenchEvent::PaneDropped { .. }
            | AgentBenchEvent::CardDropped { .. }
            | AgentBenchEvent::NewTerminalBeside(_)
            | AgentBenchEvent::Split { .. }
            | AgentBenchEvent::Close(_)
            | AgentBenchEvent::ChatSubmitted(_)
            | AgentBenchEvent::GlobalTabClosed(_)
            | AgentBenchEvent::GlobalPanesResized => {}
        }
    }
    /// Events emitted directly by the first-class `AgentBenchLauncher`.
    pub(in crate::app) fn agent_launcher_event(
        &mut self,
        event: &super::super::agent_bench::LauncherEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::super::agent_bench::LauncherEvent;
        match event {
            LauncherEvent::CloudPublished => {
                if self.hosted_project(cx).is_none() {
                    return;
                }
                self.explorer
                    .session
                    .update(cx, |e, cx| e.refresh_published(cx));
                self.session.docs.update(cx, |d, _| d.observe_publication());
                self.context
                    .cloud_history
                    .update(cx, |h, cx| h.refresh_published(cx));
                self.receive(window, cx);
                cx.notify();
            }
            LauncherEvent::SelectRemotePath {
                device,
                folder,
                authority,
                generation,
            } => {
                if !self.active_context(cx).is_current(*generation)
                    || super::super::cloud_authority::account_key(cx).as_ref() != Some(authority)
                {
                    return;
                }
                self.enter_remote_path(device, folder, true, window, cx);
            }
            LauncherEvent::OpenCloudProject { project_id } => {
                if self.cloud.read(cx).catalog.read(cx).is_creating(project_id) {
                    self.show_creating_cloud_machine_status(window, cx);
                    return;
                }
                self.set_popover(None, cx);
                self.prepare_workspace_screen(&sessions::Machine::cloud(project_id), cx);
                self.wake_cloud_compute(project_id.clone(), WakeReason::NewChat, window, cx);
                cx.notify();
            }
            LauncherEvent::WakeCloudCompute { project_id, submit } => {
                if self.is_agent_view(cx) && !self.active_context(cx).matches_cloud(project_id) {
                    return;
                }
                let reason = if *submit {
                    WakeReason::Submit
                } else {
                    WakeReason::NewChat
                };
                self.wake_cloud_compute(project_id.clone(), reason, window, cx);
                cx.notify();
            }
            LauncherEvent::SelectLocalFolder { root } => {
                self.set_popover(None, cx);
                self.cloud.update(cx, |c, cx| c.close_screen(cx));
                let root = root.clone();
                self.agent.launcher.update(cx, |l, cx| {
                    l.switch_to_local_folder(root.clone(), window, cx);
                });
                self.sync_local_workspace_silently(root, window, cx);
                cx.notify();
            }
            LauncherEvent::SetupCloudComputer | LauncherEvent::AddCloudFolder => {
                self.open_new_cloud_machine(window, cx);
            }
            LauncherEvent::ShowCreatingMachineStatus => {
                self.show_creating_cloud_machine_status(window, cx);
            }
            LauncherEvent::OpenSpaceLivery { space_id } => {
                self.open_space_livery_settings(space_id.clone(), window, cx)
            }
        }
    }
    /// What the right column's outer shells ask of the window.
    pub(in crate::app) fn sidebar_event(
        &mut self,
        event: &right_sidebar::SidebarEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use right_sidebar::SidebarEvent;
        match event {
            SidebarEvent::AddPhone => self.add_iphone(window, cx),
            SidebarEvent::OpenFile(path) => {
                let path = path.clone();
                self.cloud.update(cx, |c, cx| c.close_screen(cx));
                self.session
                    .docs
                    .update(cx, |d, _| d.begin(Intent::OpenFile(path)));
                if self.is_agent_view(cx) {
                    self.sidebar.update(cx, |s, cx| s.open_preview(cx));
                }
            }
            SidebarEvent::ChooseRemoteFolder { device, at } => {
                let kept = self.sidebar.read(cx).own_place(cx).is_some();
                if let Some((machine, folder)) = self.sidebar.read(cx).place(cx)
                    && machine == sessions::Machine::remote(device)
                {
                    self.agent.sidebar.update(cx, |s, cx| {
                        if kept {
                            let open = folder
                                .as_ref()
                                .and_then(|f| Some(f.remote_target()?.1.to_owned()));
                            s.show_shared_folders(device, open, *at, cx);
                        } else {
                            s.show_remote_projects(device, *at, cx);
                        }
                    });
                }
            }
            SidebarEvent::ConnectChatApp { project } => {
                if self.folder_project(cx).as_deref() != Some(project.as_str()) {
                    return;
                }
                let Some(entry) = self
                    .cloud
                    .read(cx)
                    .catalog
                    .read(cx)
                    .visible_projects(cx)
                    .into_iter()
                    .find(|entry| entry.id == *project)
                else {
                    return;
                };
                self.cloud.update(cx, |c, cx| {
                    c.open_agents_add_for_project(entry.id, entry.name, None, window, cx)
                });
            }
            SidebarEvent::OpenSettings(crate::features::settings::Page::Plan) => {
                return self.open_screen_billing(window, cx);
            }
            SidebarEvent::OpenSettings(page) => return self.open_settings(*page, window, cx),
            SidebarEvent::FocusChatScreen => self.focus_overview_active_computer(window, cx),
            SidebarEvent::Closed => self.frame.focus.focus(window, cx),
            SidebarEvent::GitFailure => return self.git_failure(cx),
            SidebarEvent::DeleteCloudComputer { management, name } => {
                return self.confirm_delete_cloud_computer(
                    management.clone(),
                    name.clone(),
                    window,
                    cx,
                );
            }
            SidebarEvent::ComputeSurfaceOpened => {
                if self.is_agent_view(cx)
                    && self.sidebar.read(cx).needs_cloud_compute(cx)
                    && let Some(project_id) = self.folder_project(cx)
                {
                    let wake = WakeReason::ComputeSurfaceVisible;
                    if self.sidebar.read(cx).own_place(cx).is_some() {
                        self.bind_folder(
                            super::super::active_context::WorkspaceTarget::Cloud(project_id),
                            Some(wake),
                            window,
                            cx,
                        );
                    } else {
                        self.wake_cloud_compute(project_id, wake, window, cx);
                    }
                }
            }
            SidebarEvent::OpenComputerFiles { machine, show } => {
                self.open_computer_files(machine, *show, window, cx);
            }
            SidebarEvent::FollowChat => self.follow_chat(window, cx),
        }
        self.receive(window, cx);
        cx.notify();
    }
    /// Opens the shared permanent-delete confirmation dialog for a Cloud Computer.
    pub(in crate::app) fn confirm_delete_cloud_computer(
        &mut self,
        management: crate::features::cloud::Management,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .agent
            .sessions
            .read(cx)
            .machine_visible(&sessions::Machine::cloud(management.project()))
        {
            return;
        }
        self.set_popover(None, cx);
        let actions = self.chrome.read(cx).project_actions.clone();
        actions.update(cx, |a, cx| {
            a.ask_confirm_cloud_computer(management, name, window, cx)
        });
        cx.notify();
    }
    /// A project's menu acted: who can open it, or a folder's new name,
    /// which names the window that shows it.
    pub(in crate::app) fn project_actions_event(
        &mut self,
        event: &super::super::project_actions::ActionsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::super::project_actions::ActionsEvent;
        if let ActionsEvent::Audience(action) = event {
            self.home_audience_action(action.clone(), window, cx);
        }
        if let ActionsEvent::Renamed { path, name } = event
            && self.workspace_root(cx).as_deref() == Some(path.as_path())
        {
            let name = name.clone();
            self.session.project.update(cx, |p, _| p.record.name = name);
            self.sync_session_view(cx);
            self.sync_window_title(window, cx);
        }
        if let ActionsEvent::CloudDeleted { project } = event {
            let project = project.clone();
            let machine = sessions::Machine::cloud(&project);
            let own = self.sidebar.read(cx).own_place(cx).map(|(m, _)| m.clone());
            let was_active = self
                .agent
                .launcher
                .read(cx)
                .effective_cloud_project()
                .as_deref()
                == Some(project.as_str())
                || match &own {
                    // What the right side shows is not the chat's to follow.
                    Some(_) => self.active_context(cx).matches_cloud(&project),
                    None => {
                        self.shows_cloud_project(&project, cx)
                            || self.sidebar.read(cx).hosted_project(cx) == Some(project.as_str())
                    }
                };
            self.session
                .docs
                .update(cx, |d, _| d.evict_cloud_project(&project));
            self.agent
                .sessions
                .update(cx, |s, cx| s.remove_cloud_machine(&project, cx));
            self.agent
                .launcher
                .update(cx, |l, cx| l.forget_cloud_machine(&project, cx));
            if own.as_ref() == Some(&machine) {
                self.sidebar
                    .update(cx, |s, cx| s.forget_computer(&machine, cx));
            }
            if was_active {
                self.cloud.update(cx, |c, cx| c.close_screen(cx));
                if self.is_agent_view(cx) {
                    let root = self.inspect_local_root(cx);
                    self.agent.launcher.update(cx, |l, cx| {
                        l.switch_to_local_folder(root.clone(), window, cx);
                    });
                    self.sync_local_workspace_silently(root, window, cx);
                } else if !self.home_visible(cx) {
                    self.command(Command::Home, window, cx);
                }
            }
        }
        cx.notify();
    }
    /// A project window showing the Homepage.
    pub fn on_home(&self, cx: &App) -> bool {
        self.file.is_none() && self.home_visible(cx)
    }
    /// Whether this project window shows `project` or is opening it.
    pub fn shows_cloud_project(&self, project: &str, cx: &App) -> bool {
        let lifecycle = self.session.project.read(cx);
        self.file.is_none()
            && (lifecycle.hosted(cx).as_deref() == Some(project)
                || (lifecycle.files(cx).cloud_opening().is_some()
                    && lifecycle.record.cloud.as_deref() == Some(project))
                || (self.is_agent_view(cx)
                    && self
                        .agent
                        .launcher
                        .read(cx)
                        .effective_cloud_project()
                        .as_deref()
                        == Some(project)))
    }
    /// The app's link to a Cloud project (and one of its hosted Agent
    /// conversations): in ADE View, switches to that Cloud Machine via
    /// [`Self::open_cloud_entry`] and opens the linked session's Card; in IDE
    /// View, opens the project as the Homepage does, then shows the
    /// conversation in the right sidebar. A project that cannot be opened (not
    /// signed in, no access) says so as any opening does and shows no
    /// conversation.
    pub fn open_cloud_link(
        &mut self,
        project: String,
        session: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::features::cloud::account::broker_and_binding(cx).is_some()
            && !self
                .agent
                .sessions
                .read(cx)
                .machine_visible(&sessions::Machine::cloud(&project))
        {
            use po_client::cloud_access::opening::{Failure, Recovery};
            let failure = Failure::new("project-access-denied", Recovery::None);
            self.cloud
                .update(cx, |c, cx| c.show_recovery(project, failure, cx));
            return;
        }
        self.set_popover(None, cx);
        if self.is_agent_view(cx)
            && !self.file_mode()
            && crate::features::cloud::account::broker_and_binding(cx).is_some()
        {
            self.open_cloud_entry(project.clone(), window, cx);
            if let Some(session_id) = session {
                self.agent.sessions.update(cx, |s, cx| {
                    s.open_cloud_session(&project, &session_id, window, cx);
                });
                self.sync_session_view(cx);
            }
            cx.notify();
            return;
        }
        let shown = self.hosted_project(cx).as_deref() == Some(project.as_str());
        let entered =
            self.agent.launcher.read(cx).hosted_project().as_deref() == Some(project.as_str());
        if shown && entered {
            if let Some(session) = session {
                self.sidebar
                    .update(cx, |s, cx| s.reveal_agent_in_files_view(cx));
                self.agent.open_hosted_session(session, window, cx);
            }
            return;
        }
        self.session.project.update(cx, |p, _| {
            p.record.pending_agent_session = session.map(|s| (project.clone(), s));
        });
        // A Project that is in but whose Agent is not entered yet shows its
        // conversation as it enters; it is not opened again.
        if !shown {
            self.open_cloud(project, cx);
        }
    }
    /// Unified Cloud Machine entry for Homepage, Header place menu, Audience
    /// actions, and Cloud popovers:
    /// - In **IDE View** (`WorkspaceView::Files`) or before sign-in, opens the
    ///   Cloud workspace directly via [`Self::open_cloud`].
    /// - In **ADE View** (`WorkspaceView::Agent`) when signed in,
    ///   attaches the Chat Control Plane and
    ///   opens that machine's latest saved card (0 `/workbench` wake while
    ///   right drawer is closed) or a blank Cloud composer (`NewChat` pre-warm).
    pub(in crate::app) fn open_cloud_entry(
        &mut self,
        project: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .agent
            .sessions
            .read(cx)
            .machine_visible(&sessions::Machine::cloud(&project))
        {
            return;
        }
        if !self.is_agent_view(cx)
            || self.file_mode()
            || crate::features::cloud::account::broker_and_binding(cx).is_none()
        {
            return self.open_cloud(project, cx);
        }
        self.set_popover(None, cx);
        self.prepare_workspace_screen(&sessions::Machine::cloud(&project), cx);
        self.session.project.update(cx, |p, cx| {
            p.home = false;
            p.record.restoring_open = false;
            cx.notify();
        });
        self.agent.launcher.update(cx, |l, cx| {
            l.ensure_cloud_chat_plane(&project, cx);
        });
        self.agent.sessions.update(cx, |s, cx| {
            s.open_cloud_machine_from_entry(&project, window, cx);
        });
        self.sync_session_view(cx);
        cx.notify();
    }
    pub(in crate::app) fn sync_cloud_attempts(&mut self, cx: &mut App) {
        let files = self.files(cx);
        if files.cloud_attempts().eq(self
            .session
            .cloud_attempts
            .iter()
            .map(|(id, n)| (id.as_str(), *n)))
        {
            return;
        }
        self.session.cloud_attempts = files.cloud_attempts()
            .map(|(id, attempt)| (id.to_owned(), attempt)).collect();
        self.agent.launcher.update(cx, |l, cx| l.sync_cloud_attempts(&self.session.cloud_attempts, cx));
    }

    pub(in crate::app) fn open_cloud(&mut self, project: String, cx: &mut Context<Self>) {
        if let Err(error) = self
            .session
            .project
            .update(cx, |p, cx| p.open_cloud(project.clone(), cx))
        {
            self.session.project.update(cx, |p, _| {
                p.record.pending_agent_session = None;
                p.record.pending_new_hosted_chat = None;
            });
            self.agent
                .launcher
                .update(cx, |l, cx| l.clear_pending_cloud(cx));
            self.show_error(error, cx);
        } else if !self.session.project.read(cx).record.restoring_open {
            self.mark_cloud_action(&project, cx);
        }
        self.sync_cloud_attempts(cx);
        cx.notify();
    }
    pub(in crate::app) fn open_cloud_silently(&mut self, project: String, cx: &mut Context<Self>) {
        let chat = self.active_context(cx).matches_cloud(&project);
        if let Err(error) = self
            .session
            .project
            .update(cx, |p, cx| p.open_cloud_silently(project, cx))
        {
            self.session.project.update(cx, |p, _| {
                p.record.pending_agent_session = None;
                p.record.pending_new_hosted_chat = None;
            });
            if chat {
                self.agent
                    .launcher
                    .update(cx, |l, cx| l.clear_pending_cloud(cx));
            }
            self.show_error(error, cx);
        }
        self.sync_cloud_attempts(cx);
        cx.notify();
    }
    /// A machine without a usable path owns all three panes, but no
    /// workspace. Cancel pending file opens without destroying warm chats.
    fn show_remote_machine(&mut self, device: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.select_remote_machine(device, false, window, cx);
    }

    fn select_remote_machine(
        &mut self,
        device: &str,
        settings: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_popover(None, cx);
        self.prepare_workspace_screen(&sessions::Machine::remote(device), cx);
        self.agent
            .sessions
            .update(cx, |s, cx| s.browse_remote_machine(device, cx));
        if self.sidebar.read(cx).own_place(cx).is_some() {
            self.frame.focus.focus(window, cx);
            cx.notify();
            return;
        }
        self.session.project.update(cx, |p, cx| {
            p.cancel_workspace_opening(cx);
            p.revoke_authority(None, cx);
        });
        self.explorer
            .session
            .update(cx, |e, cx| e.clear_workspace(cx));
        self.sidebar.update(cx, |s, cx| {
            s.begin_context_switch(None, cx);
            if settings {
                s.open_switched_computer_settings(cx)
            }
        });
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    /// A pending machine selection can finish at its signed home. Never
    /// substitute a sibling for an earlier selection that was revoked.
    pub(in crate::app) fn guard_device_binding(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.guard_kept_folder(window, cx);
        let sessions::Machine::Remote(device_id) = self.active_context(cx).machine().clone() else {
            return;
        };
        let catalog = crate::features::computers::current(cx);
        let Some((catalog, device)) = catalog.and_then(|c| Some((c, c.other_device(&device_id)?)))
        else {
            // A failed refresh keeps all previous rows. Once a loaded catalog
            // no longer has this peer, an earlier network error cannot keep
            // the window bound to it.
            if catalog.is_some()
                || crate::features::computers::read(cx).is_some_and(|c| c.reauth)
                || !crate::features::flags::personal_computers_available(cx)
            {
                self.show_remote_machine(&device_id, window, cx);
                let root = self
                    .agent
                    .sessions
                    .read(cx)
                    .last_local_root()
                    .unwrap_or_else(crate::platform::paths::home_dir);
                self.browse_workspace(
                    super::super::active_context::WorkspaceTarget::Local(root.clone()),
                    cx,
                );
                self.sync_local_workspace_silently(root, window, cx);
            }
            return;
        };
        let Some((_, folder_id)) = self
            .active_context(cx)
            .workspace()
            .and_then(|ws| ws.remote_target())
        else {
            // A tile opened before its Server finished signing in can now
            // enter home. Never substitute it for a revoked/remembered Path.
            let selected = self
                .agent
                .sessions
                .read(cx)
                .selected_remote_folder(&device_id);
            if catalog.reachable(device, cx)
                && let Some(home) = device
                    .entry_project(selected.as_deref())
                    .filter(|p| p.is_home)
            {
                let folder = home.id.clone();
                self.enter_remote_path(&device_id, &folder, false, window, cx);
                return;
            }
            cx.notify();
            return;
        };
        if !catalog.reachable(device, cx)
            || catalog
                .remote_folder_for(&device_id, Some(folder_id))
                .is_none()
        {
            self.show_remote_machine(&device_id, window, cx);
            return;
        }
        if self.active_context(cx).card().is_some()
            && catalog
                .remote_agent_for(&device_id, Some(folder_id))
                .is_none()
        {
            self.agent
                .sessions
                .update(cx, |s, cx| s.detach_remote_chat(cx));
            if self.is_agent_view(cx) {
                self.frame.focus.focus(window, cx);
            }
            cx.notify();
        }
    }
    /// The Cloud account changed: its catalog, authority, other computers'
    /// folders and a Cloud project waiting for the session follow it.
    pub(in crate::app) fn account_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_cloud_catalog(false, cx);
        self.guard_cloud_authority(window, cx);
        self.sidebar.update(cx, |s, cx| s.reconcile_phone(cx));
        if self
            .agent
            .overview
            .sync_authority(cloud_authority::account_key(cx))
        {
            let home = self.agent.overview.open();
            self.cloud
                .read(cx)
                .screen
                .clone()
                .update(cx, |s, cx| s.forget_home_account(cx));
            if home {
                self.sync_home_visibility(cx);
            }
        }
        if self.agent.sessions.update(cx, |s, cx| s.sync_authority(cx)) {
            self.agent.live.clear_toggles();
            self.explorer
                .session
                .update(cx, |e, cx| e.clear_external(cx));
        }
        self.restore_device(window, cx);
        self.settle_cloud_open(cx);
        self.session.docs.read(cx).wake().notify();
        cx.notify();
    }
    /// A Cloud project chosen while the session was restoring, once the
    /// session is known: it opens, or says that nobody is signed in.
    pub(in crate::app) fn settle_cloud_open(&mut self, cx: &mut Context<Self>) {
        let settled = self
            .session
            .project
            .update(cx, |p, cx| p.session_settled(cx));
        if let Some(Err(error)) = settled {
            self.session.project.update(cx, |p, _| {
                p.record.pending_agent_session = None;
                p.record.pending_new_hosted_chat = None;
            });
            self.agent
                .launcher
                .update(cx, |l, cx| l.clear_pending_cloud(cx));
            self.show_error(error, cx);
        }
    }
    /// `useHostFolderRestore`, when its account and access side are known.
    pub(in crate::app) fn restore_device(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .session
            .project
            .update(cx, |p, cx| p.restore_device(cx))
        {
            self.receive(window, cx);
            cx.notify();
        }
    }
    /// Another of my computers' folder, in this window.
    pub(in crate::app) fn open_device(
        &mut self,
        device_id: &str,
        folder_id: &str,
        cx: &mut Context<Self>,
    ) {
        let target = super::super::active_context::WorkspaceTarget::Remote {
            device_id: device_id.to_owned(),
            folder_id: folder_id.to_owned(),
        };
        match self
            .session
            .project
            .update(cx, |p, cx| p.open_device(device_id, folder_id, cx))
        {
            Ok(()) => {
                self.browse_workspace(target, cx);
            }
            Err(error) => self.show_error(error, cx),
        }
        // What the folder allows can change on its computer at any time.
        crate::features::computers::global(cx).update(cx, |h, cx| h.ensure(true, true, true, cx));
        cx.notify();
    }
    /// Switch to a remembered project (`onSelectProject`).
    pub(in crate::app) fn open_project(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_popover(None, cx);
        self.session
            .project
            .update(cx, |p, cx| p.open_project(path, cx));
        self.receive(window, cx);
        cx.notify();
    }
    /// `resumeWorkspace`: a hosted Project opens again explicitly (its
    /// retained documents rebind to the new lease); a local folder
    /// subscribes again. Both reread what the Explorer has loaded.
    pub(in crate::app) fn retry_workspace_surface(&mut self, cx: &mut Context<Self>) {
        match self.hosted_project(cx) {
            Some(project) => {
                self.session
                    .docs
                    .update(cx, |d, _| d.evict_cloud_project(&project));
                self.open_cloud(project, cx);
            }
            None => self.explorer.session.update(cx, |e, cx| e.resubscribe(cx)),
        }
        cx.notify();
    }
    /// `useHomepageCloudProjects`: load or revalidate the account catalog.
    pub(in crate::app) fn refresh_cloud_catalog(&mut self, retry: bool, cx: &mut Context<Self>) {
        self.cloud.update(cx, |c, cx| c.refresh_computers(retry, cx));
    }
}

/// What the runtime, the Explorer, the panes and the window ask of it.
impl Shell {
    /// `GitOperationErrorDialog` follows the Changes failure: shown while
    /// one is open, closed once it is dismissed or replaced by a new run.
    fn git_failure(&mut self, cx: &mut Context<Self>) {
        let source_control = self.context.source_control.clone();
        let open = source_control.read(cx).has_failure();
        self.dialogs.update(cx, |d, cx| {
            if !open {
                d.close(DialogKey::GitFailure, cx);
                return;
            }
            let dismissed = source_control.downgrade();
            let source_control = source_control.downgrade();
            d.open_owned(
                DialogKey::GitFailure,
                move |_, _, cx| {
                    source_control
                        .update(cx, |s, cx| s.failure_dialog(cx))
                        .unwrap_or_else(|_| Empty.into_any_element())
                },
                move |_, cx| {
                    let _ = dismissed.update(cx, |s, cx| s.dismiss_failure(cx));
                },
                cx,
            );
        });
        cx.notify();
    }
    /// The workers' news: the window pumps the runtime, and draws again
    /// when what it shows changed.
    pub(in crate::app) fn woke(
        &mut self,
        _: &session::Woke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = |s: &Shell, cx: &App| {
            let files = s.files(cx);
            (
                files.presentation_key(),
                files.generation,
                s.session.project.read(cx).record.name.clone(),
            )
        };
        let before = shown(self, cx);
        self.receive(window, cx);
        let created_copy = self
            .session
            .docs
            .update(cx, |d, _| d.take_conflict_copy_created());
        if created_copy.is_some() {
            self.explorer
                .session
                .update(cx, |e, cx| e.refresh_published(cx));
            cx.notify();
        } else if shown(self, cx) != before {
            cx.notify();
        }
    }
    /// The folder picker's answer, and the workspace notice's Retry.
    pub(in crate::app) fn project_event(
        &mut self,
        event: &project::ProjectEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            project::ProjectEvent::Error(error) => self.show_error(error.clone(), cx),
            project::ProjectEvent::Retry => self.retry_workspace_surface(cx),
            project::ProjectEvent::ReviewHours(id) => {
                if self.session.project.read(cx).hours_target_current(id, cx)
                    && (!self.is_agent_view(cx) || self.active_context(cx).matches_cloud(id))
                {
                    self.open_capacity_billing(
                        crate::features::settings::BillingIntent::Hours(id.clone()),
                        cx,
                    );
                }
            }
            project::ProjectEvent::Picked => {}
        }
        self.receive(window, cx);
        cx.notify();
    }
    /// Window context read by the empty-project start view.
    pub(in crate::app) fn start_context(&self, cx: &App) -> editor_start::StartContext {
        // Dev captures stand a fixture Cloud project on a folder.
        let hosted = self.hosted_project(cx).is_some() || self.cloud.read(cx).capture_hosted();
        let loading =
            self.opening(cx) || self.session.project.read(cx).picking || self.files(cx).folder_busy;
        let local_agents = if hosted {
            Vec::new()
        } else {
            self.agent
                .launcher
                .read(cx)
                .visible_installations()
                .into_iter()
                .filter(|inst| !inst.bundled() && inst.chat)
                .map(|inst| editor_start::StartAgent {
                    runtime_id: crate::features::local_agents::agent_chat_runtime_id(&inst),
                    icon_key: inst.runtime.icon_key(),
                    label: inst.label,
                })
                .collect()
        };
        // Nobody in yet, and this person may bring someone in: where an
        // Agent can come in from. Once an Agent or a chat is in, the
        // project's own start list.
        let cloud = self.cloud.read(cx);
        let (agents, chats) = (cloud.agents.read(cx), cloud.chats.read(cx));
        let nobody = agents.agents.is_empty() && chats.active().next().is_none();
        let handoff = (hosted && agents.manageable && nobody).then(|| {
            let (agents, yours) = super::super::cloud_agents_ui::your_agents(cx);
            editor_start::StartHandoff {
                agents,
                yours,
                platforms: if chats.available() && chats.can_manage {
                    chats.platforms.clone()
                } else {
                    Vec::new()
                },
            }
        });
        editor_start::StartContext {
            hosted,
            loading,
            local_agents,
            handoff,
        }
    }
    /// Observes local Agent discovery, the Cloud Agents and chats, so the
    /// start view stays live.
    pub(in crate::app) fn wire_editor_start(&self, cx: &mut Context<Self>) {
        let launcher = self.agent.launcher.clone();
        cx.observe(&launcher, |s, _, cx| s.sync_editor_start(cx))
            .detach();
        let cloud_agents = self.cloud.read(cx).agents.clone();
        cx.observe(&cloud_agents, |s, _, cx| s.sync_editor_start(cx))
            .detach();
        let chats = self.cloud.read(cx).chats.clone();
        cx.observe(&chats, |s, _, cx| s.sync_editor_start(cx))
            .detach();
        // Files arriving or a file opening end the empty project's invite.
        let explorer = self.explorer.session.clone();
        cx.observe(&explorer, |s, _, cx| s.sync_editor_start(cx))
            .detach();
        let docs = self.session.docs.clone();
        cx.observe(&docs, |s, _, cx| s.sync_editor_start(cx))
            .detach();
    }
    /// Pushes updated start-view context into the editor area.
    pub(in crate::app) fn sync_editor_start(&mut self, cx: &mut Context<Self>) {
        let start = self.start_context(cx);
        self.editor
            .update(cx, |e, cx| e.set_start_context(start, cx));
    }
    /// Writes the active hosted Cloud project's current Explorer root file
    /// previews through to the shared Home SWR cache so returning Home never
    /// pays for an extra `/content/{id}/ls` call.
    pub(in crate::app) fn sync_cloud_home_previews(&self, cx: &mut Context<Self>) {
        let Some(project_id) = self.hosted_project(cx) else {
            return;
        };
        let Some(scope) = crate::features::cloud::HomeDetailsCache::current_scope(cx) else {
            return;
        };
        let selected =
            home::previews::select_node_previews(&self.explorer.session.read(cx).tree().roots);
        let cached = home::previews::to_cached(&selected);
        crate::features::cloud::global_home_details(cx).update(cx, |c, cx| {
            c.record_cloud_previews(&scope, &project_id, cached, None, cx);
        });
    }
    /// A pane menu command, or the runtime asked for something.
    pub(in crate::app) fn editor_event(
        &mut self,
        event: &editor_area::EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            editor_area::EditorEvent::Command(command) => self.command(*command, window, cx),
            editor_area::EditorEvent::Pump => {
                self.receive(window, cx);
                cx.notify();
            }
            editor_area::EditorEvent::StartCreate(kind) => {
                self.start_create(*kind, PathBuf::new(), window, cx);
            }
            editor_area::EditorEvent::DropExternal(paths) => {
                let paths = paths.clone();
                self.explorer.view.update(cx, |e, cx| {
                    e.drop_external(&paths, std::path::Path::new(""), cx)
                });
            }
            editor_area::EditorEvent::LaunchLocalAgent(runtime_id) => {
                let runtime_id = runtime_id.clone();
                self.sidebar
                    .update(cx, |s, cx| s.reveal_agent_in_files_view(cx));
                self.agent.launch_local_agent(&runtime_id, window, cx);
            }
            editor_area::EditorEvent::AddAgent(target) => {
                let target = *target;
                self.cloud
                    .update(cx, |c, cx| c.open_agents_add(Some(target), window, cx));
            }
            editor_area::EditorEvent::OpenFile(path) => {
                let path = path.clone();
                self.cloud.update(cx, |c, cx| c.close_screen(cx));
                self.session
                    .docs
                    .update(cx, |d, _| d.begin(Intent::OpenFile(path)));
                if self.is_agent_view(cx) {
                    self.sidebar.update(cx, |s, cx| s.open_preview(cx));
                }
                self.receive(window, cx);
                cx.notify();
            }
        }
    }
    /// The panes move and resize on their own input; the window stores
    /// what the person committed and stays large enough for them.
    pub(in crate::app) fn pane_event(
        &mut self,
        event: &PaneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PaneEvent::Committed(change) => self.persist_panes(*change, cx),
            PaneEvent::OpenChanged => {
                self.constrain_window(window, cx);
                self.push_explorer_host(window, cx);
                self.guard_cloud_history(cx);
                self.gate_editors(window, cx);
                self.sync_computers(cx);
            }
            PaneEvent::PulledOut => self.sidebar.update(cx, |s, cx| s.pulled_out(cx)),
        }
    }
    /// What the Explorer's session needs from the workspace.
    pub(in crate::app) fn explorer_session_event(
        &mut self,
        event: &SessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SessionEvent::ReferencesChanged => {
                self.editor.update(cx, |e, cx| e.refresh_references(cx));
                self.sync_cloud_home_previews(cx);
                return cx.notify();
            }
            SessionEvent::LoadChildren(path) => {
                let path = path.clone();
                self.session.docs.update(cx, |d, _| d.load_children(path))
            }
            SessionEvent::ResourceOperation(operation) => {
                let operation = operation.clone();
                if let Err(error) = self
                    .session
                    .docs
                    .update(cx, |d, _| d.resource_operation(operation))
                {
                    self.explorer
                        .session
                        .update(cx, |e, cx| e.operation_failed(cx));
                    self.show_error(error, cx);
                }
            }
            // Only a Cloud project says so; a local import keeps its quiet
            // behaviour.
            SessionEvent::FilesImported {
                imported,
                failed,
                cloud: Some(source),
            } => {
                self.cloud
                    .update(cx, |c, cx| c.files_imported(*imported, *failed, source, cx));
            }
            SessionEvent::FilesImported { .. } => {}
            SessionEvent::Error(error) => self.show_error(error.clone(), cx),
            // A hosted Project's subscription ends with its lease, and the
            // pump reopens it quietly; what is wrong with any other
            // workspace floats with its Retry. Never a dialog.
            SessionEvent::WatchFailed(error) => {
                if self.hosted_project(cx).is_some() {
                    crate::platform::diagnostics::note(
                        "[cloud-recovery] tree subscription ended",
                        &[("kind", &format!("{:?}", error.kind))],
                    );
                } else {
                    let error = error.to_string();
                    self.session.project.update(cx, |p, _| {
                        p.record.notice = Some(project::WorkspaceNotice::Message(error))
                    })
                }
            }
            SessionEvent::WatchRecovered => self
                .session
                .project
                .update(cx, |p, _| p.record.notice = None),
            // `onWorkspaceActivity` → `invalidateGitStatus("working-tree")`;
            // in a hosted Project, History settles after the activity.
            SessionEvent::ContentChanged => {
                self.context
                    .source_control
                    .update(cx, |sc, cx| sc.working_tree_changed(cx));
                if self.hosted_project(cx).is_some() {
                    self.context
                        .cloud_history
                        .update(cx, |h, cx| h.file_activity(cx));
                }
            }
        }
        self.receive(window, cx);
        cx.notify();
    }
    /// What the person asks for through the Explorer.
    pub(in crate::app) fn explorer_event(
        &mut self,
        event: &ExplorerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ExplorerEvent::Open(path) => {
                let path = path.clone();
                self.cloud.update(cx, |c, cx| c.close_screen(cx));
                self.session
                    .docs
                    .update(cx, |d, _| d.begin(Intent::OpenFile(path)));
                if self.is_agent_view(cx) {
                    self.sidebar.update(cx, |s, cx| s.open_preview(cx));
                }
            }
            ExplorerEvent::Create { entry, parent } => {
                self.start_create(*entry, parent.clone(), window, cx)
            }
            ExplorerEvent::Rename {
                path,
                change_type,
                folder,
            } => self.dialogs.update(cx, |d, cx| {
                d.rename(path.clone(), *change_type, *folder, window, cx)
            }),
            ExplorerEvent::Error(error) => self.show_error(error.clone(), cx),
            ExplorerEvent::Transfer(action, id) => self
                .transfers
                .update(cx, |t, cx| t.start_transfer(*action, id, cx)),
            ExplorerEvent::CopyLink { path, folder } => self
                .cloud
                .update(cx, |c, cx| c.copy_link(path, *folder, cx)),
        }
        self.receive(window, cx);
        cx.notify();
    }
    /// The preferences changed: the window's projections, the catalog,
    /// a hosted selection Cloud turned off revokes, and the launch's
    /// restore once they load.
    pub(in crate::app) fn preferences_event(
        &mut self,
        _: &crate::features::settings::PreferencesChanged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preferences_changed(window, cx);
        self.refresh_cloud_catalog(false, cx);
        self.guard_cloud_authority(window, cx);
        if self.restore_last_if_ready(cx) {
            self.receive(window, cx);
        }
    }
    /// Hiding can happen without a separate focus transition.
    pub(in crate::app) fn window_visibility_changed(
        &mut self,
        visibility: WindowVisibility,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !visibility.is_visible() {
            self.session
                .docs
                .update(cx, |docs, _| docs.flush_pending_auto_save());
            self.receive(window, cx);
        }
    }

    /// The window's bounds, maximize, or fullscreen state changed.
    pub(in crate::app) fn window_bounds_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.push_explorer_host(window, cx);
        self.sync_window_title(window, cx);
        self.chrome.update(cx, |_, cx| cx.notify());
        if self.agent.bench_has_header && self.is_agent_view(cx) {
            self.agent.bench.update(cx, |_, cx| cx.notify());
        }
        if let Some(file) = &self.file {
            file.update(cx, |_, cx| cx.notify());
        }
    }

    /// The window came forward or went behind.
    pub(in crate::app) fn window_activated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = window.is_window_active();
        if active {
            crate::features::cloud::account::foreground(cx);
        } else {
            self.agent.overview.cycling = false;
        }
        self.chrome.update(cx, |_, cx| cx.notify());
        if self.agent.bench_has_header && self.is_agent_view(cx) {
            self.agent.bench.update(cx, |_, cx| cx.notify());
        }
        if let Some(file) = &self.file {
            file.update(cx, |_, cx| cx.notify());
        }
        self.context
            .source_control
            .update(cx, |sc, cx| sc.set_focused(active, cx));
        if !active {
            self.session
                .docs
                .update(cx, |docs, _| docs.flush_pending_auto_save());
            self.receive(window, cx);
            // Leaving the window abandons an editor drag (`blur` cancels).
            self.editor.update(cx, |e, cx| e.cancel_gestures(cx));
            return;
        }
        cx.set_reduce_motion(crate::platform::accessibility::reduce_motion());
        // `browser-window-focus`: bounded foreground activity.
        crate::features::telemetry::note_foreground(cx);
        // A returning window may probe the Cloud association once and refresh
        // the PuppyOne compute wallet (throttled at 15 s).
        self.cloud.update(cx, |c, cx| c.probe(cx));
        crate::features::model_connections::refresh_managed(false, cx);
        if crate::features::flags::personal_computers_available(cx) {
            self.ensure_server_status_feed(cx);
            crate::features::computers::server_status_feed(cx).update(cx, |f, _| f.reconcile_now());
            crate::features::computers::request_status_snapshot(cx);
        }
        // Focus revalidation complements the bound file's subscription.
        if self.file_mode() {
            self.session.docs.update(cx, |d, _| d.revalidate());
            self.receive(window, cx);
            cx.notify();
        }
    }
    /// The window's close button: a close in flight finishes once the
    /// preferences drained, no entry is being created and the account
    /// can let go; otherwise the close starts (through the documents).
    pub(in crate::app) fn should_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.files(cx).allow_quit {
            self.prefs.store.read(cx).drained()
                && !self.dialogs.read(cx).creating(cx)
                && (windows::count(cx) > 1
                    || !windows::last_close_quits(cx)
                    || crate::features::cloud::account::close_ready(cx))
        } else {
            self.command(Command::Quit, window, cx);
            false
        }
    }
}

/// Resolves a Cloud Agent Chat file reference to a clean **workspace-relative**
/// `PathBuf` accepted by `Intent::OpenFile` (`Workspace::entry_path`).
/// Handles direct relative paths (`Archived/H.md`), `./` prefixes, remote
/// Linux container absolute paths (`/workspace/Archived/H.md`), and bare
/// filenames matched against the loaded Cloud Explorer tree (`H.md` → `Archived/H.md`).
fn resolve_cloud_agent_file_relative(
    candidate: &str,
    explorer_rows: &[crate::model::Row],
) -> Option<PathBuf> {
    let normalized = candidate.trim().replace('\\', "/");
    if normalized.is_empty() || normalized.contains("://") {
        return None;
    }

    let mut rel_str = normalized.as_str();
    if rel_str.starts_with('/') {
        // 1. Match longest trailing suffix against already-loaded Explorer rows first
        //    (handles arbitrary remote workspace mount roots like `/home/ubuntu/repo/...`).
        let trimmed_abs = rel_str.trim_start_matches('/');
        if let Some(row) = explorer_rows
            .iter()
            .filter(|r| !r.folder)
            .filter(|r| {
                let rp = r.path.to_string_lossy().replace('\\', "/");
                trimmed_abs == rp || trimmed_abs.ends_with(&format!("/{rp}"))
            })
            .max_by_key(|r| r.path.as_os_str().len())
        {
            return Some(row.path.clone());
        }
        // 2. Strip common Cloud container workspace roots.
        for prefix in [
            "/workspace/",
            "/app/",
            "/project/",
            "/home/ubuntu/workspace/",
        ] {
            if let Some(rest) = rel_str.strip_prefix(prefix) {
                rel_str = rest;
                break;
            }
        }
        rel_str = rel_str.trim_start_matches('/');
    }

    // Normalize relative segments safely (reject `..` escapes).
    let mut parts: Vec<&str> = Vec::new();
    for seg in rel_str.split('/') {
        match seg {
            "" | "." => continue,
            ".." => return None,
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return None;
    }
    let rel_path: PathBuf = parts.iter().collect();

    // If the Cloud Explorer already loaded a file matching this exact relative
    // path, return it directly; otherwise try a suffix match for bare basenames
    // (`H.md` -> `Archived/H.md`).
    if explorer_rows
        .iter()
        .any(|r| !r.folder && r.path == rel_path)
    {
        return Some(rel_path);
    }
    if let Some(row) = explorer_rows
        .iter()
        .find(|r| !r.folder && r.path.ends_with(&rel_path))
    {
        return Some(row.path.clone());
    }
    Some(rel_path)
}

/// Resolves a Local Agent Chat file reference against the local workspace `root`,
/// returning a **workspace-relative** `PathBuf` for `Intent::OpenFile`:
/// checks direct workspace match first, then single-level nested monorepo
/// subdirectories (e.g. `puppy-one-rust/src/...`), and finally a bounded BFS
/// suffix match for short filenames mentioned in chat (`table.rs`, `agent_theme.rs`).
fn resolve_local_agent_file_relative(root: &std::path::Path, candidate: &str) -> Option<PathBuf> {
    use crate::features::session_ports::resolve_agent_workspace_provider_path as resolve;
    let rel = resolve(&root.to_string_lossy(), candidate)?;
    let rel_path = PathBuf::from(&rel);
    let direct = root.join(&rel_path);
    if !root.is_dir() || direct.exists() {
        return Some(rel_path);
    }
    // 1. Check immediate subdirectories (common for monorepo workspaces).
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                let nested = entry.path().join(&rel_path);
                if nested.is_file()
                    && let Ok(stripped) = nested.strip_prefix(root)
                {
                    return Some(stripped.to_path_buf());
                }
            }
        }
    }
    // 2. Fast bounded BFS suffix search skipping heavy build/VCS directories.
    let mut queue = std::collections::VecDeque::from([root.to_path_buf()]);
    let mut visited = 0usize;
    while let Some(dir) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > 2000 {
                return Some(rel_path);
            }
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                if matches!(
                    name.as_ref(),
                    ".git" | "target" | "node_modules" | ".next" | "dist" | "build" | ".venv"
                ) {
                    continue;
                }
                queue.push_back(path);
            } else if path.ends_with(&rel_path)
                && let Ok(stripped) = path.strip_prefix(root)
            {
                return Some(stripped.to_path_buf());
            }
        }
    }
    Some(rel_path)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/integration/po_app/app/command/events.rs"]
mod integration_tests;
