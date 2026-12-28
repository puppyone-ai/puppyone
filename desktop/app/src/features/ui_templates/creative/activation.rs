//! One selection path for Save, Appearance cards, the menu and startup.
//! The editor owns a watcher. A worn appearance owns just a verified window.
use super::{
    super::{
        self as templates, Style,
        studio::{Launch, Release, Window},
    },
    App, Entity, Preferences, PreferencesStore, TemplateStore, current,
    draft::Saved,
};
use crate::{
    features::sub_theme_catalog::{NewCreative, OpenCreative},
    localization::t as tr,
};
use gpui::{AnyWindowHandle, AppContext as _, Context, PromptLevel, WeakEntity};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
pub(super) struct Runtime {
    serial: u64,
    pending: Option<Pending>,
    live: Option<Active>,
    pub(super) owner: Option<AnyWindowHandle>,
    pub(super) loaded: bool,
    restore: Option<WeakEntity<PreferencesStore>>,
}

struct Pending {
    id: String,
    cancel: Arc<AtomicBool>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

#[derive(Clone)]
struct Selection {
    style: Option<String>,
    sidebar: Option<(String, String)>,
}
impl Selection {
    fn previous(p: &Preferences, item: &Saved) -> Self {
        if current(p) == item.id {
            return Self {
                style: (item.base != "default").then(|| item.base.clone()),
                sidebar: None,
            };
        }
        Self {
            style: p.experimental.workbench_template.clone(),
            sidebar: p.experimental.left_sidebar_template.clone(),
        }
    }
    fn restore(self, p: &mut Preferences) {
        p.experimental.workbench_template = self.style;
        p.experimental.left_sidebar_template = self.sidebar;
    }
}

struct Active {
    id: String,
    generation: String,
    fallback: Selection,
    serial: u64,
    window: Window,
}

impl Runtime {
    pub(super) fn editing(&mut self, origin: Option<AnyWindowHandle>) {
        self.cancel();
        if self.live.is_none() {
            self.owner = origin;
        }
    }
    fn cancel(&mut self) {
        self.pending = None;
        self.restore = None;
        self.serial = self.serial.wrapping_add(1);
    }

    fn begin(&mut self, id: &str) -> Arc<AtomicBool> {
        self.cancel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.pending = Some(Pending {
            id: id.into(),
            cancel: cancel.clone(),
        });
        cancel
    }
}

impl TemplateStore {
    pub(crate) fn switching_style(&self) -> Option<&str> {
        self.creative
            .runtime
            .pending
            .as_ref()
            .map(|p| p.id.as_str())
    }

    pub(in crate::features::ui_templates) fn sources_loaded(&mut self, cx: &mut Context<Self>) {
        self.creative.runtime.loaded = true;
        self.try_restore(cx);
    }

    fn try_restore(&mut self, cx: &mut Context<Self>) {
        let runtime = &mut self.creative.runtime;
        if !runtime.loaded {
            return;
        }
        let Some(prefs) = runtime.restore.take().and_then(|p| p.upgrade()) else {
            return;
        };
        let id = current(&prefs.read(cx).state).to_owned();
        if self.creative.saved.get(&id).is_some_and(|s| s.native) {
            let serial = runtime.serial;
            cx.defer(move |cx| {
                if templates::global(cx).read(cx).creative.runtime.serial == serial
                    && current(&prefs.read(cx).state) == id
                {
                    select(&id, &prefs, true, cx);
                }
            });
        }
    }
}

/// Preference storage is read synchronously for existing profiles. Source
/// discovery may finish before or after the first workbench is constructed.
pub(crate) fn restore(prefs: &Entity<PreferencesStore>, cx: &mut App) {
    if templates::developer_mode() || !current(&prefs.read(cx).state).starts_with("creative-") {
        return;
    }
    templates::global(cx).update(cx, |s, cx| {
        s.creative.runtime.restore = Some(prefs.downgrade());
        s.try_restore(cx);
    });
}

impl Style {
    pub(crate) fn apply(&self, p: &mut Preferences) {
        let style = self;
        let exp = &mut p.experimental;
        if style.id == "default" {
            exp.workbench_template = None;
            exp.left_sidebar_template = None;
            return;
        }
        exp.workbench_template = style.themed.then(|| style.id.clone());
        if !exp
            .left_sidebar_template
            .as_ref()
            .is_some_and(|(package, view)| *package == style.id && style.views.contains(view))
        {
            exp.left_sidebar_template = style.views.first().map(|v| (style.id.clone(), v.clone()));
        }
    }
}

fn set_selection(id: &str, prefs: &Entity<PreferencesStore>, cx: &mut App) {
    let store = templates::global(cx);
    if id == "official" {
        prefs.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.experimental.workbench_template = Some("official".into());
                    p.experimental.left_sidebar_template = None;
                },
                cx,
            )
        });
    } else if let Some(style) = store.read(cx).styles().into_iter().find(|s| s.id == id) {
        prefs.update(cx, |p, cx| p.change(|p| style.apply(p), cx));
    }
}

