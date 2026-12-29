//! Settings page composition (`SettingsView.tsx` inside `SettingsDialog.tsx`).
//! Shell owns only the dialog placement.
use super::{
    preferences_store::{PreferencesChanged, PreferencesStore},
    repository_settings::RepositorySettings,
    sidebar::settings_sidebar_model::{Page, Scope, Visibility, available, fallback, first_page},
};
use crate::{
    localization::t as tr,
    theme::metric,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, Icon, IconButton, MutedRow, SettingsSection},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::path::PathBuf;
#[derive(Clone)]
pub enum ComputerAction {
    AddPersonal,
    AddCloud,
    FolderPermission {
        folder: String,
        name: String,
        writable: bool,
        agent: bool,
    },
    SetShape {
        management: crate::features::cloud::Management,
        shape: crate::ui::components::ComputerShape,
    },
    DeleteCloud {
        management: crate::features::cloud::Management,
        name: String,
    },
}

#[derive(Clone)]
pub enum SettingsEvent {
    Computer(ComputerAction),
    ReplayOnboarding,
    RequestSignIn,
    Billing(bool),
    AppearancePicker(bool),
    AccessDialog(bool),
    ComparePlans,
    DesignStyle(PathBuf, String),
    Close,
    ModelConfigurationChanged,
    /// Remove the project from the open history (`onUnlinkWorkspace`).
    ForgetProject(PathBuf),
    /// `onOpenImport`: Settings closes for the import dialog.
    OpenImport,
    OpenSlack(String),
    /// Select a folder on this computer, then ask for a sharing grant.
    AddSharedFolder,
    /// Computer access: a folder this computer shares, its settings.
    FolderSharing {
        folder: String,
        name: String,
    },
    /// `CloudComputerSettings`: updated sandbox choices for an open Cloud project.
    CloudSandboxChanged {
        project: String,
        sandbox: po_client::cloud_access::computers::sandbox::CloudSandbox,
    },
    /// `CloudComputerSettings`: updated the composer banner for a Cloud Computer.
    CloudComputerBannerChanged {
        project: String,
        banner: crate::ui::components::ComputerBanner,
    },
    /// The scope switcher's "Create space": the window's dialog makes it,
    /// and Settings opens on its Members.
    CreateSpace,
}
pub struct SettingsWorkspaceSurface {
    pub preferences: Entity<PreferencesStore>,
    pub root: Option<PathBuf>,
    pub(super) page: Page,
    pub(super) models: Entity<crate::features::model_connections::ModelConnections>,
    pub(super) agents: Entity<crate::features::local_agents::AgentSettings>,
    pub(super) cloud: Option<Entity<crate::features::cloud::account::CloudAccount>>,
    pub(super) plan_page: super::main::PlanPage,
    pub(super) billing_prompt: Option<super::main::plan::prompt::Prompt>,
    pub(super) space_page: super::main::SpacePage,
    pub(super) computer_page: super::main::ComputerPage,
    /// The hosted Project this window shows, whose space Settings manages
    /// unless its opener named another (`resolveSettingsSpace`).
    pub(super) cloud_project: Option<String>,
    /// The space the control that opened Settings named.
    pub(super) requested_space: Option<String>,
    pub(super) repository: Entity<RepositorySettings>,
    pub(super) patterns: Entity<crate::ui::form_input::TextInput>,
    /// Transient "Copied" feedback keyed by the copied control.
    pub(super) copied: Option<(SharedString, std::time::Instant)>,
    /// The New-menu page's open row context menu.
    pub(super) create_new_menu: Option<super::main::CreateNewMenu>,
    /// Computer access: the computer whose actions are open (id, name,
    /// this computer, where), and the catalog and Server it follows.
    pub(super) cloud_details: super::main::CloudDetails,
    pub(super) access_page: super::main::AccessPage,
    pub(super) access_dialog: Option<super::main::AccessDialog>,
    pub(super) computers: Vec<Subscription>,
    /// Cloud hosting draft of `.puppyone/config.json`, the saved document it
    /// was derived from, and its branch fields.
    pub(super) hosting_draft: super::workspace_config::WorkspaceConfig,
    pub(super) hosting_base: Option<super::workspace_config::WorkspaceConfig>,
    pub(super) hosting_branch: Entity<crate::ui::form_input::TextInput>,
    pub(super) hosting_backup_branch: Entity<crate::ui::form_input::TextInput>,
    /// The page scroller and whether its content overflowed at the last
    /// layout: product scrollbars then reserve their 12px gutter.
    content_scroll: ScrollHandle,
    pub(super) sidebar_scroll: ScrollHandle,
    content_overflows: bool,
    /// The wallet's 30 s reread while Account shows.
    compute_timer: Option<Task<()>>,
    /// Screenshot-only page request, applied once the page becomes available
    /// (project pages wait for the asynchronously opened folder).
    capture_page: Option<Page>,
    pub(super) appearance_picker: Option<(super::main::AppearancePicker, FocusHandle)>,
    pub(super) style_tools_expanded: bool,
}
impl EventEmitter<SettingsEvent> for SettingsWorkspaceSurface {}
impl SettingsWorkspaceSurface {
    pub(super) fn show_access_page(
        &mut self,
        page: super::main::AccessPage,
        cx: &mut Context<Self>,
    ) {
        if self.access_page != page {
            self.dismiss_access_dialog(cx);
            self.clear_cloud_details(cx);
            self.access_page = page;
            if let super::main::AccessPage::Cloud(id) = self.access_page.clone() {
                self.load_cloud_details(&id, cx);
            }
        }
        self.content_scroll.set_offset(Point::default());
        cx.notify();
    }

