//! Local authoring is started explicitly, never by the package watcher.
//! Only the immutable, validated result goes back through the normal loader.
#[cfg(all(test, feature = "native-probes"))]
#[path = "../../../../../../tests/regression/ui/native/po_app/ui_templates/studio/e2e_native_tests.rs"]
mod e2e_native_tests;
#[cfg(test)]
#[path = "../../../../../../tests/regression/ui/integration/po_app/ui_templates/studio/integration_tests.rs"]
mod integration_tests;
pub(super) mod workspace;
use super::{Catalog, distribution, Preferences, SidebarView, TemplateStore, official_id};
use crate::{
    features::settings::PreferencesStore,
    platform::{desktop, template_tools},
};
use gpui::{AppContext as _, Context, Entity, Task};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
#[cfg(test)]
pub(crate) use workspace::ID;
use workspace::Workspace;

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(crate) enum Status {
    #[default]
    Idle,
    Preparing,
    Building,
    Live,
    Failed,
    Missing,
    Installing,
}
#[derive(Default)]
pub(super) struct Studio {
    status: Status,
    preview: bool,
    base: Option<Catalog>,
    trial: Option<workspace::Trial>,
    error: Option<String>,
    session: Option<Session>,
}
impl Studio {
    pub(super) fn previewing(&self) -> bool {
        self.preview
    }
}
struct Session {
    cancel: Arc<AtomicBool>,
    _job: Task<()>,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl TemplateStore {
    pub(crate) fn author_status(&self) -> (Status, Option<&str>, bool) {
        (
            self.studio.status,
            self.studio.error.as_deref(),
            self.studio.session.is_some(),
        )
    }

    pub(crate) fn author_id<'a>(&'a self, prefs: &'a Preferences) -> &'a str {
        self.author
            .as_deref()
            .or_else(|| {
                prefs
                    .experimental
                    .workbench_template
                    .as_deref()
                    .or_else(|| {
                        prefs
                            .experimental
                            .left_sidebar_template
                            .as_ref()
                            .map(|p| p.0.as_str())
                    })
                    .filter(|id| self.sources.contains(*id))
            })
            .unwrap_or("default")
    }
    fn target(&self) -> &str {
        self.author.as_deref().unwrap_or("default")
    }
    pub(crate) fn bundled_ids() -> impl Iterator<Item = &'static str> {
        env!("PUPPYONE_BUNDLED_STYLES").split(',')
    }
    pub(crate) fn author_path(id: &str) -> std::path::PathBuf {
        Workspace::current(id).source()
    }
    pub(crate) fn source_ids(&self) -> impl Iterator<Item = &String> {
        self.sources.iter()
    }
    pub(crate) fn select_author(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if id.as_ref().is_some_and(|s| !distribution::valid(s)) {
            return;
        }
        self.stop_preview(cx);
        self.author = id;
        cx.notify();
    }

