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
                Ok(p) => self.state = p,
                Err(e) => self.error = Some(e.to_string()),
            },
            Ok(None) => {}
            Err(e) => self.error = Some(e),
        }
        self.loaded = true;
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
mod component_tests {
    use super::*;
    use core::prelude::v1::test;
    fn flush(
        store: &Entity<PreferencesStore>,
        cx: &mut TestAppContext,
    ) -> std::sync::mpsc::Receiver<Result<(), String>> {
        let task = store.update(cx, |s, cx| s.flush(cx));
        let (send, receive) = std::sync::mpsc::channel();
        cx.executor()
            .spawn(async move {
                let _ = send.send(task.await);
            })
            .detach();
        receive
    }
    #[gpui::test]
    fn durable_acknowledgements_wait_for_the_requested_revision_and_survive_later_edits(
        cx: &mut TestAppContext,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let store = cx.new(|_| PreferencesStore {
            writer: Some(tx),
            ..PreferencesStore::memory()
        });
        store.update(cx, |s, cx| s.change(|p| p.dark = false, cx));
        let first_write = rx.try_recv().unwrap();
        let first = flush(&store, cx);
        store.update(cx, |s, cx| s.change(|p| p.locale = "zh-Hans".into(), cx));
        let second = flush(&store, cx);
        cx.run_until_parked();
        assert!(first.try_recv().is_err());
        assert!(second.try_recv().is_err());
        store.update(cx, |s, cx| {
            s.receive(Event::Saved(first_write.revision, Ok(())), cx)
        });
        cx.run_until_parked();
        assert_eq!(first.try_recv().unwrap(), Ok(()));
        assert!(
            second.try_recv().is_err(),
            "an earlier write acknowledged a later revision"
        );
        let second_write = rx.try_recv().unwrap();
        assert_eq!(second_write.value["locale"], "zh-Hans");
        store.update(cx, |s, cx| {
            s.receive(Event::Saved(second_write.revision, Ok(())), cx)
        });
        cx.run_until_parked();
        assert_eq!(second.try_recv().unwrap(), Ok(()));
    }
    #[gpui::test]
    fn durable_acknowledgements_report_failure_retry_and_writer_shutdown(cx: &mut TestAppContext) {
        let (tx, rx) = std::sync::mpsc::channel();
        let store = cx.new(|_| PreferencesStore {
            writer: Some(tx),
            ..PreferencesStore::memory()
        });
        store.update(cx, |s, cx| s.change(|p| p.dark = false, cx));
        let write = rx.try_recv().unwrap();
        let first = flush(&store, cx);
        store.update(cx, |s, cx| {
            s.receive(
                Event::Saved(write.revision, Err("disk unavailable".into())),
                cx,
            )
        });
        cx.run_until_parked();
        assert_eq!(first.try_recv().unwrap(), Err("disk unavailable".into()));
        let retry = flush(&store, cx);
        let repeated = rx.try_recv().unwrap();
        assert_eq!(write.revision, repeated.revision);
        assert_eq!(write.value, repeated.value);
        store.update(cx, |s, cx| {
            s.receive(Event::Saved(repeated.revision, Ok(())), cx)
        });
        cx.run_until_parked();
        assert_eq!(retry.try_recv().unwrap(), Ok(()));
        drop(rx);
        store.update(cx, |s, cx| s.change(|p| p.dark = true, cx));
        let stopped = flush(&store, cx);
        cx.run_until_parked();
        assert!(stopped.try_recv().unwrap().is_err());
    }
    #[gpui::test]
    fn a_closed_storage_event_channel_releases_inflight_waiters_and_cannot_accept_retries(
        cx: &mut TestAppContext,
    ) {
        let mut channels = None;
        let store = cx.new(|cx| {
            let (store, writes, events) = PreferencesStore::controlled(cx);
            channels = Some((writes, events));
            store
        });
        let (writes, events) = channels.unwrap();
        events.try_send(Event::Loaded(Ok(None))).unwrap();
        cx.run_until_parked();
        store.update(cx, |s, cx| s.change(|p| p.dark = false, cx));
        let result = flush(&store, cx);
        assert_eq!(writes.try_recv().unwrap().revision, 1);
        drop(events);
        cx.run_until_parked();
        assert!(result.try_recv().unwrap().is_err());
        let retry = flush(&store, cx);
        cx.run_until_parked();
        assert!(retry.try_recv().unwrap().is_err());
        assert!(
            writes.try_recv().is_err(),
            "a stopped storage worker accepted another write"
        );
        store.read_with(cx, |s, _| {
            assert!(!s.active);
            assert!(!s.drained());
            assert!(!s.state.dark);
        });
    }
    #[gpui::test]
    fn preference_changes_coalesce_while_write_is_in_flight_and_quit_waits(
        cx: &mut TestAppContext,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let store = cx.new(|_| PreferencesStore {
            writer: Some(tx),
            ..PreferencesStore::memory()
        });
        store.update(cx, |s, cx| {
            s.change(|p| p.dark = false, cx);
            s.change(|p| p.locale = "zh-Hans".into(), cx);
            s.change(|p| p.project_switcher_rail = true, cx);
            assert!(!s.drained());
        });
        let first = rx.try_recv().unwrap();
        assert_eq!(first.revision, 1);
        assert!(rx.try_recv().is_err());
        store.update(cx, |s, cx| {
            s.receive(Event::Saved(first.revision, Ok(())), cx)
        });
        let latest = rx.try_recv().unwrap();
        assert_eq!(latest.revision, 3);
        assert_eq!(latest.value["locale"], "zh-Hans");
        assert_eq!(latest.value["project_switcher_rail"], true);
        store.update(cx, |s, cx| {
            s.receive(Event::Saved(latest.revision, Ok(())), cx);
            assert!(s.drained());
        });
    }
    #[gpui::test]
    fn failed_preferences_keep_changes_and_retry_the_latest_revision(cx: &mut TestAppContext) {
        let (tx, rx) = std::sync::mpsc::channel();
        let store = cx.new(|_| PreferencesStore {
            writer: Some(tx),
            ..PreferencesStore::memory()
        });
        store.update(cx, |s, cx| s.change(|p| p.dark = false, cx));
        let first = rx.try_recv().unwrap();
        store.update(cx, |s, cx| {
            s.receive(
                Event::Saved(first.revision, Err("read-only profile".into())),
                cx,
            );
            assert!(!s.state.dark);
            assert!(!s.drained());
            s.retry(cx);
        });
        let retry = rx.try_recv().unwrap();
        assert_eq!(retry.revision, first.revision);
        assert_eq!(retry.value["dark"], false);
    }
    #[gpui::test]
    fn a_slice_hears_only_changes_to_what_it_selects(cx: &mut TestAppContext) {
        struct Owner {
            heard: Vec<bool>,
        }
        let store = cx.new(|_| PreferencesStore::memory());
        let owner = cx.new(|cx| {
            observe_slice(
                &store,
                |s| s.state.sidebar_collapsed,
                |o: &mut Owner, collapsed, _| o.heard.push(*collapsed),
                cx,
            )
            .detach();
            Owner { heard: vec![] }
        });
        // Events arrive after each update, reading the state then.
        let change = |edit: fn(&mut Preferences), cx: &mut TestAppContext| {
            store.update(cx, |s, cx| s.change(edit, cx));
        };
        change(|p| p.sidebar_collapsed = true, cx);
        // Other fields are not heard.
        change(|p| p.locale = "zh-Hans".into(), cx);
        change(|p| p.explorer_width = 260., cx);
        change(|p| p.sidebar_collapsed = false, cx);
        owner.read_with(cx, |o, _| assert_eq!(o.heard, vec![true, false]));
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use core::prelude::v1::test;

    /// `interfaceStyleFirstPaint`: `paints the persisted editor palette
    /// before React instead of flashing the warm fallback` — saved
    /// preferences are read before the store is made, so the launch window
    /// that makes it already has the saved theme mode and Sub Theme, before
    /// any work runs.
    #[gpui::test]
    fn saved_preferences_are_there_the_moment_the_store_is_made(cx: &mut TestAppContext) {
        use super::super::ThemeMode;
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let saved = Preferences {
            theme_mode: ThemeMode::Light,
            sub_theme_ids: super::super::SubThemeIds {
                light: "default.graphite".into(),
                dark: crate::theme::DEFAULT_PACK.into(),
            },
            ..Default::default()
        };
        std::fs::write(
            dir.path().join("preferences.json"),
            serde_json::to_string(&saved).unwrap(),
        )
        .unwrap();
        let store = cx.new(|cx| PreferencesStore::isolated(dir.path().to_path_buf(), cx));
        store.read_with(cx, |s, _| {
            assert!(s.loaded, "loaded when made");
            assert_eq!(s.state.theme_mode, ThemeMode::Light);
            assert_eq!(s.state.sub_theme_ids.light, "default.graphite");
        });
        // Nothing saved yet: the worker reads (and may import) as before.
        let fresh = tempfile::tempdir().unwrap();
        let store = cx.new(|cx| PreferencesStore::isolated(fresh.path().to_path_buf(), cx));
        assert!(!store.read_with(cx, |s, _| s.loaded));
    }
    /// `locale preference persistence`: an unreadable preferences file
    /// loads the defaults (the language follows the system) and says so.
    #[gpui::test]
    fn a_malformed_preferences_file_loads_the_defaults_and_reports_it(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("preferences.json"), "{broken").unwrap();
        let store = cx.new(|cx| PreferencesStore::isolated(dir.path().to_path_buf(), cx));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !store.read_with(cx, |s, _| s.loaded) {
            assert!(std::time::Instant::now() < deadline, "preferences load");
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        store.read_with(cx, |s, _| {
            assert_eq!(s.state, Preferences::default());
            assert_eq!(s.state.locale, "system");
            assert!(s.error.is_some());
        });
        // The unreadable file is kept aside, and a later save cannot
        // destroy it.
        let kept = || {
            std::fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| {
                    p.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .starts_with("preferences.json.corrupt.")
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(kept().len(), 1);
        store.update(cx, |s, cx| s.change(|p| p.locale = "ja".into(), cx));
        let saved = store.update(cx, |s, cx| s.flush(cx));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !store.read_with(cx, |s, _| s.drained()) {
            assert!(std::time::Instant::now() < deadline, "preferences save");
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        drop(saved);
        assert_eq!(std::fs::read_to_string(&kept()[0]).unwrap(), "{broken");
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("preferences.json")).unwrap())
                .unwrap();
        assert_eq!(written["locale"], "ja");
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn preferences_roundtrip_preserves_menu_placement_and_defaults_new_fields() {
        let mut p: Preferences =
            serde_json::from_str(r#"{"locale":"zh-Hans","dark":false}"#).unwrap();
        p.create_new.move_entry(
            crate::features::create_new::Entry::Text,
            crate::features::create_new::Placement::Main,
            0,
        );
        let restored: Preferences =
            serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(p, restored);
        assert!(restored.header_changes);
    }
}
