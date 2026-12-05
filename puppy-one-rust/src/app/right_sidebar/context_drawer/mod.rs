//! Outer right-sidebar Context Drawer for ADE View (`WorkspaceView::Agent`),
//! split into cohesive submodules (`header`, `preview_bar`, `computer_settings`).
mod computer_settings;
mod header;
mod preview_bar;

use super::{
    Surface,
    browser::{BrowserPane, BrowserPaneEvent},
    files_browser::{FilesBrowser, FilesBrowserEvent},
};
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
    OpenHistory,
    OpenComputerSettings,
    OpenCloudComputerSettings,
    OpenProjectSettings,
    BackUpToCloud,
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
    workspace_label: String,
}

/// Dedicated outer right-drawer view for `WorkspaceView::Agent` (ADE View).
pub(super) struct ContextDrawer {
    context: ContextHandles,
    files_browser: Entity<FilesBrowser>,
    browser: Entity<BrowserPane>,
    preferences: Entity<PreferencesStore>,
    sessions: Option<WeakEntity<Sessions>>,
    cloud_catalog: Option<Entity<CloudCatalog>>,
    surface: Surface,
    hosted_project: Option<String>,
    actions_menu_open: bool,
    preview_crumbs_menu_open: bool,
}

impl EventEmitter<ContextDrawerEvent> for ContextDrawer {}

impl ContextDrawer {
    pub fn new(
        context: ContextHandles,
        preferences: Entity<PreferencesStore>,
        panes: Entity<PaneLayout>,
        surface: Surface,
        cx: &mut Context<Self>,
    ) -> Self {
        let explorer = context.explorer.clone();
        let prefs = preferences.clone();
        let files_browser = cx.new(|cx| FilesBrowser::new(explorer, prefs, panes, cx));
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
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        let machines = crate::features::cloud::global_machines(cx);
        cx.observe(&machines, |_, _, cx| cx.notify()).detach();
        Self {
            context,
            files_browser,
            browser,
            preferences,
            sessions: None,
            cloud_catalog: None,
            surface,
            hosted_project: None,
            actions_menu_open: false,
            preview_crumbs_menu_open: false,
        }
    }

    pub fn open_url(&mut self, url: String, cx: &mut Context<Self>) {
        self.browser.update(cx, |b, cx| b.open(url, cx));
        cx.notify();
    }

    pub fn set_surface(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if self.surface != surface {
            self.surface = surface;
            self.actions_menu_open = false;
            self.preview_crumbs_menu_open = false;
            cx.notify();
        }
    }

    pub fn set_hosted_project(&mut self, hosted_project: Option<String>, cx: &mut Context<Self>) {
        if self.hosted_project != hosted_project {
            self.hosted_project = hosted_project.clone();
            self.files_browser
                .update(cx, |fb, cx| fb.set_hosted_project(hosted_project, cx));
            cx.notify();
        }
    }

    pub fn set_sessions(
        &mut self,
        sessions: Entity<Sessions>,
        cloud_catalog: Entity<CloudCatalog>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(&sessions, |_, _, cx| cx.notify()).detach();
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

    /// Background ground for the ADE View Context Drawer: matches the editor
    /// `canvas` across every resource tab so the drawer reads as a quiet peer
    /// pane rather than a shaded sidebar.
    pub fn surface_bg(&self, cx: &App) -> Rgba {
        cx.palette().canvas
    }

    /// `Screen` is shown in the Right Sidebar only for Cloud Computers that
    /// have a Screen installed/available — never for local computers.
    fn screen_available(&self, cx: &App) -> bool {
        self.hosted_project.is_some() && self.context.cloud_screen.read(cx).entry_available(cx)
    }

    fn resolve_computer(&self, cx: &App) -> ResolvedComputer {
        let mut cloud_entries: Vec<(String, String)> = self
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
                list.into_iter().map(|e| (e.id, e.name)).collect()
            })
            .unwrap_or_default();
        if let Some(pid) = &self.hosted_project
            && !cloud_entries.iter().any(|(id, _)| id == pid)
        {
            cloud_entries.insert(0, (pid.clone(), tr("cloud.home.location.cloud").to_owned()));
        }
        let cloud_ids: Vec<&str> = cloud_entries.iter().map(|(id, _)| id.as_str()).collect();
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
        let screen_working = self.screen_available(cx)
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

        if let Some(project_id) = &self.hosted_project {
            let identity = identities
                .get(project_id)
                .cloned()
                .unwrap_or_else(ComputerIdentity::local_default);
            let default_name = cloud_entries
                .iter()
                .find(|(id, _)| id == project_id)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| tr("cloud.home.location.cloud").to_owned());
            let label = identity
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or(default_name);
            let machine = Machine::Cloud(project_id.clone());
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
                key: project_id.clone(),
                label,
                identity,
                busy,
                running: is_live || screen_working,
                hosted: true,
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
        let busy = sessions_entity
            .as_ref()
            .is_some_and(|sessions| {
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
            workspace_label,
        }
    }

    /// Active document's workspace-relative path for the unified Row 2
    /// breadcrumb path bar above the opened preview inside `Files`.
    fn preview_relative_path(&self, cx: &App) -> Option<PathBuf> {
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
        if self.surface == Surface::HostTools {
            return v_flex()
                .size_full()
                .pl(seam_inset)
                .bg(self.surface_bg(cx))
                .child(self.context.host_tools.clone())
                .into_any_element();
        }
        let body = match self.surface {
            Surface::Files => self.files_browser.clone().cached(fill()).into_any_element(),
            Surface::Preview => match self.preview_relative_path(cx) {
                Some(relative) => v_flex()
                    .size_full()
                    .bg(cx.palette().canvas)
                    .child(self.render_preview_path(relative, cx))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(self.context.editor.clone()),
                    )
                    .into_any_element(),
                None => self.render_empty_preview(cx),
            },
            Surface::Browser => self.browser.clone().into_any_element(),
            Surface::Screen => {
                if self.screen_available(cx) {
                    self.context.cloud_screen.clone().into_any_element()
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
        v_flex()
            .id("inspector-drawer")
            .debug_selector(|| "inspector-drawer".into())
            .size_full()
            .pl(seam_inset)
            .bg(self.surface_bg(cx))
            .child(self.render_header(cx))
            .child(div().relative().flex_1().min_h_0().w_full().child(body))
            .into_any_element()
    }
}