fn front(handle: Option<AnyWindowHandle>, cx: &mut App) {
    if let Some(h) = handle {
        let _ = h.update(cx, |_, w, cx| {
            cx.activate(true);
            w.activate_window();
        });
    }
}

fn owner(cx: &mut App) -> Option<AnyWindowHandle> {
    let store = templates::global(cx);
    let runtime = &store.read(cx).creative.runtime;
    let editor = super::creative_window(cx);
    runtime
        .owner
        .filter(|w| cx.windows().contains(w))
        .or_else(|| cx.active_window().filter(|w| Some(*w) != editor))
        .or_else(|| cx.windows().into_iter().find(|w| Some(*w) != editor))
}

pub(crate) fn wear(id: &str, prefs: &Entity<PreferencesStore>, cx: &mut App) {
    if templates::developer_mode() {
        super::handoff::request(id);
        return;
    }
    select(id, prefs, false, cx);
}

fn select(id: &str, prefs: &Entity<PreferencesStore>, restoring: bool, cx: &mut App) {
    let store = templates::global(cx);
    if id != "official" && !store.read(cx).styles().iter().any(|s| s.id == id) {
        return;
    }
    let native = store
        .read(cx)
        .creative
        .saved
        .get(id)
        .filter(|s| s.native)
        .cloned();
    let handle = owner(cx);
    store.update(cx, |s, cx| {
        let r = &mut s.creative.runtime;
        r.cancel();
        s.error = None;
        cx.notify();
    });
    if let Some(item) = native {
        let focused = store.update(cx, |s, _| {
            s.creative.runtime.live.as_mut().is_some_and(|w| {
                w.id == item.id && w.generation == item.generation && w.window.promote().is_ok()
            })
        });
        if focused {
            return;
        }
        let release = match Release::new(&item.id, &item.generation) {
            Ok(value) => value,
            Err(e) => {
                failed(&item, prefs, restoring, Some(e), cx);
                return;
            }
        };
        let flag = store.update(cx, |s, cx| {
            let pending = s.creative.runtime.begin(id);
            cx.notify();
            pending
        });
        let prefs = prefs.clone();
        cx.spawn(async move |cx| {
            let mut approval = None;
            loop {
                if flag.load(Ordering::Acquire) {
                    return;
                }
                let (snapshot, cancel) = (release.clone(), flag.clone());
                let result = cx
                    .background_spawn(async move { snapshot.launch(approval, &cancel) })
                    .await;
                if flag.load(Ordering::Acquire) {
                    return;
                }
                let prompt = cx.update(|cx| {
                    if store
                        .read(cx)
                        .creative
                        .saved
                        .get(&item.id)
                        .is_none_or(|s| s.generation != item.generation)
                    {
                        store.update(cx, |s, cx| {
                            s.creative.runtime.cancel();
                            cx.notify()
                        });
                        return None;
                    }
                    match result {
                        Ok(Launch::Ready(window)) => activate(item.clone(), *window, &prefs, cx),
                        Ok(Launch::Confirm(signature, needs)) if !restoring => {
                            front(handle, cx);
                            let mut details = format!(
                                "{}\n\n{}\n{}",
                                tr("creative.runNotice"),
                                item.name,
                                release.source().display()
                            );
                            if let Some(need) = needs {
                                details.push_str(&format!(
                                    "\n\n{}\n{}",
                                    tr("creative.setup"),
                                    super::setup::summary(need)
                                ));
                            }
                            if let Some(Ok(reply)) = handle.map(|h| {
                                h.update(cx, |_, w, cx| {
                                    w.prompt(
                                        PromptLevel::Warning,
                                        tr("creative.use"),
                                        Some(&details),
                                        &[
                                            tr("creative.cancel"),
                                            if needs.is_some() {
                                                tr("creative.enable")
                                            } else {
                                                tr("creative.use")
                                            },
                                        ],
                                        cx,
                                    )
                                })
                            }) {
                                return Some((signature, reply));
                            }
                            failed(&item, &prefs, false, None, cx);
                        }
                        Ok(Launch::Confirm(..)) => failed(
                            &item,
                            &prefs,
                            true,
                            Some(tr("creative.needsBuild").to_string()),
                            cx,
                        ),
                        Err(error) => failed(&item, &prefs, restoring, Some(error), cx),
                    }
                    None
                });
                let Some((signature, reply)) = prompt else {
                    return;
                };
                if reply.await != Ok(1) {
                    if !flag.load(Ordering::Acquire) {
                        cx.update(|cx| failed(&item, &prefs, false, None, cx));
                    }
                    return;
                }
                approval = Some(signature);
            }
        })
        .detach();
        return;
    }
    let was_native = store.update(cx, |s, cx| {
        s.select_author(None, cx);
        let r = &mut s.creative.runtime;
        r.owner = None;
        r.live.take().is_some()
    });
    set_selection(id, prefs, cx);
    if was_native {
        cx.defer(move |cx| front(handle, cx));
    }
}

