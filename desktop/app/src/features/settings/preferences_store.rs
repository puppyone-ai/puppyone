//! Single preference owner, analogous to preferencesStore + preferencesPersistence.
//! Views dispatch changes. This controller coalesces them behind one native write.
use super::preference_types::Preferences;
use crate::platform::preference_storage::{self, Event, Write};
use gpui::*;
#[derive(Clone)]
pub struct PreferencesChanged;

/// A selected part of the preferences (`useDesktopPreference(selector)`): it
/// reports a change only when the selected value differs from the last one
/// it saw, so a write to another field does not reach its owner.
pub struct Slice<T> {
    last: Option<T>,
}
impl<T: PartialEq> Default for Slice<T> {
    fn default() -> Self {
        Self { last: None }
    }
}
impl<T: PartialEq> Slice<T> {
    /// The new value when it differs from the last one (always the first
    /// time); it is remembered either way.
    pub fn changed(&mut self, next: T) -> Option<&T> {
        if self.last.as_ref() == Some(&next) {
            return None;
        }
        self.last = Some(next);
        self.last.as_ref()
    }
}

/// Runs `on_change` when the part `select` reads changes; writes to other
/// fields (and the writer's acknowledgements) do not reach it.
pub fn observe_slice<V: 'static, T: PartialEq + 'static>(
    store: &Entity<PreferencesStore>,
    select: impl Fn(&PreferencesStore) -> T + 'static,
    mut on_change: impl FnMut(&mut V, &T, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Subscription {
    // The current value is what the observer already shows: only a later
    // change reaches it.
    let mut slice = Slice::default();
    slice.changed(select(store.read(cx)));
    cx.subscribe(store, move |this, store, _: &PreferencesChanged, cx| {
        let next = select(store.read(cx));
        if let Some(value) = slice.changed(next) {
            on_change(this, value, cx);
        }
    })
}

type Acknowledgement = (u64, tokio::sync::oneshot::Sender<Result<(), String>>);

pub struct PreferencesStore {
    pub state: Preferences,
    pub loaded: bool,
    pub error: Option<String>,
    revision: u64,
    persisted: u64,
    active: bool,
    storage_stopped: bool,
    writer: Option<std::sync::mpsc::Sender<Write>>,
    acknowledgements: Vec<Acknowledgement>,
}
impl EventEmitter<PreferencesChanged> for PreferencesStore {}
impl PreferencesStore {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // A developer workbench shares the Server, never the profile writer.
        // In particular, closing an old window cannot undo a newer selection.
        if let Some(id) = crate::features::ui_templates::developer_style_id() {
            let mut store = Self::memory();
            store.loaded_with(preference_storage::snapshot());
            store.state.experimental.workbench_template = Some(id.to_owned());
            store.state.experimental.left_sidebar_template = None;
            return store;
        }
        Self::with_storage(preference_storage::start(), cx)
    }
    #[cfg(test)]
    pub(crate) fn isolated(directory: std::path::PathBuf, cx: &mut Context<Self>) -> Self {
        Self::with_storage(preference_storage::start_at(directory), cx)
    }
    #[cfg(test)]
    pub(crate) fn controlled(
        cx: &mut Context<Self>,
    ) -> (
        Self,
        std::sync::mpsc::Receiver<Write>,
        async_channel::Sender<Event>,
    ) {
        let (writer, writes) = std::sync::mpsc::channel();
        let (events, received) = async_channel::unbounded();
        (
            Self::with_storage((writer, received, None), cx),
            writes,
            events,
        )
    }
    fn with_storage(
        (writer, rx, saved): preference_storage::Started,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if this.update(cx, |s, cx| s.receive(event, cx)).is_err() {
                    break;
                }
            }
            let _ = this.update(cx, |s, cx| {
                s.storage_stopped = true;
                s.active = false;
                s.error = Some(crate::localization::t("native.preferences.storageStopped").into());
                s.acknowledge();
                cx.notify();
            });
        })
        .detach();
        let mut store = Self {
            state: Preferences::default(),
            loaded: false,
            error: None,
            revision: 0,
            persisted: 0,
            active: false,
            storage_stopped: false,
            writer: Some(writer),
            acknowledgements: Vec::new(),
        };
        // Saved preferences already read: the store starts with them, so
        // the window that makes it paints them first.
        if let Some(saved) = saved {
            store.loaded_with(Ok(Some(saved)));
        }
        store
    }
    pub fn memory() -> Self {
        Self {
            state: Preferences::default(),
            loaded: true,
            error: None,
            revision: 0,
            persisted: 0,
            active: false,
            storage_stopped: false,
            writer: None,
            acknowledgements: Vec::new(),
        }
    }
    pub fn change(&mut self, edit: impl FnOnce(&mut Preferences), cx: &mut Context<Self>) {
        if !self.loaded {
            return;
        }
        let before = self.state.clone();
        edit(&mut self.state);
        self.state.create_new.normalize();
        if self.state == before {
            return;
        }
        self.revision += 1;
        self.error = None;
        self.pump();
        cx.emit(PreferencesChanged);
        cx.notify();
    }
    pub fn drained(&self) -> bool {
        self.writer.is_none() || (self.loaded && !self.active && self.persisted == self.revision)
    }
    /// Wait for the current revision to reach durable storage. Later edits may
    /// coalesce into that write, but an earlier acknowledgement cannot satisfy
    /// this request. An explicit retry preserves the current in-memory state.
    pub fn flush(&mut self, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        let (send, receive) = tokio::sync::oneshot::channel();
        if !self.loaded {
            let _ = send.send(Err("Preferences have not loaded yet.".into()));
        } else {
            self.acknowledgements.push((self.revision, send));
            self.retry(cx);
        }
        cx.background_executor().spawn(async move {
            receive.await.unwrap_or_else(|_| {
                Err(crate::localization::t("native.preferences.storageStopped").into())
            })
        })
    }
    fn acknowledge(&mut self) {
        let mut pending = Vec::new();
        for (revision, send) in self.acknowledgements.drain(..) {
            if send.is_closed() {
                continue;
            }
            if self.writer.is_none() || revision <= self.persisted {
                let _ = send.send(Ok(()));
            } else if let Some(error) = &self.error {
                let _ = send.send(Err(error.clone()));
            } else {
                pending.push((revision, send));
            }
        }
        self.acknowledgements = pending;
    }
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.pump();
        self.acknowledge();
        cx.notify();
    }
    fn pump(&mut self) {
        if self.active || !self.loaded || self.error.is_some() || self.revision == self.persisted {
            return;
        }
        if self.storage_stopped {
            self.error = Some(crate::localization::t("native.preferences.storageStopped").into());
            return;
        }
        if let Some(writer) = &self.writer {
            match writer.send(Write {
                revision: self.revision,
                value: serde_json::to_value(&self.state).expect("preference value"),
            }) {
                Ok(()) => self.active = true,
                Err(_) => {
                    self.error =
                        Some(crate::localization::t("native.preferences.storageStopped").into())
                }
            }
        }
    }
    /// The saved preferences, or why they could not be read.
    fn loaded_with(&mut self, result: Result<Option<serde_json::Value>, String>) {
        match result {
            Ok(Some(v)) => match Preferences::from_stored(v) {
                Ok(mut p) => {
                    use po_client::application::computers::attached_devices::{Kind, Source};
                    let upgrade = !p.local_iphone_owners.is_empty();
                    for scope in std::mem::take(&mut p.local_iphone_owners) {
                        p.attached_devices.add(
                            &scope,
                            "darwin",
                            Source::AppleMirroring,
                            Kind::Phone,
                            "iPhone",
                        );
                    }
                    self.state = p;
                    if upgrade && self.writer.is_some() {
                        self.revision += 1;
                    }
                }
                Err(e) => self.error = Some(e.to_string()),
            },
            Ok(None) => {}
            Err(e) => self.error = Some(e),
        }
        self.loaded = true;
        self.pump();
    }
    fn receive(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Loaded(result) => {
                self.loaded_with(result);
                cx.emit(PreferencesChanged);
            }
            Event::Fresh(imported) => {
                self.loaded = true;
                // A first launch starts from the Electron product's
                // preferences and keeps them as its own from then on.
                if let Some(data) = imported {
                    self.state = super::electron_preferences::import(&data);
                    self.revision += 1;
                    self.pump();
                }
                cx.emit(PreferencesChanged);
            }
            Event::Saved(revision, result) => {
                self.active = false;
                match result {
                    Ok(()) => self.persisted = revision,
                    Err(e) => self.error = Some(e),
                }
                self.pump();
            }
        }
        self.acknowledge();
        cx.notify();
    }
}
#[cfg(test)]
#[path = "../../../../../tests/regression/settings/component/po_app/settings/preferences_store.rs"]
mod component_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/settings/integration/po_app/settings/preferences_store.rs"]
mod integration_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/settings/unit/po_app/settings/preferences_store.rs"]
mod unit_tests;
