use super::*;
use core::prelude::v1::test;

#[test]
fn dom_storage_keys_and_values_decode_both_encodings() {
    assert_eq!(
        storage_key(b"_file://\0\x01puppyone.desktop.explorerWidth").as_deref(),
        Some("puppyone.desktop.explorerWidth")
    );
    assert_eq!(storage_key(b"_https://example.com\0\x01x"), None);
    assert_eq!(storage_key(b"META:file://"), None);
    assert_eq!(decode(b"\x01true").as_deref(), Some("true"));
    let utf16: Vec<u8> = std::iter::once(0)
        .chain("中文".encode_utf16().flat_map(|u| u.to_le_bytes()))
        .collect();
    assert_eq!(decode(&utf16).as_deref(), Some("中文"));
    assert_eq!(decode(b"\x00\x01"), None);
}

#[test]
fn the_product_data_directory_is_read_without_its_lock() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
            dir.path().join("desktop-workspace-state.json"),
            r#"{"version":7,"lastActiveWorkspacePath":"/p/b",
               "recentWorkspaces":[
                 {"path":"/p/a","name":"A","lastOpenedAt":"2026-10-29T13:08:51.265Z"},
                 {"path":"/p/b","name":"b-folder","displayName":"B","lastOpenedAt":"2026-10-28T00:00:00Z"}]}"#,
        )
        .unwrap();
    std::fs::write(
        dir.path().join("desktop-locale-preference.json"),
        r#"{"version":1,"language":"zh-Hans"}"#,
    )
    .unwrap();
    // A real Chromium-format LevelDB with the product's keys.
    let ldb = dir.path().join("Local Storage/leveldb");
    std::fs::create_dir_all(&ldb).unwrap();
    {
        let mut db = rusty_leveldb::DB::open(&ldb, rusty_leveldb::Options::default()).unwrap();
        db.put(
            b"_file://\0\x01puppyone.desktop.sidebarCollapsed",
            b"\x01true",
        )
        .unwrap();
        db.put(b"_https://other\0\x01secret", b"\x01no").unwrap();
        db.flush().unwrap();
    }
    // The running app's lock does not stop the import.
    std::fs::write(ldb.join("LOCK"), b"").unwrap();
    let data = read(dir.path()).unwrap();
    assert_eq!(
        data.recent
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["B", "A"]
    );
    assert_eq!(data.recent[1].opened_at, 1_793_279_331);
    assert_eq!(data.language.as_deref(), Some("zh-Hans"));
    assert_eq!(
        data.storage
            .get("puppyone.desktop.sidebarCollapsed")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(data.storage.len(), 1);
    assert!(read(&dir.path().join("absent")).is_none());
    // An old registry's obsolete local Project id is not carried over;
    // the folder is.
    std::fs::write(
        dir.path().join("desktop-workspace-state.json"),
        r#"{"version":3,"lastActiveWorkspacePath":"/p/legacy",
               "recentWorkspaces":[{"workspaceInstanceId":"instance-legacy",
                 "projectId":"obsolete-local-project-id","path":"/p/legacy","name":"Legacy"}]}"#,
    )
    .unwrap();
    let legacy = read(dir.path()).unwrap();
    assert_eq!(
        (
            legacy.recent[0].path.as_path(),
            legacy.recent[0].name.as_str()
        ),
        (Path::new("/p/legacy"), "Legacy")
    );
}

#[test]
fn default_dir_resolves_canonical_lowercase_channel_dirs_and_legacy_fallback() {
    use crate::platform::{build_identity::Channel, os::Os};
    let home = tempfile::tempdir().unwrap();
    let support = match Os::current() {
        Os::Macos => home.path().join("Library/Application Support"),
        Os::Windows => home.path().join("AppData/Roaming"),
        Os::Linux | Os::Other => home.path().join(".config"),
    };
    std::fs::create_dir_all(&support).unwrap();

    // When neither directory exists yet, canonical lowercase names are returned.
    assert_eq!(
        default_dir_for(home.path(), Channel::Stable),
        support.join("puppyone")
    );
    assert_eq!(
        default_dir_for(home.path(), Channel::Internal),
        support.join("puppyone-internal")
    );

    // When `puppyone` exists, Stable and Dev resolve to it, and Internal falls back to it.
    std::fs::create_dir_all(support.join("puppyone")).unwrap();
    assert_eq!(
        default_dir_for(home.path(), Channel::Stable),
        support.join("puppyone")
    );
    assert_eq!(
        default_dir_for(home.path(), Channel::Internal),
        support.join("puppyone")
    );

    // When `puppyone-internal` exists, Internal prefers it over `puppyone`.
    std::fs::create_dir_all(support.join("puppyone-internal")).unwrap();
    assert_eq!(
        default_dir_for(home.path(), Channel::Internal),
        support.join("puppyone-internal")
    );
}

#[test]
fn windows_electron_roaming_import_preserves_source_data_untouched() {
    use crate::platform::{build_identity::Channel, os::Os};
    let home = tempfile::tempdir().unwrap();
    let roaming = match Os::current() {
        Os::Windows => home.path().join("AppData").join("Roaming"),
        Os::Macos => home.path().join("Library").join("Application Support"),
        Os::Linux | Os::Other => home.path().join(".config"),
    };
    let electron_dir = roaming.join("puppyone");
    std::fs::create_dir_all(&electron_dir).unwrap();
    let workspace_json = r#"{"version":7,"lastActiveWorkspacePath":"D:\\project\\puppyone","recentWorkspaces":[{"path":"D:\\project\\puppyone","name":"puppyone","lastOpenedAt":"2026-11-28T10:00:00.000Z"}]}"#;
    let locale_json = r#"{"version":1,"language":"zh-Hans"}"#;
    let ws_path = electron_dir.join("desktop-workspace-state.json");
    let locale_path = electron_dir.join("desktop-locale-preference.json");
    std::fs::write(&ws_path, workspace_json).unwrap();
    std::fs::write(&locale_path, locale_json).unwrap();

    let resolved = default_dir_for(home.path(), Channel::Stable);
    assert_eq!(resolved, electron_dir);
    let imported = read(&resolved).expect("existing Electron data must import");
    assert_eq!(imported.language.as_deref(), Some("zh-Hans"));
    assert_eq!(imported.recent.len(), 1);
    assert_eq!(imported.recent[0].name, "puppyone");
    // Importing must never modify or delete the source Electron userData files.
    assert_eq!(std::fs::read_to_string(&ws_path).unwrap(), workspace_json);
    assert_eq!(std::fs::read_to_string(&locale_path).unwrap(), locale_json);
}
