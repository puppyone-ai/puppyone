//! A process-wide catalog of immutable sidebar, workbench and panel templates.
use super::settings::{LeftSidebarLayout, Preferences};
use crate::ui::appearance::ActiveAppearance as _;
use gpui::{App, AppContext as _, Context, Entity, Global};
use po_ui_templates::sidebar::View;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, LazyLock},
};

#[cfg(test)]
#[path = "../../../../../tests/regression/ui/integration/po_app/ui_templates/integration_tests.rs"]
mod integration_tests;
#[cfg(test)]
pub(crate) use integration_tests::{afterglow_skin, install_afterglow, soda_skin, studio_skin};
mod creative;
pub(crate) use creative::{
    QuitAfterAppearance, can_select as can_select_style, creative_window, finished_quitting,
    first_frame as creative_frame, menu as style_menu, open as open_creative,
    promote as promote_appearance, restore as restore_appearance, split_bounds as creative_bounds,
    wear as wear_style,
};
mod distribution;
#[cfg(test)]
#[path = "../../../../../tests/regression/ui/integration/po_app/ui_templates/legacy.rs"]
mod legacy;
mod load;
mod native;
#[cfg(feature = "native-ui-sdk")]
pub(crate) use native::Developer;
#[cfg(test)]
pub(crate) use native::{install_native_for_test, install_regions_for_test};

/// The native ADE chat, Home and computer drawer share one title treatment.
/// Respect the active conversation text scale rather than a sidebar caption size.
pub(crate) fn pane_title(t: &crate::theme::Theme) -> gpui::Div {
    use crate::theme::{self, visuals};
    use gpui::{FontWeight, div, prelude::*, px};
    let color = if visuals::components().pane_header.secondary {
        t.sidebar_text
    } else {
        t.text
    };
    div()
        .min_w_0()
        .truncate()
        .text_color(color)
        .text_size(px(theme::ty().left.content))
        .when_some(visuals::conversation(), |d, ty| {
            d.text_size(px(ty.content))
                .font_weight(FontWeight(ty.weight))
        })
}

pub(crate) fn inks(t: &crate::theme::Theme) -> po_ui_templates::native::Inks {
    po_ui_templates::native::Inks {
        dark: t.dark,
        primary: t.text,
        secondary: t.sidebar_text,
        muted: t.muted,
    }
}
pub(crate) use native::{DEVELOPER, RegionViews, reject as reject_developer_style};
pub(crate) fn developer_style_id() -> Option<&'static str> {
    Some(DEVELOPER.get()?.id)
}
pub(crate) fn developer_mode() -> bool {
    DEVELOPER.get().is_some()
}
pub(crate) fn creative_preview_bounds(cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
    if std::env::var_os("PUPPYONE_SAVED_APPEARANCE").is_some() {
        return None;
    }
    DEVELOPER.get()?.id.strip_prefix("creative-")?;
    creative_bounds(cx).map(|(preview, _)| preview)
}
mod parts;
mod presets;
pub(crate) use parts::{children, controls, decorate, group, label, viewport};
mod skin;
#[cfg(test)]
pub(crate) use skin::Program;
mod scene;
#[cfg(test)]
pub(crate) use scene::worker as template_worker;
pub(crate) use scene::{ActionHandler, draw as draw_scene};
pub(crate) use skin::{PaneHeaderStyle, Skin, Style, background, official, official_preview};
mod studio;
pub(crate) use studio::Status as AuthorStatus;
#[cfg(feature = "dev-capture")]
pub(crate) use studio::capture_native;
pub(crate) use studio::inspect_native;
#[cfg(test)]
mod watch;

/// The image and its layout travel in the same snapshot, also during drag.
#[derive(Debug, PartialEq)]
pub(crate) struct SidebarView {
    spec: View,
    pub artwork: Option<Arc<Artwork>>,
}

impl SidebarView {
    /// Arc shares the official grid template, including its header and path
    /// grouping. Never move a picker placed by an explicit third-party view.
    pub(crate) fn arc_dock(&self, prefs: &Preferences) -> bool {
        let exp = &prefs.experimental;
        exp.left_sidebar_layout == LeftSidebarLayout::Arc
            && exp.left_sidebar_template.is_none()
            && matches!(
                exp.workbench_template.as_deref(),
                None | Some("default" | "official")
            )
            && self
                .layout
                .contains(po_ui_templates::sidebar::Kind::ComputerGrid)
    }

    pub(crate) fn groups_by_path(&self) -> bool {
        self.machine_header
            .as_ref()
            .is_some_and(|h| h.group_by_path)
    }
}

