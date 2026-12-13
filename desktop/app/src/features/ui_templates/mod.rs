//! A process-wide catalog of immutable sidebar, workbench and panel templates.
use super::settings::{LeftSidebarLayout, Preferences};
use crate::ui::appearance::ActiveAppearance as _;
use gpui::{App, AppContext as _, Context, Entity, Global};
use po_ui_templates::sidebar::View;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, LazyLock},
    time::Duration,
};

#[cfg(test)]
mod integration_tests;
#[cfg(test)]
pub(crate) use integration_tests::{afterglow_skin, install_afterglow, studio_skin};
mod load;
mod parts;
mod presets;
pub(crate) use parts::{children, controls, decorate, group, label, viewport};
mod skin;
pub(crate) use skin::Program;
mod scene;
pub(crate) use scene::{ActionHandler, draw as draw_scene, worker as template_worker};
pub(crate) use skin::{Skin, Style, background, official};
mod studio;
pub(crate) use studio::Status as AuthorStatus;
mod watch;

/// The image and its layout travel in the same snapshot, also during drag.
#[derive(Debug, PartialEq)]
pub(crate) struct SidebarView {
    spec: View,
    pub artwork: Option<Arc<Artwork>>,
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
        macro_rules! view {
            ($name:literal) => {{
                let bytes = include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../assets/ui-templates/official/agent_sidebar/",
                    $name,
                    ".json"
                ));
                (
                    $name.to_owned(),
                    Arc::new(SidebarView {
                        spec: po_ui_templates::package::decode(bytes, None)
                            .expect("invalid embedded sidebar data"),
                        artwork: None,
                    }),
                )
            }};
        }
        BTreeMap::from([
            view!("computer_grid"),
            view!("computer_rail"),
            view!("tree"),
            view!("machine_sections"),
            view!("two_line"),
        ])
    });
    VIEWS.get(id)
}

fn official_id(layout: LeftSidebarLayout) -> &'static str {
    match layout {
        LeftSidebarLayout::ComputerGrid => "computer_grid",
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
/// Files keeps its own appearance when an Agent style is selected.
pub(crate) fn selected_theme(prefs: &Preferences, cx: &App) -> Option<String> {
    if prefs.workspace_view != super::settings::WorkspaceView::Agent {
        return None;
    }
    let store = cx.try_global::<Handle>()?.0.read(cx);
    let id = if store.studio.previewing()
        && store
            .catalog
            .bundles
            .get(studio::ID)
            .is_some_and(|b| b.themed)
    {
        studio::ID
    } else {
        prefs.experimental.workbench_template.as_deref()?
    };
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
        store.update(cx, |store, cx| store.watch_directory(directory(), cx));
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

fn directory() -> PathBuf {
    crate::platform::paths::config_dir().join("ui-templates")
}

impl TemplateStore {
    fn register_themes(&self) {
        let families = self
            .catalog
            .bundles
            .values()
            .filter_map(|b| b.family.clone())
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
    pub(crate) fn resolve(&self, prefs: &Preferences) -> Arc<SidebarView> {
        if self.studio.previewing()
            && let Some((_, view)) = self.draft_sidebar(prefs)
        {
            return view.clone();
        }
        let exp = &prefs.experimental;
        let official = if let Some((package, id)) = &exp.left_sidebar_template {
            if let Some(view) = self.views(package).and_then(|views| views.get(id)) {
                return view.clone();
            }
            id.as_str()
        } else {
            official_id(exp.left_sidebar_layout)
        };
        builtin(official)
            .or_else(|| builtin("computer_grid"))
            .expect("embedded grid")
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
        let task = cx.background_spawn(async {
            let path = directory();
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

    pub(crate) fn watch_directory(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self._monitor = Some(cx.spawn(async move |this, cx| {
            let mut revision = watch::Revision::default();
            let mut previous = Catalog::default();
            let shipped = cx.background_spawn(async { presets::catalog() }).await;
            loop {
                let (next_revision, last, result) = cx
                    .background_spawn({
                        let path = path.clone();
                        async move {
                            let result = revision.refresh(&path, &previous);
                            (revision, previous, result)
                        }
                    })
                    .await;
                revision = next_revision;
                previous = last;
                if let Some(update) = result.transpose() {
                    let error = match update {
                        Ok(next) => {
                            previous = next;
                            if let Ok(defaults) = &shipped {
                                presets::add_missing(&mut previous, defaults);
                            }
                            shipped.as_ref().err().cloned()
                        }
                        Err(message) => {
                            revision = watch::Revision::default();
                            if let Ok(defaults) = &shipped {
                                presets::add_missing(&mut previous, defaults);
                            }
                            Some(message)
                        }
                    };
                    if this
                        .update(cx, |s, cx| {
                            if !s.scanned || s.catalog != previous || s.error != error {
                                s.scanned = true;
                                s.catalog = previous.clone();
                                s.register_themes();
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
                    .timer(Duration::from_millis(900))
                    .await;
            }
        }));
    }
}