    pub fn select_page(&mut self, page: Page, cx: &mut Context<Self>) {
        let page = match page {
            Page::Privacy => Page::General,
            Page::Typography => Page::Appearance,
            other => other,
        };
        // Account is global. Opening it never changes the selected organization.
        if page != Page::Space {
            self.space_page.focus_invite = None;
        }
        if self.page == Page::OtherComputers {
            self.dismiss_access_dialog(cx);
            self.show_access_page(Default::default(), cx);
        }
        if self.page != page {
            self.dismiss_appearance_picker(cx);
            self.style_tools_expanded = false;
        }
        self.page = page;
        if matches!(page, Page::Git | Page::CloudHosting) {
            self.repository.update(cx, |r, cx| r.refresh(cx));
        }
        if page == Page::Account {
            self.refresh_compute(cx);
        }
        if page == Page::Plan {
            self.load_plan(false, cx);
        }
        if matches!(page, Page::Space | Page::SpaceSettings)
            && self.settings_organization(cx).is_some()
        {
            self.load_space(cx);
        }
        if page == Page::OtherComputers
            || (page == Page::Account && crate::features::flags::personal_computers_available(cx))
        {
            self.read_computers(cx);
        }
        if page == Page::CloudComputer {
            self.load_cloud_computer(cx);
        }
        cx.notify();
    }
    /// Keep Settings' open Cloud project aligned with the window's session.
    pub fn set_cloud_project(&mut self, cloud_project: Option<String>, cx: &mut Context<Self>) {
        if self.cloud_project != cloud_project {
            self.cloud_project = cloud_project;
            if self.cloud_project.is_none() {
                self.computer_page.label = None;
                self.computer_page.identity = None;
            }
            self.follow_computer_account(cx);
            self.follow_space(cx);
        }
    }
    /// Keep Settings › Cloud Computer's banner color preview aligned with the active computer.
    pub fn set_cloud_computer_identity(
        &mut self,
        label: Option<String>,
        identity: Option<crate::ui::components::ComputerIdentity>,
        cx: &mut Context<Self>,
    ) {
        if self.computer_page.label != label || self.computer_page.identity != identity {
            self.computer_page.label = label;
            self.computer_page.identity = identity;
            cx.notify();
        }
    }
    /// The scope switcher chose `space`: Settings manages it now, on the
    /// same page when that space has it, else on its first.
    pub(in crate::features::settings) fn switch_scope(
        &mut self,
        space: String,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = crate::features::cloud::current_memberships(cx)
            .and_then(|s| s.authority())
            .map(str::to_owned)
        else {
            return;
        };
        if !crate::features::cloud::switch_organization(&key, &space, cx) {
            return;
        }
        self.space_page.focus_invite = None;
        self.requested_space = Some(space);
        self.follow_space(cx);
        let visibility = self.visibility(cx);
        let page = if available(self.page, visibility) {
            self.page
        } else {
            first_page(visibility)
        };
        self.select_page(page, cx);
    }
    /// A purchase always targets the organization shown in the account menu.
    pub(super) fn purchase_organization(&self, cx: &App) -> Option<String> {
        crate::features::cloud::active_organization(cx).map(|s| s.id.clone())
    }
    /// What the window opening Settings shows and which space, if any, the
    /// control that opened it named; `invite` (a space just made) puts the
    /// keyboard in Members' invitation field once it shows.
    pub fn set_space_context(
        &mut self,
        cloud_project: Option<String>,
        requested: Option<String>,
        invite: Option<AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        let project_changed = self.cloud_project != cloud_project;
        self.cloud_project = cloud_project;
        if self.requested_space != requested {
            self.space_page.reset(cx);
        }
        self.requested_space = requested;
        self.space_page.focus_invite = invite;
        if project_changed {
            self.follow_computer_account(cx);
        }
        self.follow_space(cx);
    }
    /// Keeps `OrganizationMembership`, `Plan` and `Account` aligned with the active account,
    /// flags, and resolved `settings_organization`, clearing stale org data when
    /// signed out or when Cloud / Payments turns off.
    pub(super) fn follow_space(&mut self, cx: &mut Context<Self>) {
        self.follow_shelf_catalog(cx);
        let expected_space = self.settings_organization(cx).and_then(|space| {
            let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
            Some((
                crate::features::cloud::billing_namespace(&binding),
                space.id,
            ))
        });
        // A newly created organization may arrive after the dialog first
        // renders. Resume its invitation only once that exact membership loads.
        if self.space_page.focus_invite.is_some() && expected_space.is_some() {
            self.page = Page::Space;
        }
        if expected_space.is_none() && self.space_page.org().is_some() {
            self.space_page.reset(cx);
        } else if matches!(self.page, Page::Space | Page::SpaceSettings)
            && self.space_page.context() != expected_space.as_ref()
        {
            self.load_space(cx);
        }
        if self.billing_prompt.is_some() && !self.billing_prompt_current(cx) {
            self.dismiss_billing(cx);
        }
        let expected_plan = self.plan_scope_context(cx);
        if self.page == Page::Plan {
            if expected_plan.is_none() || self.plan_context() != expected_plan.as_ref() {
                self.load_plan(false, cx);
            }
        } else if self.plan_context() != expected_plan.as_ref() && self.plan_context().is_some() {
            // Drop quotes and pending actions even when Plan is not on screen.
            self.reset_plan();
        }
        cx.notify();
    }
    /// `resolveSettingsSpace`: the one space Settings manages, while the
    /// account is signed in and its spaces are known.
    pub fn settings_organization(
        &self,
        cx: &App,
    ) -> Option<po_client::cloud_access::organizations::OrganizationMembership> {
        // The OrganizationMembership group follows Cloud (`requiresCloud`).
        if !crate::features::flags::cloud_enabled(&self.preferences, cx) {
            return None;
        }
        let org = crate::features::cloud::active_organization(cx)?;
        if self.space_page.focus_invite.is_some()
            && self.requested_space.as_deref() != Some(&org.id)
        {
            return None;
        }
        Some(org.clone())
    }
    /// `AccountAICredits`: read the wallet when Account shows, then every
    /// 30 s while it stays on screen.
    pub(super) fn refresh_compute(&mut self, cx: &mut Context<Self>) {
        self.refresh_compute_now(false, cx);
    }
    pub(super) fn refresh_compute_now(&mut self, force: bool, cx: &mut Context<Self>) {
        if !crate::features::flags::payments_enabled(&self.preferences, cx) {
            return;
        }
        let compute = crate::features::model_connections::global_compute(cx);
        compute.update(cx, |c, cx| c.refresh(force, cx));
        if self.compute_timer.is_none() {
            self.compute_timer = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(30))
                        .await;
                    let alive = this.update(cx, |s, cx| {
                        if s.page == Page::Account {
                            crate::features::model_connections::global_compute(cx)
                                .update(cx, |c, cx| c.refresh(true, cx));
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            }));
        }
    }
    pub fn new(
        preferences: Entity<PreferencesStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let templates = crate::features::ui_templates::global(cx);
        cx.observe(&templates, |_, _, cx| cx.notify()).detach();
        let compute = crate::features::model_connections::global_compute(cx);
        cx.observe(&compute, |_, _, cx| cx.notify()).detach();
        // Product Analytics follows the process-wide telemetry state.
        if let Some(telemetry) = crate::features::telemetry::global(cx) {
            cx.observe(&telemetry, |_, _, cx| cx.notify()).detach();
        }
        cx.subscribe(&preferences, |s, _, _: &PreferencesChanged, cx| {
            s.sync_patterns(cx);
            if s.page == Page::Account {
                s.refresh_compute(cx);
            }
            s.follow_space(cx);
        })
        .detach();
        cx.observe(&preferences, |s, _, cx| {
            s.follow_computer_account(cx);
            s.follow_space(cx);
        })
        .detach();
        let models =
            cx.new(|cx| crate::features::model_connections::ModelConnections::new(window, cx));
        cx.subscribe(
            &models,
            |_, _, _: &crate::features::model_connections::Saved, cx| {
                cx.emit(SettingsEvent::ModelConfigurationChanged)
            },
        )
        .detach();
        let agents = {
            let preferences = preferences.clone();
            cx.new(|cx| crate::features::local_agents::AgentSettings::new(preferences, window, cx))
        };
        let repository = cx.new(|cx| RepositorySettings::new(window, cx));
        cx.observe(&repository, |_, _, cx| cx.notify()).detach();
        let patterns = cx.new(|cx| {
            let mut input = crate::ui::form_input::TextInput::new("", true, 8000, window, cx);
            input.min_height = 96.;
            input
        });
        cx.subscribe(
            &patterns,
            |_, _, _: &crate::ui::form_input::InputEvent, cx| cx.notify(),
        )
        .detach();
        let cloud = crate::features::cloud::account::account(cx);
        if let Some(cloud) = &cloud {
            cx.observe(cloud, |s, _, cx| {
                s.follow_computer_account(cx);
                // Settings can be the only open surface. A new login needs its
                // own membership read before any billing requests are eligible.
                let enabled = crate::features::flags::cloud_enabled(&s.preferences, cx);
                crate::features::cloud::global_machines(cx)
                    .update(cx, |m, cx| m.ensure(enabled, true, false, cx));
                if s.page == Page::Account {
                    s.refresh_compute(cx);
                }
                s.follow_space(cx);
            })
            .detach();
        }
        // `useAccountPlan` / `AccountAICredits`: coming back to the window
        // reads Plan or AI balance again so Polar checkouts settle immediately.
        cx.observe_window_activation(window, |s, window, cx| {
            if !window.is_window_active() {
                return;
            }
            if s.page == Page::Plan || s.space_prompt_open() {
                s.activate_plan(cx);
            } else if s.page == Page::Account {
                s.refresh_compute_now(true, cx);
            }
        })
        .detach();
        // `useDesktopUpdates`: General shows the update service's state.
        if let Some(updates) = crate::features::updates::global(cx) {
            cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        }
        let spaces = crate::features::cloud::global_machines(cx);
        cx.observe(&spaces, |s, _, cx| s.follow_space(cx)).detach();
        let space_page = super::main::SpacePage::new(window, cx);
        cx.subscribe(
            &space_page.name,
            |s, _, event: &crate::ui::form_input::InputEvent, cx| match event {
                crate::ui::form_input::InputEvent::Changed => cx.notify(),
                crate::ui::form_input::InputEvent::Submit => s.submit_space_rename(cx),
            },
        )
        .detach();
        cx.subscribe(
            &space_page.email,
            |s, _, event: &crate::ui::form_input::InputEvent, cx| match event {
                crate::ui::form_input::InputEvent::Changed => cx.notify(),
                crate::ui::form_input::InputEvent::Submit => s.submit_space_invite(cx),
            },
        )
        .detach();
        let mut s = Self {
            plan_page: Default::default(),
            billing_prompt: None,
            space_page,
            computer_page: Default::default(),
            cloud_project: None,
            requested_space: None,
            cloud,
            preferences,
            root: None,
            page: Page::General,
            models,
            agents,
            repository,
            patterns,
            copied: None,
            create_new_menu: None,
            cloud_details: super::main::CloudDetails::new(window, cx),
            access_page: Default::default(),
            access_dialog: None,
            computers: Vec::new(),
            hosting_draft: Default::default(),
            hosting_base: None,
            hosting_branch: cx
                .new(|cx| crate::ui::form_input::TextInput::new("", false, 200, window, cx)),
            hosting_backup_branch: cx
                .new(|cx| crate::ui::form_input::TextInput::new("", false, 200, window, cx)),
            content_scroll: ScrollHandle::new(),
            sidebar_scroll: ScrollHandle::new(),
            content_overflows: false,
            compute_timer: None,
            capture_page: None,
            appearance_picker: None,
            style_tools_expanded: false,
        };
        s.sync_patterns(cx);
        // Screenshot-only hook for visual review of a specific page.
        if std::env::var_os("PUPPYONE_SCREENSHOT").is_some()
            && let Ok(name) = std::env::var("PUPPYONE_CAPTURE_SETTINGS_PAGE")
        {
            use super::sidebar::settings_sidebar_model::{foot, groups};
            let all = |scope| Visibility {
                ide_view: true,
                local_workspace: true,
                other_app_imports: true,
                personal_computers: po_client::server_access::AVAILABLE,
                cloud_enabled: true,
                payments_enabled: true,
                account_available: true,
                scope: Some(scope),
                cloud_computer_available: true,
            };
            if let Some(item) = [all(Scope { owner: true })]
                .into_iter()
                .flat_map(|v| {
                    groups(v)
                        .into_iter()
                        .flat_map(|g| g.items)
                        .chain(foot(v).items)
                })
                .find(|i| format!("{:?}", i.page).eq_ignore_ascii_case(&name))
            {
                s.capture_page = Some(item.page);
            }
        }
        s
    }
    /// Dev-capture: a project at `root` with `page` open
    /// (`tools/reference-settings-entry.tsx`); `with_remotes` adds the
    /// `git-remotes` case's two remotes.
    #[cfg(feature = "dev-capture")]
    pub fn lab_fixture(
        &mut self,
        root: PathBuf,
        page: Page,
        with_remotes: bool,
        cx: &mut Context<Self>,
    ) {
        self.agents.update(cx, |a, cx| a.lab_fixture(cx));
        self.set_root(Some(root), cx);
        self.select_page(page, cx);
        self.repository
            .update(cx, |r, cx| r.lab_fixture(with_remotes, cx));
    }
    /// Dev-capture: the Local Agents scenarios (`agent-hooks`,
    /// `agent-activation`).
    #[cfg(feature = "dev-capture")]
    pub fn lab_agents(&mut self, scenario: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.agents
            .update(cx, |a, cx| a.lab_scenario(scenario, window, cx));
        // The setup section ends the page; the reference scrolls to it.
        if matches!(
            scenario,
            "settings-agent-hooks" | "settings-agent-activation"
        ) {
            self.content_scroll.scroll_to_bottom();
        }
    }
    /// Dev-capture: follow an account a fixture installed after Settings was
    /// made (the app's own account lives as long as the app).
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn lab_follow_account(&mut self, cx: &mut Context<Self>) {
        self.cloud = crate::features::cloud::account::account(cx);
        if let Some(cloud) = &self.cloud {
            cx.observe(cloud, |s, _, cx| s.follow_space(cx)).detach();
        }
        self.follow_space(cx);
    }
    /// Appearance with its last part, Advanced, unfolded.
    #[cfg(feature = "dev-capture")]
    pub fn lab_advanced(&mut self, cx: &mut Context<Self>) {
        self.style_tools_expanded = true;
        cx.notify();
    }
    #[cfg(feature = "dev-capture")]
    pub fn lab_computers(&mut self, case: &str, peer: &str, cx: &mut Context<Self>) {
        use super::main::AccessPage;
        self.show_access_page(
            match case {
                "computers-folders" => AccessPage::Folders,
                "computers-peer" => AccessPage::Peer(peer.into()),
                "computers-cloud" => AccessPage::Cloud("project-a".into()),
                _ => AccessPage::Overview,
            },
            cx,
        );
    }
    /// Track the open project; Settings reads repository facts lazily.
    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.root != root {
            self.root = root.clone();
            self.repository.update(cx, |r, cx| r.set_root(root, cx));
        }
    }
    /// Reset the pattern editor to the saved value (`useEffect(setPatternDraft)`).
    pub(super) fn sync_patterns(&mut self, cx: &mut Context<Self>) {
        let saved = self
            .preferences
            .read(cx)
            .state
            .files
            .exclude_patterns
            .join("\n");
        self.patterns.update(cx, |input, cx| {
            if input.text() != saved {
                input.set_text(saved, cx)
            }
        });
    }
    /// The scope switcher's choice, as its menu makes it.
    #[cfg(test)]
    pub fn switch_scope_for_test(&mut self, space: &str, cx: &mut Context<Self>) {
        self.switch_scope(space.to_owned(), cx);
    }
    #[cfg(test)]
    pub fn page_shown(&self, page: Page) -> bool {
        self.page == page
    }
    #[cfg(test)]
    pub fn page_available(&self, page: Page, cx: &App) -> bool {
        available(page, self.visibility(cx))
    }
    pub(super) fn visibility(&self, cx: &App) -> Visibility {
        let state = &self.preferences.read(cx).state;
        Visibility {
            ide_view: state.workspace_view == super::preference_types::WorkspaceView::Files,
            local_workspace: self.root.is_some(),
            other_app_imports: state.experimental.other_app_imports,
            personal_computers: po_client::server_access::AVAILABLE,
            cloud_enabled: crate::features::flags::cloud_enabled(&self.preferences, cx),
            payments_enabled: crate::features::flags::payments_enabled(&self.preferences, cx),
            account_available: crate::features::flags::account_available(cx),
            scope: self.settings_organization(cx).map(|space| Scope {
                owner: space.role.as_deref() == Some("owner") || space.can_manage_space,
            }),
            cloud_computer_available: crate::features::flags::cloud_computer_settings_enabled(
                &self.preferences,
                cx,
            ) && self.cloud_project.is_some()
                && crate::features::cloud::account::broker_and_binding(cx).is_some(),
        }
    }
    /// Copy text and show transient feedback on the triggering control.
    pub(super) fn copy(&mut self, key: SharedString, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = Some((key, std::time::Instant::now()));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.copied
                    .as_ref()
                    .is_some_and(|(_, at)| at.elapsed().as_millis() >= 1400)
                {
                    s.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn is_copied(&self, key: &str) -> bool {
        self.copied.as_ref().is_some_and(|(k, _)| k == key)
    }
}
impl Render for SettingsWorkspaceSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        let width = (f32::from(window.viewport_size().width) * 0.24).clamp(164., 206.);
        if let Some(page) = self.capture_page
            && available(page, self.visibility(cx))
        {
            self.capture_page = None;
            self.select_page(page, cx);
        }
        // Recheck deep links and open pages before drawing, including view changes.
        let visibility = self.visibility(cx);
        if !available(self.page, visibility) {
            self.page = fallback(self.page, visibility);
        }
        let computers = self.page == Page::OtherComputers;
        let inset = if computers {
            30.
        } else {
            metric::UTILITY_PADDING_INLINE
        };
        let content = if !self.preferences.read(cx).loaded {
            SettingsSection::new(tr(self.page.title()))
                .child(MutedRow::new(tr("settings.git.reading")))
                .into_any_element()
        } else {
            self.page_content(window, cx)
        };
        let error =
            self.preferences.read(cx).error.clone().map(|error| {
                v_flex()
                    .w_full()
                    .child(MutedRow::new(error).danger())
                    .child(
                        Button::new("retry-preferences")
                            .icon("rotate-ccw")
                            .label(tr("common.action.retry"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.preferences.update(cx, |p, cx| p.retry(cx))
                            })),
                    )
            });
        // The ADE View's dialog in either view: no title band; "Settings"
        // heads the directory and the close button sits in the page's corner.
        let close = div().absolute().top(px(14.)).right(px(16.)).child(
            IconButton::new("settings-close", Icon::new("dialog-close").small())
                .label(tr("common.action.close"))
                .no_tooltip()
                .color(t.muted)
                .w(px(28.))
                .rounded(px(metric::TOOLBAR_ACTION_RADIUS))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
        );
        v_flex()
            .size_full()
            .font_weight(FontWeight::NORMAL)
            .text_color(t.text)
            .child(
                h_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.sidebar(width, cx))
                    .child(
                        v_flex()
                            .id(SharedString::from(format!(
                                "settings-content-{:?}",
                                self.page
                            )))
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pt(px(if computers { 42. } else { 44. }))
                            .pb(px(metric::UTILITY_PADDING_BOTTOM))
                            .pl(px(inset))
                            // `data-po-scrollbar="content"`: an overflowing page
                            // gives its 12px scrollbar a gutter.
                            .pr(px(inset + if self.content_overflows { 12. } else { 0. }))
                            .debug_selector(|| "settings-content-viewport".into())
                            .overflow_y_scroll()
                            .track_scroll(&self.content_scroll)
                            .child(content)
                            .children(error)
                            .child({
                                let entity = cx.entity();
                                let scroll = self.content_scroll.clone();
                                canvas(
                                    move |_, _, cx| {
                                        let overflows = f32::from(scroll.max_offset().y) > 0.5;
                                        entity.update(cx, |s, cx| {
                                            if s.content_overflows != overflows {
                                                s.content_overflows = overflows;
                                                crate::ui::layout::notify_after_draw(
                                                    cx.entity_id(),
                                                    cx,
                                                );
                                            }
                                        });
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_0()
                            })
                            .child(crate::ui::scrollbar::vertical(
                                "settings-content-scrollbar",
                                &self.content_scroll,
                            )),
                    )
                    .child(close),
            )
    }
}
