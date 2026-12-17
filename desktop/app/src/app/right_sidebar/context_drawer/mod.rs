//! Outer right-sidebar Context Drawer for ADE View (`WorkspaceView::Agent`),
//! split into focused submodules (`header`, `preview_bar`, `computer_settings`,
//! `appearance`, `screen_activate`).
mod appearance;
mod computer_settings;
mod header;
mod local_screen;
mod preview_bar;
mod screen_activate;

use super::{
    ActiveDrawerHost, Surface,
    browser::{BrowserPane, BrowserPaneEvent},
    files_browser::{FilesBrowser, FilesBrowserEvent},
};
use crate::theme::visuals;
use crate::{
    app::{
        context::ContextHandles,
        fill,
        panes::PaneLayout,
        sessions::{Machine, Sessions},
    },
    features::{
        cloud::{CatalogState, CloudCatalog, ScreenState},
        settings::PreferencesStore,
    },
    localization::t as tr,
    theme::{self, metric},
    ui::{appearance::ActiveAppearance, components::ComputerIdentity},
};
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
use std::path::PathBuf;

/// Height of the right Context Drawer's Row 1 header, matching `theme::HEADER`
/// so it aligns flush with the window's top bar in headerless mode.
pub(in crate::app) const INSPECTOR_HEADER_HEIGHT: f32 = theme::HEADER;

/// User actions emitted by the ADE View Context Drawer.
pub(super) enum ContextDrawerEvent {
    OpenFiles,
    OpenFile(PathBuf),
    OpenScreen,
    ActivateScreen,
    OpenHistory,
    OpenComputerSettings,
    OpenCloudComputerSettings,
    OpenPlanSettings,
    OpenProjectSettings,
    DeleteCloudComputer { project_id: String, name: String },
    Collapse,
}

/// Active computer identity projected for Row 1 and the inline `Settings` tab.
struct ResolvedComputer {
    key: String,
    label: String,
    identity: ComputerIdentity,
    busy: bool,
    running: bool,
    hosted: bool,
    can_delete: bool,
    workspace_label: String,
}

/// Compact computer badge projected for the collapsed top-right drawer trigger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct ActiveComputerBadge {
    pub key: String,
    pub identity: ComputerIdentity,
    pub location: (String, String),
    pub busy: bool,
    pub hosted: bool,
}

/// Dedicated outer right-drawer view for `WorkspaceView::Agent` (ADE View).
pub(super) struct ContextDrawer {
    context: ContextHandles,
    templates: Entity<crate::features::ui_templates::TemplateStore>,
    skin_retry: bool,
    agent_shell: bool,
    files_browser: Entity<FilesBrowser>,
    browser: Entity<BrowserPane>,
    preferences: Entity<PreferencesStore>,
    panes: Entity<PaneLayout>,
    host: Entity<ActiveDrawerHost>,
    sessions: Option<WeakEntity<Sessions>>,
    cloud_catalog: Option<Entity<CloudCatalog>>,
    surface: Surface,
    local_preview: local_screen::LocalPreview,
    /// True after clicking the computer identity chip to collapse, keeping `»`
    /// locked for the `PanePhase::Closing` slide-out window so it never flashes
    /// back to the logo.
    collapsed_from_chip: bool,
    actions_menu_open: bool,
    preview_crumbs_menu_open: bool,
    settings_appearance_open: bool,
}

impl EventEmitter<ContextDrawerEvent> for ContextDrawer {}