impl std::ops::Deref for SidebarView {
    type Target = View;
    fn deref(&self) -> &View {
        &self.spec
    }
}

/// Reuse one decoded texture across views in a package and JSON-only edits.
#[derive(Debug, PartialEq)]
pub(crate) struct Artwork {
    bytes: Vec<u8>,
    pub image: Arc<gpui::RenderImage>,
}

type Views = BTreeMap<String, Arc<SidebarView>>;

fn builtin(id: &str) -> Option<&'static Arc<SidebarView>> {
    static VIEWS: LazyLock<Views> = LazyLock::new(|| {
        native::default_bundle()
            .expect("compiled Default sidebar")
            .sidebar
            .into_iter()
            .map(|(id, spec)| {
                (
                    id,
                    Arc::new(SidebarView {
                        spec,
                        artwork: None,
                    }),
                )
            })
            .collect()
    });
    VIEWS.get(id)
}

fn official_id(layout: LeftSidebarLayout) -> &'static str {
    match layout {
        LeftSidebarLayout::ComputerGrid | LeftSidebarLayout::Arc => "computer_grid",
        LeftSidebarLayout::ComputerRail => "computer_rail",
        LeftSidebarLayout::Tree => "tree",
        LeftSidebarLayout::MachineSections => "machine_sections",
        LeftSidebarLayout::TwoLine => "two_line",
    }
}

#[derive(Clone, Default, PartialEq)]
struct Catalog {
    bundles: BTreeMap<String, skin::Installed>,
    packages: BTreeMap<String, Views>,
    errors: BTreeMap<String, String>,
}

#[derive(Default)]
pub struct TemplateStore {
    catalog: Catalog,
    creative: creative::Library,
    sources: std::collections::BTreeSet<String>,
    author: Option<String>,
    dark: bool,
    studio: studio::Studio,
    error: Option<String>,
    view_error: Option<String>,
    _monitor: Option<gpui::Task<()>>,
    scanned: bool,
}
struct Handle(Entity<TemplateStore>);
impl Global for Handle {}

#[cfg(test)]
pub(crate) fn install_bundled_for_test(cx: &mut App) {
    global(cx).update(cx, |s, cx| {
        s.catalog = native::catalog().unwrap();
        s.register_themes();
        cx.notify();
    });
}

#[cfg(test)]
pub(crate) fn install_for_test(cx: &mut App, root: &std::path::Path) {
    global(cx).update(cx, |s, cx| {
        s.catalog = watch::Revision::default()
            .refresh(root, &s.catalog)
            .unwrap()
            .unwrap();
        s.register_themes();
        cx.notify();
    });
}

#[cfg(feature = "dev-capture")]
pub(crate) fn settled(cx: &App) -> bool {
    cx.try_global::<Handle>()
        .is_none_or(|h| h.0.read(cx).scanned)
}
/// Resolve geometry from the chosen style even when it has no colour theme.
pub(crate) fn selected_visuals(
    prefs: &Preferences,
    dark: bool,
    cx: &App,
) -> po_theme::visuals::ResolvedVisuals {
    if prefs.workspace_view != super::settings::WorkspaceView::Agent {
        return skin::reference(dark).visuals.clone();
    }
    let store = cx.try_global::<Handle>().map(|h| h.0.read(cx));
    let choice =
        store.and_then(|s| s.workbench_choice(prefs.experimental.workbench_template.as_deref()));
    store
        .and_then(|s| s.catalog.bundles.get(choice?))
        .map(|bundle| bundle.appearance(dark).visuals.clone())
        .unwrap_or_else(|| skin::reference(dark).visuals.clone())
}

/// Files keeps its own appearance when an Agent style is selected.
pub(crate) fn selected_theme(prefs: &Preferences, cx: &App) -> Option<String> {
    if prefs.workspace_view != super::settings::WorkspaceView::Agent {
        return None;
    }
    let store = cx.try_global::<Handle>()?.0.read(cx);
    if let Some(preview) = &store.creative.preview
        && preview.style == creative::current(prefs)
        && !developer_mode()
    {
        return Some(preview.family.id.clone());
    }
    let id = store.workbench_choice(prefs.experimental.workbench_template.as_deref())?;
    store
        .catalog
        .bundles
        .get(id)?
        .family
        .as_ref()
        .map(|f| f.id.clone())
}