fn failed(
    item: &Saved,
    prefs: &Entity<PreferencesStore>,
    restore: bool,
    error: Option<String>,
    cx: &mut App,
) {
    templates::global(cx).update(cx, |s, cx| {
        s.creative.runtime.cancel();
        s.error = error.clone();
        cx.notify();
    });
    if restore && current(&prefs.read(cx).state) == item.id {
        set_selection(&item.base, prefs, cx);
    }
    if let Some(msg) = error {
        let handle = owner(cx);
        front(handle, cx);
        if let Some(h) = handle {
            let _ = h.update(cx, |_, w, cx| {
                let _reply = w.prompt(
                    PromptLevel::Warning,
                    &item.name,
                    Some(&msg),
                    &[tr("creative.cancel")],
                    cx,
                );
            });
        }
    }
}

/// Install only a live window. All subsequent steps run in one GPUI turn.
pub(super) fn activate(
    item: Saved,
    mut window: Window,
    prefs: &Entity<PreferencesStore>,
    cx: &mut App,
) {
    let store = templates::global(cx);
    if let Err(err) = window.promote() {
        failed(&item, prefs, true, Some(err), cx);
        return;
    }
    let handle = owner(cx);
    let serial = store.update(cx, |s, cx| {
        s.select_author(None, cx);
        let prior = &prefs.read(cx).state;
        let r = &mut s.creative.runtime;
        let fallback = r
            .live
            .as_ref()
            .map(|active| active.fallback.clone())
            .unwrap_or_else(|| Selection::previous(prior, &item));
        r.cancel();
        r.owner = handle;
        r.live = Some(Active {
            id: item.id.clone(),
            generation: item.generation.clone(),
            fallback,
            serial: r.serial,
            window,
        });
        r.serial
    });
    set_selection(&item.id, prefs, cx);
    if let Some(h) = handle {
        cx.defer(move |cx| {
            if templates::global(cx)
                .read(cx)
                .creative
                .runtime
                .live
                .as_ref()
                .is_some_and(|w| w.serial == serial)
            {
                let _ = h.update(cx, |_, w, _| w.minimize_window());
            }
        });
    }
    monitor(item, serial, prefs.clone(), cx);
}

fn monitor(item: Saved, serial: u64, prefs: Entity<PreferencesStore>, cx: &mut App) {
    let store = templates::global(cx).downgrade();
    cx.spawn(async move |cx| {
        let mut quitting = false;
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let Ok(Some((exit, request))) = store.update(cx, |s, _| {
                let w = &mut s
                    .creative
                    .runtime
                    .live
                    .as_mut()
                    .filter(|w| w.serial == serial)?
                    .window;
                Some((w.exited(), w.request()))
            }) else {
                return;
            };
            if request.as_deref() == Some(":quit") {
                quitting = true;
            }
            if let Some(result) = exit {
                cx.update(|cx| {
                    let Ok(Some(live)) = store.update(cx, |s, cx| {
                        let r = &mut s.creative.runtime;
                        if let Some(h) = r.owner.take() {
                            cx.defer(move |cx| front(Some(h), cx));
                        }
                        cx.notify();
                        r.live.take()
                    }) else {
                        return;
                    };
                    if quitting && result.is_ok() {
                        cx.dispatch_action(&super::handoff::QuitAfterAppearance);
                        return;
                    }
                    if current(&prefs.read(cx).state) == item.id {
                        prefs.update(cx, |p, cx| p.change(|p| live.fallback.restore(p), cx));
                    }
                    if let Err(message) = result {
                        failed(&item, &prefs, false, Some(message), cx);
                    }
                });
                return;
            }
            if let Some(request) = request {
                cx.update(|cx| match request.as_str() {
                    ":quit" => {}
                    ":edit" => cx.dispatch_action(&OpenCreative),
                    ":new" => cx.dispatch_action(&NewCreative),
                    id => wear(id, &prefs, cx),
                });
            }
        }
    })
    .detach();
}