impl ContextDrawer {
    pub fn new(
        context: ContextHandles,
        preferences: Entity<PreferencesStore>,
        panes: Entity<PaneLayout>,
        host: Entity<ActiveDrawerHost>,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Self {
        let templates = crate::features::ui_templates::global(cx);
        cx.observe(&templates, |s, _, cx| s.sync_skin(cx)).detach();
        let explorer = context.explorer.clone();
        let prefs = preferences.clone();
        let fb_panes = panes.clone();
        let fb_host = host.clone();
        let files_browser = cx.new(|cx| FilesBrowser::new(explorer, prefs, fb_panes, fb_host, cx));
        cx.subscribe(&files_browser, |_, _, event: &FilesBrowserEvent, cx| {
            let FilesBrowserEvent::OpenFile(path) = event;
            cx.emit(ContextDrawerEvent::OpenFile(path.clone()));
        })
        .detach();
        let browser = cx.new(BrowserPane::new);
        cx.subscribe(&browser, |_, _, event: &BrowserPaneEvent, cx| {
            let BrowserPaneEvent::Close = event;
            cx.emit(ContextDrawerEvent::OpenFiles);
        })
        .detach();
        cx.observe(&panes, |s, panes, cx| {
            if !panes.read(cx).right().open {
                s.local_preview.clear(cx);
            }
        })
        .detach();
        cx.observe(&host, |s, _, cx| {
            s.local_preview.clear(cx);
            s.preview_crumbs_menu_open = false;
            cx.notify();
        })
        .detach();
        cx.observe(&context.docs, |_, _, cx| cx.notify()).detach();
        cx.observe(&context.explorer.read(cx).session().clone(), |_, _, cx| {
            cx.notify()
        })
        .detach();
        cx.observe(&context.cloud_screen, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&context.source_control, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&context.host_tools, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&preferences, |s, _, cx| {
            s.sync_skin(cx);
            cx.notify();
        })
        .detach();
        let machines = crate::features::cloud::global_machines(cx);
        cx.observe(&machines, |_, _, cx| cx.notify()).detach();
        cx.on_release(|drawer, cx| drawer.local_preview.clear(cx))
            .detach();
        let mut drawer = Self {
            local_preview: Default::default(),
            context,
            skin_retry: false,
            agent_shell: false,
            templates,
            files_browser,
            browser,
            preferences,
            panes,
            host,
            sessions: None,
            cloud_catalog: None,
            surface,
            collapsed_from_chip: false,
            actions_menu_open: false,
            preview_crumbs_menu_open: false,
            settings_appearance_open: false,
        };
        drawer.sync_skin(cx);
        drawer
    }

    /// Commit the same immutable snapshot to the parent and cached browser.
    /// Never move the active drop target while a file is in flight.
    fn sync_skin(&mut self, cx: &mut Context<Self>) {
        let choice = &self
            .preferences
            .read(cx)
            .state
            .experimental
            .workbench_template;
        let skin = self.templates.read(cx).skin(choice.as_deref());
        if std::sync::Arc::ptr_eq(&self.files_browser.read(cx).skin, &skin) {
            return;
        }
        if cx.has_active_drag() {
            if !self.skin_retry {
                self.skin_retry = true;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(100))
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        s.skin_retry = false;
                        s.sync_skin(cx);
                    });
                })
                .detach();
            }
            return;
        }
        self.files_browser.update(cx, |s, cx| {
            s.apply_skin(skin.clone(), cx);
        });
        self.browser.update(cx, |b, cx| {
            b.skin = skin;
            cx.notify();
        });
        self.sync_borrowed_views(cx);
        cx.notify();
    }

    pub fn clear_collapsing(&mut self, cx: &mut Context<Self>) {
        if self.collapsed_from_chip {
            self.collapsed_from_chip = false;
            cx.notify();
        }
    }

    pub fn open_url(&mut self, url: String, cx: &mut Context<Self>) {
        self.browser.update(cx, |b, cx| b.open(url, cx));
        cx.notify();
    }

    // Only style the borrowed instance currently mounted in the Agent
    // drawer. A switch to the Files shell must also clear every override.
    fn sync_borrowed_views(&self, cx: &mut App) {
        use po_ui_templates::surface::Region::*;
        let skin = self.files_browser.read(cx).skin.clone();
        let defaults = crate::features::ui_templates::official();
        let active = self.agent_shell.then_some(self.surface);
        let changed = |region| skin.layout(region) != defaults.layout(region);
        macro_rules! bind {
            ($owner:ident, $surface:ident, $enabled:expr) => {{
                let view = &self.context.$owner;
                let wanted = active == Some(Surface::$surface) && ($enabled);
                let current = &view.read(cx).drawer_skin;
                if wanted != current.is_some()
                    || current
                        .as_ref()
                        .is_some_and(|old| !std::sync::Arc::ptr_eq(old, &skin))
                {
                    view.update(cx, |s, cx| {
                        s.drawer_skin = wanted.then(|| skin.clone());
                        cx.notify();
                    });
                }
            }};
        }
        // Keep a page wallpaper visible underneath default tree rows too.
        bind!(
            explorer,
            Files,
            changed(FileTree) || skin.has_background(Files) || skin.has_background(Drawer)
        );
        bind!(source_control, Git, changed(Git) || changed(Record));
        bind!(
            cloud_history,
            CloudHistory,
            changed(History) || changed(Record)
        );
        bind!(host_tools, HostTools, changed(HostTools));
        bind!(cloud_screen, Screen, changed(Screen) || changed(Drawer));
        let reading_style = if active == Some(Surface::Preview) {
            skin.reading_style()
        } else {
            Default::default()
        };
        self.context
            .editor
            .update(cx, |editor, cx| editor.set_reading_style(reading_style, cx));
    }

    pub fn set_surface(&mut self, surface: Surface, agent_shell: bool, cx: &mut Context<Self>) {
        if self.surface != surface || self.agent_shell != agent_shell {
            if !agent_shell || surface != Surface::Screen {
                self.local_preview.clear(cx);
            }
            self.agent_shell = agent_shell;
            self.surface = surface;
            self.sync_borrowed_views(cx);
            self.actions_menu_open = false;
            self.preview_crumbs_menu_open = false;
            self.settings_appearance_open = false;
            cx.notify();
        }
    }

    pub fn set_appearance_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.settings_appearance_open != open {
            self.settings_appearance_open = open;
            cx.notify();
        }
    }

    pub fn set_sessions(
        &mut self,
        sessions: Entity<Sessions>,
        cloud_catalog: Entity<CloudCatalog>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(&sessions, |s, sessions, cx| {
            if !sessions.read(cx).active_machine().is_local() {
                s.local_preview.clear(cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe(&cloud_catalog, |_, _, cx| cx.notify()).detach();
        self.sessions = Some(sessions.downgrade());
        self.cloud_catalog = Some(cloud_catalog.clone());
        self.files_browser
            .update(cx, |fb, cx| fb.set_sessions(sessions, cloud_catalog, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn files_browser(&self) -> &Entity<FilesBrowser> {
        &self.files_browser
    }

    /// The drawer and the conversation sidebar share one ground.
    pub fn surface_bg(&self, cx: &App) -> Rgba {
        cx.palette().auxiliary()
    }

    pub(super) fn remote_device(&self, cx: &App) -> Option<String> {
        let sessions = self.sessions.as_ref()?.upgrade()?;
        let Machine::Remote(id) = sessions.read(cx).active_machine() else {
            return None;
        };
        Some(id)
    }
    pub(super) fn local_computer(&self, cx: &App) -> bool {
        self.host.read(cx).project.is_none()
            && self
                .sessions
                .as_ref()
                .and_then(WeakEntity::upgrade)
                .is_some_and(|s| s.read(cx).active_machine().is_local())
    }

    pub(super) fn screen_tab_available(&self, cx: &App) -> bool {
        self.local_computer(cx)
            || self.remote_device(cx).is_some()
            || (self.host.read(cx).project.is_some()
                && crate::features::flags::cloud_screen_enabled(&self.preferences, cx))
    }

    /// True once the Cloud Computer's desktop screen is activated and live.
    fn screen_live_available(&self, cx: &App) -> bool {
        !self.local_computer(cx)
            && self.screen_tab_available(cx)
            && self.context.cloud_screen.read(cx).entry_available(cx)
    }

    /// Projects the active computer's identity & busy state for the collapsed
    /// top-right drawer trigger so it matches the open drawer's leading logo.
    pub fn active_computer_badge(
        &self,
        hosted_override: Option<&str>,
        hosted_fallback: bool,
        cx: &App,
    ) -> ActiveComputerBadge {
        let resolved = self.resolve_computer_for(
            hosted_override.or(self.host.read(cx).project.as_deref()),
            hosted_fallback,
            cx,
        );
        ActiveComputerBadge {
            location: self.computer_location(&resolved, cx),
            key: resolved.key,
            identity: resolved.identity,
            busy: resolved.busy,
            hosted: resolved.hosted,
        }
    }

    /// Both drawer states follow the selected workspace, even while the
    /// explorer is loading or still holding a preview of the previous target.
    fn computer_location(&self, computer: &ResolvedComputer, cx: &App) -> (String, String) {
        use crate::app::active_context::WorkspaceTarget;
        let sessions = self.sessions.as_ref().and_then(WeakEntity::upgrade);
        let workspace = sessions
            .as_ref()
            .and_then(|s| s.read(cx).context().workspace());
        let machine = &computer.label;
        let sep = "›";
        match workspace {
            Some(WorkspaceTarget::Remote {
                device_id,
                folder_id,
            }) if computer.key == format!("remote:{device_id}") => {
                if let Some(catalog) = crate::features::hosts::current(cx)
                    && let Some(device) = catalog.other_device(device_id)
                    && let Some(folder) = device.shared_paths().find(|p| p.id == *folder_id)
                {
                    let label = if folder.is_home {
                        machine.clone()
                    } else {
                        format!("{machine} {sep} {}", device.path_label(folder))
                    };
                    let hint = catalog
                        .path_hint(device_id, folder_id)
                        .unwrap_or_else(|| label.clone());
                    return (label, hint);
                }
            }
            Some(WorkspaceTarget::Local(path)) if computer.key == "local" && path.is_absolute() => {
                let home = crate::platform::paths::home_dir();
                if path != &home
                    && let Some(name) = path.file_name()
                {
                    let hint = path
                        .strip_prefix(&home)
                        .map(|p| std::path::Path::new("~").join(p))
                        .unwrap_or_else(|_| path.clone());
                    return (
                        format!("{machine} {sep} {}", name.to_string_lossy()),
                        hint.display().to_string(),
                    );
                }
            }
            _ => {}
        }
        (machine.clone(), machine.clone())
    }

    fn resolve_computer(&self, cx: &App) -> ResolvedComputer {
        self.resolve_computer_for(self.host.read(cx).project.as_deref(), false, cx)
    }

    fn resolve_computer_for(
        &self,
        hosted_project: Option<&str>,
        hosted_fallback: bool,
        cx: &App,
    ) -> ResolvedComputer {
        let mut cloud_entries: Vec<(String, String, bool)> = self
            .cloud_catalog
            .as_ref()
            .map(|catalog| {
                let catalog = catalog.read(cx);
                let mut list = match &catalog.state {
                    CatalogState::Ready(entries) => entries.clone(),
                    _ => Vec::new(),
                };
                list.sort_by(|a, b| {
                    let at = catalog.activity.get(&a.id).copied().or(a.updated);
                    let bt = catalog.activity.get(&b.id).copied().or(b.updated);
                    bt.cmp(&at).then_with(|| a.name.cmp(&b.name))
                });
                list.into_iter()
                    .map(|e| (e.id, e.name, e.can_delete))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(pid) = hosted_project
            && !cloud_entries.iter().any(|(id, _, _)| id == pid)
        {
            cloud_entries.insert(
                0,
                (
                    pid.to_owned(),
                    tr("cloud.home.location.cloud").to_owned(),
                    false,
                ),
            );
        }
        let cloud_ids: Vec<&str> = cloud_entries.iter().map(|(id, _, _)| id.as_str()).collect();
        let sessions_entity = self.sessions.as_ref().and_then(WeakEntity::upgrade);
        let identities = if let Some(sessions) = &sessions_entity {
            sessions
                .read(cx)
                .library()
                .resolve_computer_identities(&cloud_ids)
        } else {
            crate::app::sessions::Library::default().resolve_computer_identities(&cloud_ids)
        };
        let screen = self.context.cloud_screen.read(cx);
        let screen_working = self.screen_live_available(cx)
            && screen.operator().is_some()
            && screen.state(cx) == ScreenState::Running;
        let explorer_session = self.context.explorer.read(cx).session().read(cx);
        let workspace_label = explorer_session
            .switching_target()
            .or_else(|| explorer_session.preview_target())
            .and_then(|t| t.display_name())
            .or_else(|| {
                explorer_session
                    .workspace()
                    .map(|ws| ws.name().to_owned())
                    .filter(|n| !n.trim().is_empty())
            })
            .unwrap_or_else(|| tr("puppytwo.inspector.files").to_owned());

        if let Some(sessions) = &sessions_entity
            && let Machine::Remote(device) = sessions.read(cx).active_machine()
        {
            let remote = crate::features::hosts::current(cx)
                .and_then(|catalog| catalog.other_device(&device).map(|d| (catalog, d)));
            let label = remote
                .map(|(catalog, device)| catalog.device_label(device))
                .unwrap_or_else(|| tr("hosts.settings.others").to_owned());
            let identity = crate::app::agent_sidebar::peer_identity(
                remote.map_or("", |(_, device)| device.platform.as_str()),
                &label,
            );
            return ResolvedComputer {
                key: format!("remote:{device}"),
                label,
                identity,
                busy: false,
                running: remote.is_some_and(|(catalog, d)| catalog.reachable(d, cx)),
                hosted: false,
                can_delete: false,
                workspace_label: remote
                    .and_then(|(_, host)| {
                        let (_, folder) =
                            sessions.read(cx).context().workspace()?.remote_target()?;
                        host.shared_paths()
                            .find(|p| p.id == folder)
                            .map(|p| host.path_label(p))
                    })
                    .unwrap_or_else(|| tr("puppytwo.inspector.files").to_owned()),
            };
        }
        if let Some(project_id) = hosted_project {
            let identity = identities
                .get(project_id)
                .cloned()
                .unwrap_or_else(ComputerIdentity::local_default);
            let (default_name, can_delete) = cloud_entries
                .iter()
                .find(|(id, _, _)| id == project_id)
                .map(|(_, name, can_delete)| (name.clone(), *can_delete))
                .unwrap_or_else(|| (tr("cloud.home.location.cloud").to_owned(), false));
            let label = identity
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or(default_name);
            let machine = Machine::Cloud(project_id.to_owned());
            let (busy, is_live) = sessions_entity
                .as_ref()
                .map(|sessions| {
                    let s = sessions.read(cx);
                    let busy = s
                        .library()
                        .cards
                        .iter()
                        .filter(|c| c.machine == machine)
                        .any(|c| s.card_busy(c));
                    (busy, s.is_cloud_live(project_id, cx))
                })
                .unwrap_or((false, true));
            return ResolvedComputer {
                key: project_id.to_owned(),
                label,
                identity,
                busy,
                running: is_live || screen_working,
                hosted: true,
                can_delete,
                workspace_label,
            };
        }

        if hosted_fallback {
            return ResolvedComputer {
                key: "cloud".into(),
                label: tr("cloud.home.location.cloud").to_owned(),
                identity: ComputerIdentity::cloud_deterministic("cloud"),
                busy: false,
                running: screen_working,
                hosted: true,
                can_delete: false,
                workspace_label,
            };
        }

        let local_identity = identities
            .get("local")
            .cloned()
            .unwrap_or_else(ComputerIdentity::local_default);
        let local_label = local_identity
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                tr(crate::platform::conventions::Conventions::current().this_computer_label_key)
                    .to_owned()
            });
        let busy = sessions_entity.as_ref().is_some_and(|sessions| {
            let s = sessions.read(cx);
            s.library()
                .cards
                .iter()
                .filter(|c| c.machine == Machine::Local)
                .any(|c| s.card_busy(c))
        });
        ResolvedComputer {
            key: "local".into(),
            label: local_label,
            identity: local_identity,
            busy,
            running: screen_working,
            hosted: false,
            can_delete: false,
            workspace_label,
        }
    }

    /// Workspace-relative path of the active or loading document in `Preview`.
    fn preview_path(&self, cx: &App) -> Option<PathBuf> {
        let docs = self.context.docs.read(cx);
        let relative = docs
            .loading_active_pane()
            .map(|(p, _)| p)
            .or_else(|| docs.opened().map(|(_, p)| p))?;
        (!relative.as_os_str().is_empty()).then(|| relative.to_path_buf())
    }
}

impl Render for ContextDrawer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Reserve the 1px leading seam column owned by `right-sash-divider` so
        // OS-native child views inside the drawer (HTML, Whiteboard, PDF, etc.)
        // never paint over the visible vertical divider on macOS or Windows.
        let seam_inset = px(metric::PEER_DIVIDER_WIDTH);
        let empty_remote = if let Some(sessions) =
            self.sessions.as_ref().and_then(WeakEntity::upgrade)
            && let Machine::Remote(_) = sessions.read(cx).active_machine()
            && sessions.read(cx).context().workspace().is_none()
        {
            let computer = self.resolve_computer(cx);
            Some(
                v_flex()
                    .size_full()
                    .pl(seam_inset)
                    .bg(self.surface_bg(cx))
                    .p(px(visuals::spacing().panel))
                    .gap(px(visuals::spacing().normal))
                    .child(computer.label)
                    .child(
                        div()
                            .text_size(px(theme::ty().left.content))
                            .text_color(cx.palette().muted)
                            .child(tr("puppytwo.inspector.files").to_owned()),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };
        if self.surface == Surface::HostTools {
            return v_flex()
                .size_full()
                .pl(seam_inset)
                .bg(self.surface_bg(cx))
                .child(self.context.host_tools.clone())
                .into_any_element();
        }
        use po_ui_templates::surface::{Region, Slot};
        let skin = self.files_browser.read(cx).skin.clone();
        let root = skin.root(Region::Drawer);
        let body = match self.surface {
            _ if self.surface != Surface::Screen && empty_remote.is_some() => {
                empty_remote.expect("checked empty machine")
            }
            Surface::Files => self.files_browser.clone().cached(fill()).into_any_element(),
            Surface::Preview => match self.preview_path(cx) {
                Some(relative) => self.render_preview(relative, cx),
                None => self.render_empty_preview(cx),
            },
            Surface::Browser => self.browser.clone().into_any_element(),
            Surface::Screen if self.local_computer(cx) => self.render_local_preview(cx),
            Surface::Screen => {
                if self.screen_live_available(cx)
                    || (self.screen_tab_available(cx)
                        && !self.context.cloud_screen.read(cx).has_target())
                {
                    self.context.cloud_screen.clone().into_any_element()
                } else if self.screen_tab_available(cx) {
                    self.render_screen_activation(cx)
                } else {
                    self.files_browser.clone().cached(fill()).into_any_element()
                }
            }
            Surface::Git => self
                .context
                .source_control
                .clone()
                .cached(fill())
                .into_any_element(),
            Surface::CloudHistory => self
                .context
                .cloud_history
                .clone()
                .cached(fill())
                .into_any_element(),
            Surface::ComputerSettings => self.render_computer_settings(cx),
            Surface::Agent | Surface::HostTools => self
                .context
                .explorer
                .clone()
                .cached(fill())
                .into_any_element(),
        };
        let frame = v_flex()
            .id("inspector-drawer")
            .debug_selector(|| "inspector-drawer".into())
            .size_full()
            .pl(seam_inset)
            .bg(self.surface_bg(cx))
            .relative()
            .overflow_hidden()
            .when(
                root.slot == Slot::Row && skin.regions.drawer_header.is_none(),
                |d| d.flex_row(),
            )
            .gap(px(root.gap_px() as f32))
            .children(skin.background(Region::Drawer));
        root.paint
            .without_background()
            .apply(frame, false)
            .children(self.render_frame(root, body, cx))
            .into_any_element()
    }
}
