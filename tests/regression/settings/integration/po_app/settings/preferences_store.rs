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

#[gpui::test]
fn legacy_attached_devices_are_upgraded_once_even_without_settings_edits(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preferences.json");
    std::fs::write(&path, r#"{"local_iphone_owners":["local","account"]}"#).unwrap();
    let store = cx.new(|cx| PreferencesStore::isolated(dir.path().to_owned(), cx));
    let (local, account) = store.read_with(cx, |store, _| {
        let book = &store.state.attached_devices;
        (book.apple("local").unwrap(), book.apple("account").unwrap())
    });
    assert_ne!(local, account);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !store.read_with(cx, |s, _| s.drained()) {
        assert!(std::time::Instant::now() < deadline);
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let text = std::fs::read_to_string(path).unwrap();
    assert!(!text.contains("local_iphone_owners"));
    let restored = Preferences::from_stored(serde_json::from_str(&text).unwrap()).unwrap();
    assert_eq!(restored.attached_devices.apple("local"), Some(local));
    assert_eq!(restored.attached_devices.apple("account"), Some(account));
}
