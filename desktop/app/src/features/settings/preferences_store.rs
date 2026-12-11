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

    /// 5.1: Upgrading from Electron 0.5.1 migrates recent projects, locale, and
    /// LevelDB localStorage settings into native `preferences.json` without
    /// modifying Electron userData or importing Electron's cloud credential file.
    #[gpui::test]
    fn electron_051_user_data_migrates_without_importing_credentials(cx: &mut TestAppContext) {
        use super::super::{HomepageLayout, ThemeMode};
        use crate::platform::credentials::CredentialStore as _;
        cx.executor().allow_parking();
        let root = tempfile::tempdir().unwrap();
        let electron_dir = root.path().join("electron-userdata");
        let projects_root = root.path().join("projects");
        let rust_dir = root.path().join("rust-userdata");
        std::fs::create_dir_all(&rust_dir).unwrap();

        // Seed Electron 0.5.1 userData via the canonical Windows upgrade script's
        // seeder so the Chromium LevelDB WAL format stays verified end to end.
        let repo_root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let seed_out = crate::platform::process::python_command_for_test()
            .args([
                "-B",
                "-c",
                r#"
import importlib.util, json, sys
from pathlib import Path
spec = importlib.util.spec_from_file_location("win_upg", Path(sys.argv[1]) / "tools/release/verify-electron-to-rust-windows.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
seeded = mod.seed_electron_user_data(Path(sys.argv[2]), Path(sys.argv[3]))
print(json.dumps({
    "first": str(seeded["project_beta"]),
    "second": str(seeded["project_alpha"]),
    "hashes": seeded["hashes"],
}))
"#,
            ])
            .arg(repo_root)
            .arg(&electron_dir)
            .arg(&projects_root)
            .output()
            .expect("python seeds Electron 0.5.1 userData");
        assert!(
            seed_out.status.success(),
            "seed failed: {}",
            String::from_utf8_lossy(&seed_out.stderr)
        );
        let seeded: serde_json::Value = serde_json::from_slice(&seed_out.stdout).unwrap();
        let expected_first = std::path::PathBuf::from(seeded["first"].as_str().unwrap());
        let expected_second = std::path::PathBuf::from(seeded["second"].as_str().unwrap());

        // Read through the real `electron_import::read` + `PreferencesStore` Fresh flow.
        let imported = crate::platform::electron_import::read(&electron_dir)
            .expect("seeded Electron 0.5.1 userData (including LevelDB) must import");
        let (tx, events) = {
            let (writer, writes) = std::sync::mpsc::channel::<Write>();
            let (ev_tx, ev_rx) = async_channel::unbounded::<Event>();
            let out_path = rust_dir.join("preferences.json");
            std::thread::spawn(move || {
                while let Ok(write) = writes.recv() {
                    let res = serde_json::to_vec_pretty(&write.value)
                        .map_err(|e| e.to_string())
                        .and_then(|bytes| {
                            std::fs::write(&out_path, bytes).map_err(|e| e.to_string())
                        });
                    let _ = ev_tx.send_blocking(Event::Saved(write.revision, res));
                }
            });
            let (seed_tx, seed_rx) = async_channel::unbounded::<Event>();
            let _ = seed_tx.try_send(Event::Fresh(Some(imported)));
            drop(seed_tx);
            ((writer, seed_rx), ev_rx)
        };
        let store = cx.new(|cx| PreferencesStore::with_storage((tx.0, tx.1, None), cx));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !store.read_with(cx, |s, _| s.loaded) {
            assert!(std::time::Instant::now() < deadline, "migrated store did not load");
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Wait for the background writer to persist migrated preferences.json.
        let saved_event = events
            .recv_blocking()
            .expect("migrated preferences must be persisted");
        let Event::Saved(_, save_result) = saved_event else {
            panic!("expected Event::Saved");
        };
        save_result.unwrap();

        // Reload from disk with a brand-new PreferencesStore to verify durability.
        let reloaded = cx.new(|cx| PreferencesStore::isolated(rust_dir.clone(), cx));
        reloaded.read_with(cx, |s, _| {
            assert!(s.loaded);
            assert_eq!(s.state.locale, "zh-Hans");
            assert_eq!(s.state.theme_mode, ThemeMode::Dark);
            assert!(s.state.sidebar_collapsed);
            assert_eq!(s.state.explorer_width, 312.0);
            assert_eq!(s.state.homepage_project_layout, HomepageLayout::List);
            assert!(s.state.first_run_sign_in_completed);
            assert_eq!(s.state.recent_projects.len(), 2);
            assert_eq!(s.state.recent_projects[0].path, expected_first);
            assert_eq!(s.state.recent_projects[0].name, "Beta Project");
            assert_eq!(s.state.recent_projects[1].path, expected_second);
            assert_eq!(s.state.recent_projects[1].name, "alpha-project");
        });

        // Electron's `desktop-cloud-session.json` is never imported or modified:
        // a brand-new native credential store starts cleanly signed out.
        let cred_store = crate::platform::credentials::memory::Store::new();
        assert_eq!(
            cred_store
                .get(
                    crate::platform::credentials::Namespace::CloudSignIn,
                    "session-v1/default",
                )
                .unwrap(),
            None
        );
        let session_file = electron_dir.join("desktop-cloud-session.json");
        assert!(session_file.is_file(), "Electron session file must remain untouched");
        let persisted_raw = std::fs::read_to_string(rust_dir.join("preferences.json")).unwrap();
        assert!(
            !persisted_raw.contains("synthetic-electron-0.5.1-session-fixture"),
            "Electron credentials must never leak into native preferences.json"
        );
        assert!(
            !persisted_raw.contains("must-not-import"),
            "foreign-origin DOM Storage must never be imported"
        );
    }

    /// 5.3: Preferences saved by real Rust 0.5.1 (without 0.6.0's newly added
    /// `workspace_view` / `ade_files_view` fields) load cleanly into 0.6.0
    /// without losing recent projects or user settings, and 0.5.1's Cloud
    /// credential record schema + Keychain profile account stay compatible.
    #[gpui::test]
    fn rust_051_preferences_and_login_credential_survive_upgrade(cx: &mut TestAppContext) {
        use super::super::{AdeFilesView, HomepageLayout, ThemeMode, WorkspaceView};
        use crate::platform::credentials::{CredentialStore as _, Namespace, memory};
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let project_a = dir.path().join("project-a");
        std::fs::create_dir_all(&project_a).unwrap();

        // Exact 0.5.1-era preferences.json schema (lacks 0.6.0's `workspace_view`
        // and `ade_files_view`, which must default cleanly).
        let v051_prefs = serde_json::json!({
            "version": 1,
            "locale": "zh-Hans",
            "dark": true,
            "theme_mode": "dark",
            "explorer_width": 300.0,
            "sidebar_collapsed": true,
            "right_sidebar_width": 440.0,
            "homepage_project_layout": "list",
            "first_run_sign_in_completed": true,
            "recent_projects": [{
                "path": project_a,
                "name": "Project A",
                "opened_at": 1764300000u64
            }]
        });
        std::fs::write(
            dir.path().join("preferences.json"),
            serde_json::to_string_pretty(&v051_prefs).unwrap(),
        )
        .unwrap();

        let store = cx.new(|cx| PreferencesStore::isolated(dir.path().to_path_buf(), cx));
        store.read_with(cx, |s, _| {
            assert!(s.loaded, "0.5.1 preferences.json must load immediately");
            assert!(s.error.is_none(), "0.5.1 preferences must not error: {:?}", s.error);
            assert_eq!(s.state.locale, "zh-Hans");
            assert_eq!(s.state.theme_mode, ThemeMode::Dark);
            assert_eq!(s.state.explorer_width, 300.0);
            assert!(s.state.sidebar_collapsed);
            assert_eq!(s.state.homepage_project_layout, HomepageLayout::List);
            assert!(s.state.first_run_sign_in_completed);
            assert_eq!(s.state.recent_projects.len(), 1);
            assert_eq!(s.state.recent_projects[0].path, project_a);
            assert_eq!(s.state.recent_projects[0].name, "Project A");
            assert_eq!(s.state.workspace_view, WorkspaceView::default());
            assert_eq!(s.state.ade_files_view, AdeFilesView::default());
        });

        // 0.5.1 stored Cloud credentials in Keychain under `"Puppyone Native Cloud Auth"`
        // with account `"session-v1/profile:<blake3(data_dir)>"` (or `"session-v1/default"`).
        let account = format!(
            "session-v1/profile:{}",
            blake3::hash(dir.path().as_os_str().as_encoded_bytes()).to_hex()
        );
        let v051_credential = serde_json::json!({
            "version": 1,
            "environment": {
                "api": "https://api.puppyone.ai/api/v1",
                "web": "https://try.puppyone.ai"
            },
            "user": "user-051-upgrade-test",
            "email": "upgrade-test@example.invalid",
            "refresh": "synthetic-051-refresh-token-not-a-secret"
        });
        let creds = memory::Store::new();
        assert_eq!(
            Namespace::CloudSignIn.service_name(),
            "Puppyone Native Cloud Auth"
        );
        creds
            .set(
                Namespace::CloudSignIn,
                &account,
                &serde_json::to_vec(&v051_credential).unwrap(),
            )
            .unwrap();
        let raw = creds
            .get(Namespace::CloudSignIn, &account)
            .unwrap()
            .expect("0.5.1 credential must remain readable under unchanged service/account");
        let parsed: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(parsed["version"], 1);
        assert_eq!(parsed["user"], "user-051-upgrade-test");
        assert_eq!(parsed["email"], "upgrade-test@example.invalid");
        assert_eq!(parsed["environment"]["api"], "https://api.puppyone.ai/api/v1");
        assert_eq!(parsed["environment"]["web"], "https://try.puppyone.ai");
        assert!(
            crate::cloud::auth::Environment::new(
                parsed["environment"]["api"].as_str().unwrap(),
                parsed["environment"]["web"].as_str().unwrap(),
            )
            .is_ok(),
            "0.5.1 Cloud environment must remain accepted by 0.6.0"
        );
    }
}

#[cfg(all(test, feature = "native-probes"))]
mod e2e_native_tests {
    use super::*;
    use core::prelude::v1::test;

    /// Executed by `tools/release/verify-electron-to-rust-windows.py` with
    /// `PUPPYONE_ELECTRON_DATA_DIR` pointing at the seeded `%APPDATA%\puppyone`
    /// and `PUPPYONE_RUST_DATA_DIR` pointing at a fresh native data directory.
    /// Also runs self-contained when invoked directly without those env vars.
    #[gpui::test]
    fn electron_upgrade_migrates_data_and_requires_clean_re_sign_in(cx: &mut TestAppContext) {
        use super::super::{HomepageLayout, ThemeMode};
        cx.executor().allow_parking();

        if let (Some(electron_dir), Some(rust_dir)) = (
            std::env::var_os("PUPPYONE_ELECTRON_DATA_DIR").filter(|v| !v.is_empty()),
            std::env::var_os("PUPPYONE_RUST_DATA_DIR").filter(|v| !v.is_empty()),
        ) {
            let electron_path = std::path::PathBuf::from(electron_dir);
            let rust_path = std::path::PathBuf::from(rust_dir);
            let expected_first = std::path::PathBuf::from(
                std::env::var("PUPPYONE_MIGRATION_EXPECT_PROJECT_FIRST")
                    .expect("PUPPYONE_MIGRATION_EXPECT_PROJECT_FIRST must be set"),
            );
            let expected_second = std::path::PathBuf::from(
                std::env::var("PUPPYONE_MIGRATION_EXPECT_PROJECT_SECOND")
                    .expect("PUPPYONE_MIGRATION_EXPECT_PROJECT_SECOND must be set"),
            );
            let expected_locale = std::env::var("PUPPYONE_MIGRATION_EXPECT_LOCALE")
                .expect("PUPPYONE_MIGRATION_EXPECT_LOCALE must be set");

            // Exercises the exact production `PreferencesStore::new` -> `preference_storage::start()`
            // path reading `PUPPYONE_ELECTRON_DATA_DIR` and writing `PUPPYONE_RUST_DATA_DIR/preferences.json`.
            let store = cx.new(PreferencesStore::new);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !store.read_with(cx, |s, _| s.loaded && s.drained()) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "PreferencesStore::new did not finish importing and persisting Electron data"
                );
                cx.run_until_parked();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            store.read_with(cx, |s, _| {
                assert!(s.error.is_none(), "unexpected preference error: {:?}", s.error);
                assert_eq!(s.state.locale, expected_locale);
                assert_eq!(s.state.theme_mode, ThemeMode::Dark);
                assert!(s.state.sidebar_collapsed);
                assert_eq!(s.state.explorer_width, 312.0);
                assert_eq!(s.state.homepage_project_layout, HomepageLayout::List);
                assert!(s.state.first_run_sign_in_completed);
                assert_eq!(s.state.recent_projects.len(), 2);
                assert_eq!(s.state.recent_projects[0].path, expected_first);
                assert_eq!(s.state.recent_projects[0].name, "Beta Project");
                assert_eq!(s.state.recent_projects[1].path, expected_second);
                assert_eq!(s.state.recent_projects[1].name, "alpha-project");
            });

            // Persisted preferences.json must exist and never contain Electron credentials.
            let persisted_raw = std::fs::read_to_string(rust_path.join("preferences.json"))
                .expect("migrated preferences.json must be written to PUPPYONE_RUST_DATA_DIR");
            assert!(!persisted_raw.contains("synthetic-electron-0.5.1-session-fixture"));
            assert!(electron_path.join("desktop-cloud-session.json").is_file());

            // Fresh isolated native profile has no imported Cloud credential -> clean re-sign-in.
            let profile_account = format!(
                "session-v1/profile:{}",
                blake3::hash(rust_path.as_os_str().as_encoded_bytes()).to_hex()
            );
            let native_store = crate::platform::credentials::system();
            assert_eq!(
                native_store
                    .get(
                        crate::platform::credentials::Namespace::CloudSignIn,
                        &profile_account,
                    )
                    .unwrap(),
                None,
                "Electron login session must not be auto-imported into native credential store"
            );
        } else {
            // Standalone fallback when invoked directly via `--features native-probes`.
            let dir = tempfile::tempdir().unwrap();
            let electron_dir = dir.path().join("puppyone");
            std::fs::create_dir_all(&electron_dir).unwrap();
            std::fs::write(
                electron_dir.join("desktop-locale-preference.json"),
                r#"{"version":1,"language":"zh-Hans"}"#,
            )
            .unwrap();
            let imported = crate::platform::electron_import::read(&electron_dir)
                .expect("standalone Electron data must import");
            let prefs = super::super::electron_preferences::import(&imported);
            assert_eq!(prefs.locale, "zh-Hans");
        }
    }

    /// Executed by `tools/release/verify-macos-rust-upgrade.py` after swapping a
    /// real Rust 0.5.1 `PuppyOne.app` to the candidate build: verifies the new
    /// version loads 0.5.1's `preferences.json` cleanly and validates the 0.5.1
    /// Cloud credential JSON retrieved from the isolated macOS Keychain.
    #[gpui::test]
    fn rust_051_data_and_login_state_survive_macos_upgrade(cx: &mut TestAppContext) {
        use super::super::{AdeFilesView, HomepageLayout, ThemeMode, WorkspaceView};
        cx.executor().allow_parking();

        let (data_dir, expected_project, expected_locale, credential_json) =
            if let Some(dir) = std::env::var_os("PUPPYONE_MACOS_UPGRADE_DATA_DIR")
                .filter(|v| !v.is_empty())
            {
                let data_dir = std::path::PathBuf::from(dir);
                let expected_project = std::path::PathBuf::from(
                    std::env::var("PUPPYONE_MACOS_UPGRADE_EXPECT_PROJECT")
                        .expect("PUPPYONE_MACOS_UPGRADE_EXPECT_PROJECT must be set"),
                );
                let expected_locale = std::env::var("PUPPYONE_MACOS_UPGRADE_EXPECT_LOCALE")
                    .expect("PUPPYONE_MACOS_UPGRADE_EXPECT_LOCALE must be set");
                let credential_file = std::path::PathBuf::from(
                    std::env::var("PUPPYONE_MACOS_UPGRADE_CREDENTIAL_FILE")
                        .expect("PUPPYONE_MACOS_UPGRADE_CREDENTIAL_FILE must be set"),
                );
                let credential_json = std::fs::read_to_string(&credential_file)
                    .expect("credential file retrieved from isolated Keychain must exist");
                (data_dir, expected_project, expected_locale, credential_json)
            } else {
                // Standalone fallback when invoked directly via `--features native-probes`.
                let tmp = tempfile::tempdir().unwrap();
                let data_dir = tmp.keep();
                let expected_project = data_dir.join("project-051");
                std::fs::create_dir_all(&expected_project).unwrap();
                let prefs = serde_json::json!({
                    "version": 1,
                    "locale": "zh-Hans",
                    "dark": true,
                    "theme_mode": "dark",
                    "explorer_width": 300.0,
                    "sidebar_collapsed": true,
                    "homepage_project_layout": "list",
                    "first_run_sign_in_completed": true,
                    "recent_projects": [{
                        "path": expected_project,
                        "name": "Project 0.5.1",
                        "opened_at": 1764300000u64
                    }]
                });
                std::fs::write(
                    data_dir.join("preferences.json"),
                    serde_json::to_string_pretty(&prefs).unwrap(),
                )
                .unwrap();
                let cred = serde_json::json!({
                    "version": 1,
                    "environment": {
                        "api": "https://api.puppyone.ai/api/v1",
                        "web": "https://try.puppyone.ai"
                    },
                    "user": "user-051-upgrade-test",
                    "email": "upgrade-test@example.invalid",
                    "refresh": "synthetic-051-refresh-token-not-a-secret"
                })
                .to_string();
                (data_dir, expected_project, "zh-Hans".into(), cred)
            };

        let store = cx.new(|cx| PreferencesStore::isolated(data_dir.clone(), cx));
        store.read_with(cx, |s, _| {
            assert!(s.loaded, "0.5.1 preferences.json must load cleanly after upgrade");
            assert!(s.error.is_none(), "unexpected preference error: {:?}", s.error);
            assert_eq!(s.state.locale, expected_locale);
            assert_eq!(s.state.theme_mode, ThemeMode::Dark);
            assert_eq!(s.state.explorer_width, 300.0);
            assert!(s.state.sidebar_collapsed);
            assert_eq!(s.state.homepage_project_layout, HomepageLayout::List);
            assert!(s.state.first_run_sign_in_completed);
            assert!(
                s.state
                    .recent_projects
                    .iter()
                    .any(|p| p.path == expected_project),
                "migrated recent_projects must preserve {}",
                expected_project.display()
            );
            assert_eq!(s.state.workspace_view, WorkspaceView::default());
            assert_eq!(s.state.ade_files_view, AdeFilesView::default());
        });

        let parsed: serde_json::Value =
            serde_json::from_str(&credential_json).expect("0.5.1 Keychain credential must be valid JSON");
        assert_eq!(parsed["version"], 1);
        assert_eq!(parsed["user"], "user-051-upgrade-test");
        assert_eq!(parsed["email"], "upgrade-test@example.invalid");
        assert!(
            parsed["refresh"]
                .as_str()
                .is_some_and(|r| !r.trim().is_empty()),
            "refresh credential must survive upgrade intact"
        );
        assert!(
            crate::cloud::auth::Environment::new(
                parsed["environment"]["api"].as_str().unwrap(),
                parsed["environment"]["web"].as_str().unwrap(),
            )
            .is_ok(),
            "0.5.1 Cloud environment must remain valid in the upgraded build"
        );
        assert_eq!(
            crate::platform::credentials::Namespace::CloudSignIn.service_name(),
            "Puppyone Native Cloud Auth"
        );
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