pub fn global(cx: &mut App) -> Entity<TemplateStore> {
    if let Some(handle) = cx.try_global::<Handle>() {
        return handle.0.clone();
    }
    let store = cx.new(|cx| TemplateStore {
        dark: cx.is_dark(),
        ..Default::default()
    });
    cx.set_global(Handle(store.clone()));
    if !cfg!(test) {
        store.update(cx, |store, cx| {
            // Resolve the installed binary's own functions, never a package
            // with the same id in a user-writable directory.
            match native::catalog() {
                Ok(catalog) => {
                    store.catalog = catalog;
                    store.register_themes();
                }
                Err(e) if native::DEVELOPER.get().is_some() => native::reject(&e),
                Err(e) => store.error = Some(e),
            }
            store.scanned = true;
            if let Some(style) = native::DEVELOPER.get() {
                store.author = Some(style.id.into());
            } else {
                store.refresh_sources(cx);
            }
        });
    }
    store
}

/// Follow the already resolved native appearance, including system changes.
pub(crate) fn sync_appearance(cx: &mut App) {
    let Some(handle) = cx.try_global::<Handle>() else {
        return;
    };
    let store = handle.0.clone();
    let dark = cx.is_dark();
    if store.read(cx).dark != dark {
        store.update(cx, |store, cx| {
            store.dark = dark;
            cx.notify();
        });
    }
}

use crate::platform::paths::appearance_dir;

impl TemplateStore {
    fn register_themes(&self) {
        let families = self
            .catalog
            .bundles
            .values()
            .filter_map(|b| b.family.clone())
            .chain(self.creative.preview.as_ref().map(|p| p.family.clone()))
            .collect();
        crate::theme::set_installed(families);
    }

    fn views(&self, id: &str) -> Option<&Views> {
        if self.dark
            && let Some((views, _)) = self.catalog.bundles.get(id).and_then(|b| b.dark.as_ref())
        {
            return Some(views);
        }
        self.catalog.packages.get(id)
    }
    /// Match the style picker, including sidebar-only packages and the
    /// built-in fallback for a style that is no longer installed.
    pub(crate) fn uses_default_style(&self, prefs: &Preferences) -> bool {
        let exp = &prefs.experimental;
        let selected = exp.workbench_template.as_deref().or_else(|| {
            exp.left_sidebar_template
                .as_ref()
                .map(|(id, _)| id.as_str())
        });
        self.workbench_choice(selected).is_none_or(|id| {
            id == "default" || (!self.catalog.bundles.contains_key(id) && self.views(id).is_none())
        })
    }

    /// A missing style inherits the built-in grid, including its window chrome.
    /// Custom sidebar templates keep their own picker placement.
    pub(crate) fn uses_default_grid(&self, prefs: &Preferences) -> bool {
        let exp = &prefs.experimental;
        exp.left_sidebar_layout == LeftSidebarLayout::ComputerGrid
            && exp.left_sidebar_template.is_none()
            && self
                .views("default")
                .and_then(|views| views.get("computer_grid"))
                .or_else(|| builtin("computer_grid"))
                .is_some_and(|grid| {
                    // A personal copy re-installs the same view in a new Arc.
                    // Preserve its title bar until the sidebar itself changes.
                    let resolved = self.resolve(prefs);
                    Arc::ptr_eq(grid, &resolved) || grid == &resolved
                })
    }