    pub(crate) fn new_style(&mut self, cx: &mut Context<Self>) {
        self.stop_preview(cx);
        let task = cx.background_spawn(async move {
            for n in 1..=1000 {
                let id = if n == 1 {
                    "my-style".into()
                } else {
                    format!("my-style-{n}")
                };
                let w = Workspace::current(&id);
                if w.source().symlink_metadata().is_err() && w.output().symlink_metadata().is_err()
                {
                    w.create()?;
                    return Ok(id);
                }
            }
            Err("Too many styles".to_string())
        });
        self.studio.status = Status::Preparing;
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |store, cx| {
                match result {
                    Ok(id) => {
                        store.sources.insert(id.clone());
                        store.select_author(Some(id), cx);
                    }
                    Err(error) => {
                        store.studio.error = Some(error);
                        store.studio.status = Status::Failed;
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn restore_style(&mut self, id: String, cx: &mut Context<Self>) {
        self.select_author(Some(id.clone()), cx);
        let task = cx
            .background_spawn(async move { distribution::restore(&super::appearance_dir(), &id) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |store, cx| {
                store.studio.error = result.err().map(|e| e.to_string());
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn installed(&self) -> &Catalog {
        self.studio.base.as_ref().unwrap_or(&self.catalog)
    }

    pub(super) fn replace_installed(&mut self, mut next: Catalog) {
        if let Some(trial) = &self.studio.trial {
            self.studio.base = Some(next.clone());
            let id = self.target();
            next.packages.remove(id);
            next.errors.remove(id);
            next.bundles.extend(trial.catalog.bundles.clone());
            next.packages.extend(trial.catalog.packages.clone());
        }
        self.catalog = next;
        self.register_themes();
    }

    /// Preview the same combination that Apply persists. A previous root
    /// can hide a sidebar-only draft. Standalone panels own neither selector.
    pub(super) fn previewing_layout(&self) -> bool {
        self.studio.previewing()
            && (self
                .catalog
                .bundles
                .get(self.target())
                .is_some_and(|b| b.themed)
                || self
                    .views(self.target())
                    .is_some_and(|views| !views.is_empty()))
    }

    pub(super) fn workbench_choice<'a>(&'a self, selected: Option<&'a str>) -> Option<&'a str> {
        if self.previewing_layout() {
            return Some(self.target());
        }
        match selected {
            Some("official") => None,
            None if self.catalog.bundles.contains_key("default") => Some("default"),
            other => other,
        }
    }

    pub(super) fn draft_sidebar(
        &self,
        prefs: &Preferences,
    ) -> Option<(&String, &Arc<SidebarView>)> {
        let views = self.views(self.target())?;
        let exp = &prefs.experimental;
        let id = exp
            .left_sidebar_template
            .as_ref()
            .map(|(_, id)| id.as_str())
            .unwrap_or_else(|| official_id(exp.left_sidebar_layout));
        views.get_key_value(id).or_else(|| views.first_key_value())
    }

    pub(crate) fn open_style(&mut self, id: &str, cx: &mut Context<Self>) {
        self.show_source(Workspace::current(id), false, cx);
    }
    pub(crate) fn open_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        self.show_source(Workspace::current(id), true, cx);
    }
    fn show_source(&mut self, workspace: Workspace, theme: bool, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async move {
            if theme {
                desktop::reveal(&workspace.theme_source()?).map_err(|e| e.to_string())
            } else {
                desktop::open_directory(&workspace.prepare()?).map_err(|e| e.to_string())
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |store, cx| {
                store.studio.error = result.err();
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn stop_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(base) = self.studio.base.take() {
            self.catalog = base;
            self.register_themes();
        }
        self.studio = Studio::default();
        cx.notify();
    }

    pub(crate) fn save_preview(
        &mut self,
        prefs: &Entity<PreferencesStore>,
        cx: &mut Context<Self>,
    ) {
        if self.studio.status != Status::Live {
            return;
        }
        let Some(trial) = self.studio.trial.take() else {
            return;
        };
        let id = self.target().to_string();
        let workbench = self.catalog.bundles.get(&id).is_some_and(|b| b.themed);
        let sidebar = self
            .draft_sidebar(&prefs.read(cx).state)
            .map(|(name, _)| (id.clone(), name.clone()));
        let prefs = prefs.clone();
        self.studio.session.take();
        let folder = Workspace::current(&id);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        self.studio.status = Status::Building;
        let job = cx.spawn(async move |this, cx| {
            let (result, trial) = cx
                .background_spawn(async move { (folder.apply(&trial, &flag), trial) })
                .await;
            let _ = this.update(cx, |store, cx| {
                store.studio.session = None;
                if let Err(error) = result {
                    store.stop_preview(cx);
                    store.studio.error = Some(error);
                    store.studio.status = Status::Failed;
                    return;
                }
                let mut next = store.installed().clone();
                next.packages.remove(&id);
                next.errors.remove(&id);
                next.bundles.extend(trial.catalog.bundles);
                next.packages.extend(trial.catalog.packages);
                store.studio = Studio::default();
                store.replace_installed(next);
                prefs.update(cx, |p, cx| {
                    p.change(
                        |p| {
                            if workbench || sidebar.is_some() {
                                p.experimental.workbench_template = workbench.then(|| id.clone());
                                p.experimental.left_sidebar_template = sidebar;
                            }
                        },
                        cx,
                    )
                });
                cx.notify();
            });
        });
        self.studio.session = Some(Session { cancel, _job: job });
        cx.notify();
    }

    pub(crate) fn install_tools(&mut self, cx: &mut Context<Self>) {
        if self.studio.status != Status::Missing {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let job = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    template_tools::install(&Workspace::current("default").cache, &flag)
                })
                .await;
            let _ = this.update(cx, |store, cx| {
                store.studio.status = if result.is_ok() {
                    Status::Idle
                } else {
                    Status::Missing
                };
                store.studio.error = result.err();
                store.studio.session = None;
                cx.notify();
            });
        });
        self.studio = Studio {
            status: Status::Installing,
            session: Some(Session { cancel, _job: job }),
            ..Default::default()
        };
        cx.notify();
    }

    pub(crate) fn start_preview(&mut self, cx: &mut Context<Self>) {
        self.start_in(Workspace::current(self.target()), cx);
    }

    fn start_in(&mut self, folder: Workspace, cx: &mut Context<Self>) {
        if self.studio.session.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let job = cx.spawn(async move |this, cx| {
            let init = folder.clone();
            let probe = flag.clone();
            let ready = cx
                .background_spawn(async move {
                    init.prepare()?;
                    Ok::<_, String>(template_tools::available(&init.cache, &probe))
                })
                .await;
            if !matches!(ready, Ok(true)) {
                let _ = this.update(cx, |s, cx| {
                    s.studio.status = if ready.is_err() {
                        Status::Failed
                    } else {
                        Status::Missing
                    };
                    s.studio.error = ready.err();
                    s.studio.session = None;
                    cx.notify();
                });
                return;
            }
            let mut previous = None;
            let mut pending = None;
            while !flag.load(Ordering::Acquire) {
                let src = folder.clone();
                let result = cx.background_spawn(async move { src.signature() }).await;
                // Wait for two matching scans so multi-file saves build once.
                if pending.as_ref() != Some(&result) {
                    pending = Some(result);
                } else if previous.as_ref() != Some(&result) {
                    previous = Some(result.clone());
                    let outcome = match result {
                        Err(e) => Err(e),
                        Ok(digest) => {
                            if this
                                .update(cx, |s, cx| {
                                    s.studio.status = Status::Building;
                                    s.studio.error = None;
                                    cx.notify();
                                })
                                .is_err()
                            {
                                break;
                            }
                            let (src, token) = (folder.clone(), flag.clone());
                            cx.background_spawn(async move { src.preview(digest, &token) })
                                .await
                        }
                    };
                    if flag.load(Ordering::Acquire) {
                        break;
                    }
                    if matches!(outcome, Ok(None)) {
                        previous = None;
                        continue;
                    }
                    if this
                        .update(cx, |store, cx| {
                            match outcome {
                                Ok(Some(trial)) => {
                                    let base = store.installed().clone();
                                    store.studio.trial = Some(trial);
                                    store.studio.preview = true;
                                    store.studio.status = Status::Live;
                                    store.studio.error = None;
                                    store.replace_installed(base);
                                }
                                Err(error) => {
                                    store.studio.status = Status::Failed;
                                    store.studio.error = Some(error);
                                }
                                Ok(None) => {}
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                cx.background_executor()
                    .timer(Duration::from_millis(550))
                    .await;
            }
        });
        self.studio = Studio {
            status: Status::Preparing,
            session: Some(Session { cancel, _job: job }),
            ..Default::default()
        };
        cx.notify();
    }
}
