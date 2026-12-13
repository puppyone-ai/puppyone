//! Local authoring is started explicitly, never by the package watcher.
//! Only the immutable, validated result goes back through the normal loader.
#[cfg(all(test, feature = "native-probes"))]
mod e2e_native_tests;
#[cfg(test)]
mod integration_tests;
mod workspace;
use super::{Preferences, SidebarView, TemplateStore, official_id};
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

    /// Preview the same combination that Apply persists. A previous root
    /// can hide a sidebar-only draft. Standalone panels own neither selector.
    pub(super) fn previewing_layout(&self) -> bool {
        self.studio.previewing()
            && (self.catalog.bundles.get(ID).is_some_and(|b| b.themed)
                || self.views(ID).is_some_and(|views| !views.is_empty()))
    }

    pub(super) fn workbench_choice<'a>(&self, selected: Option<&'a str>) -> Option<&'a str> {
        if self.previewing_layout() { Some(ID) } else { selected }
    }

    pub(super) fn draft_sidebar(
        &self,
        prefs: &Preferences,
    ) -> Option<(&String, &Arc<SidebarView>)> {
        let views = self.views(ID)?;
        let exp = &prefs.experimental;
        let id = exp
            .left_sidebar_template
            .as_ref()
            .map(|(_, id)| id.as_str())
            .unwrap_or_else(|| official_id(exp.left_sidebar_layout));
        views.get_key_value(id).or_else(|| views.first_key_value())
    }

    pub(crate) fn open_source(&mut self, cx: &mut Context<Self>) {
        self.show_source(false, cx);
    }
    pub(crate) fn open_theme(&mut self, cx: &mut Context<Self>) {
        self.show_source(true, cx);
    }
    fn show_source(&mut self, theme: bool, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async move {
            let workspace = Workspace::current();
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
        let workbench = self.catalog.bundles.get(ID).is_some_and(|b| b.themed);
        let sidebar = self
            .draft_sidebar(&prefs.read(cx).state)
            .map(|(name, _)| (ID.to_owned(), name.clone()));
        if !workbench && sidebar.is_none() && !self.catalog.bundles.contains_key(ID) {
            return;
        }
        prefs.update(cx, |p, cx| {
            p.change(
                |p| {
                    if workbench || sidebar.is_some() {
                        p.experimental.workbench_template = workbench.then(|| ID.into());
                        p.experimental.left_sidebar_template = sidebar;
                    }
                },
                cx,
            )
        });
        self.stop_preview(cx);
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
                    template_tools::install(&Workspace::current().cache, &flag)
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
        self.start_in(Workspace::current(), cx);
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
                    let mut outcome = match result {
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
                            cx.background_spawn(async move { src.build(digest, &token) })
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
                    // A successful export can precede the catalog watcher by a frame
                    // or more. Enable Apply only for the just-published snapshot.
                    if let Ok(Some(manifest)) = outcome {
                        for attempt in 0..=20 {
                            let Ok(loaded) = this.update(cx, |s, _| {
                                !s.catalog.errors.contains_key(ID)
                                    && s.catalog.bundles.get(ID).is_some_and(|b| b.manifest == manifest)
                            }) else { return; };
                            if loaded { break; }
                            if attempt == 20 {
                                outcome = Err("The exported template did not load. Check the package directory.".into());
                                break;
                            }
                            cx.background_executor().timer(Duration::from_millis(250)).await;
                        }
                    }
                    if this
                        .update(cx, |s, cx| {
                            if outcome.is_ok() {
                                s.studio.preview = true;
                                s.studio.status = Status::Live;
                            } else {
                                s.studio.status = Status::Failed;
                            }
                            s.studio.error = outcome.err();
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