    pub(crate) fn resolve(&self, prefs: &Preferences) -> Arc<SidebarView> {
        let exp = &prefs.experimental;
        // Explicit sidebar selection is a user preference. A developer
        // window ignores a sidebar belonging to the previous style.
        let selected = self.workbench_choice(exp.workbench_template.as_deref());
        let trying_preset = self
            .creative
            .preview
            .as_ref()
            .is_some_and(|p| p.style == creative::current(prefs) && p.base != p.style);
        if !self.previewing_layout()
            && !trying_preset
            && let Some(view) = exp
                .left_sidebar_template
                .as_ref()
                .and_then(|(package, id)| {
                    self.views(package)
                        .and_then(|views| views.get(id))
                        .or_else(|| builtin(id))
                })
        {
            return view.clone();
        }
        let layout = official_id(exp.left_sidebar_layout);
        if let Some(views) = selected.and_then(|id| self.views(id)) {
            if trying_preset
                && selected != Some("default")
                && let Some((_, first)) = views.first_key_value()
            {
                return first.clone();
            }
            if let Some(view) = views.get(layout) {
                return view.clone();
            }
            if views.len() == 1 {
                return views.first_key_value().unwrap().1.clone();
            }
        }
        self.views("default")
            .and_then(|views| views.get(layout))
            .or_else(|| builtin(layout))
            .or_else(|| builtin("computer_grid"))
            .expect("compiled Default grid")
            .clone()
    }
    /// Existing preferences retain their labels and persisted values. New
    /// template ids choose the same sub-options by capability.
    pub fn settings_layout(&self, prefs: &Preferences) -> LeftSidebarLayout {
        use po_ui_templates::sidebar::{Kind, Rows, Source};
        let view = self.resolve(prefs);
        match view.source {
            Source::SelectedMachine if view.layout.contains(Kind::ComputerRail) => {
                LeftSidebarLayout::ComputerRail
            }
            Source::SelectedMachine if view.arc_dock(prefs) => LeftSidebarLayout::Arc,
            Source::SelectedMachine => LeftSidebarLayout::ComputerGrid,
            Source::MachineTree => LeftSidebarLayout::Tree,
            Source::MachineSections if view.rows == Rows::TwoLine => LeftSidebarLayout::TwoLine,
            Source::MachineSections => LeftSidebarLayout::MachineSections,
        }
    }
    #[cfg(test)]
    pub fn choices(&self) -> Vec<(String, String)> {
        self.catalog
            .packages
            .iter()
            .flat_map(|(id, views)| views.keys().map(move |name| (id.clone(), name.clone())))
            .collect()
    }
    pub(crate) fn view_failure(&mut self, message: Option<String>, cx: &mut Context<Self>) {
        if self.view_error != message {
            self.view_error = message;
            cx.notify();
        }
    }
    pub fn diagnostic(&self) -> Option<&str> {
        self.view_error.as_deref().or_else(|| {
            self.error
                .as_deref()
                .or_else(|| self.catalog.errors.values().next().map(String::as_str))
        })
    }
    pub fn open_directory(&mut self, cx: &mut Context<Self>) {
        self.open_folder(appearance_dir().join("styles"), cx);
    }
    fn open_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async move {
            load::root_dir(&path)?;
            crate::platform::desktop::open_directory(&path).map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            if let Err(error) = task.await {
                let _ = this.update(cx, |store, cx| {
                    store.error = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn refresh_sources(&mut self, cx: &mut Context<Self>) {
        let root = appearance_dir();
        self._monitor = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    distribution::prepare_sources(&root)?;
                    Ok::<_, std::io::Error>((
                        distribution::names(&root.join("styles")),
                        creative::read_saved(&root),
                    ))
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                match result {
                    Ok((ids, styles)) => {
                        store.sources.extend(ids);
                        for item in styles {
                            store.keep_creative(item);
                        }
                        store.register_themes();
                    }
                    Err(e) => store.error = Some(e.to_string()),
                }
                store.sources_loaded(cx);
                cx.notify();
            });
        }));
    }
    #[cfg(test)]
    pub(crate) fn watch_directory(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self._monitor = Some(cx.spawn(async move |this, cx| {
            let mut revision = watch::Revision::default();
            let mut previous = Catalog::default();
            let root = path.parent().unwrap().to_owned();
            let init = root.clone();
            let installation_error = cx
                .background_spawn(async move {
                    let legacy = crate::platform::paths::config_dir();
                    let migrate = std::env::var_os("PUPPYONE_APPEARANCE_DIR").is_none();
                    distribution::install(&init, migrate.then_some(legacy.as_path()))
                        .err()
                        .map(|e| e.to_string())
                })
                .await;
            let mut sources = std::collections::BTreeSet::new();
            loop {
                let (next_revision, last, next_sources, result) = cx
                    .background_spawn({
                        let path = path.clone();
                        let root = root.clone();
                        async move {
                            let listed = distribution::names(&root.join("styles"));
                            if listed != sources {
                                revision = watch::Revision::default();
                            }
                            let result = revision.refresh(&path, &previous).map(|catalog| {
                                catalog.map(|mut c| {
                                    // Removing a source folder hides its managed output. Standalone
                                    // data-only installs do not require source code.
                                    let keep = |id: &String| {
                                        listed.contains(id)
                                            || !path.join(id).join(".puppyone-local").is_file()
                                    };
                                    c.bundles.retain(|id, _| keep(id));
                                    c.packages.retain(|id, _| keep(id));
                                    c
                                })
                            });
                            (revision, previous, listed, result)
                        }
                    })
                    .await;
                revision = next_revision;
                previous = last;
                sources = next_sources;
                if let Some(update) = result.transpose() {
                    let error = match update {
                        Ok(next) => {
                            previous = next;
                            installation_error.clone()
                        }
                        Err(message) => {
                            revision = watch::Revision::default();
                            Some(message)
                        }
                    };
                    if this
                        .update(cx, |s, cx| {
                            if !s.scanned
                                || s.installed() != &previous
                                || s.error != error
                                || s.sources != sources
                            {
                                s.scanned = true;
                                s.sources = sources.clone();
                                s.replace_installed(previous.clone());
                                s.error = error;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(900))
                    .await;
            }
        }));
    }
}
