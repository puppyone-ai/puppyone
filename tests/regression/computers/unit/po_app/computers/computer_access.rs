use super::*;
use crate::features::computers::SharedFolder;

fn device(folders: serde_json::Value) -> Device {
    serde_json::from_value(serde_json::json!({
        "id": "d", "name": "Studio Mac", "folders": folders
    }))
    .unwrap()
}
fn status(state: &str, paused: bool, folders: Vec<SharedFolder>) -> LocalServerStatus {
    LocalServerStatus {
        state: state.into(),
        paused,
        folders,
        ..Default::default()
    }
}

#[test]
fn the_server_says_what_is_shared_and_the_directory_says_what_opens_settings() {
    let mine = device(serde_json::json!([
        {"id": "a", "name": "notes", "state": "active", "capabilities": ["folder.read", "folder.write"]},
        {"id": "b", "name": "old", "state": "paused"}
    ]));
    assert_eq!(shared_rows(None, None), None);
    let from_catalog = shared_rows(None, Some(&mine)).unwrap();
    assert_eq!(from_catalog.len(), 1, "only active folders");
    assert!(from_catalog[0].access.write && from_catalog[0].manageable);
    let host = status(
        "online",
        false,
        vec![SharedFolder {
            folder_id: "c".into(),
            name: "new".into(),
            ..Default::default()
        }],
    );
    let rows = shared_rows(Some(&host), Some(&mine)).unwrap();
    assert_eq!(rows[0].name, "new");
    assert!(!rows[0].manageable, "not in the catalog yet");
    assert!(!no_folders(Some(&rows), Some(&host), Some("d")));
    assert!(no_folders(Some(&[]), Some(&host), Some("d")));
    assert!(no_folders(None, Some(&status("off", false, vec![])), None));
}

#[test]
fn connections_are_independent_of_folders_and_screen_access() {
    assert_eq!(connection_status(None), t("common.status.loading"));
    for (state, paused, key) in [
        ("online", true, "hosts.sharing.paused"),
        ("outdated", true, "hosts.sharing.outdated"),
        ("off", false, "hosts.settings.accessOff"),
        ("online", false, "hosts.settings.accessOn"),
        ("connecting", false, "hosts.sharing.connecting"),
        ("offline", false, "hosts.sharing.reconnecting"),
    ] {
        assert_eq!(
            connection_status(Some(&status(state, paused, vec![]))),
            t(key)
        );
    }
}

#[test]
fn counts_cover_only_folders_that_grant_each_operation() {
    let rights = |caps: &str| {
        let caps: Vec<_> = caps
            .split_whitespace()
            .map(|c| format!("folder.{c}"))
            .collect();
        device(serde_json::json!([{"id":"f", "name":"docs", "capabilities":caps}])).folders[0]
            .access()
    };
    let view = rights("read agent");
    assert_eq!(permission_labels([view]), t("hosts.catalog.readOnly"));
    assert!(permission_labels([rights("write shell")]).is_empty());
    assert_eq!(
        permission_labels([
            view,
            rights("read write agent shell git"),
            rights("read write agent")
        ]),
        format!(
            "{} (2) · {} (2) · {} (1) · {} (1)",
            t("hosts.catalog.editable"),
            t("hosts.tools.agent"),
            t("hosts.tools.terminal"),
            t("settings.sidebar.git")
        )
    );
}

#[test]
fn presence_follows_last_seen_time() {
    let now = 1_800_000_000;
    assert_eq!(presence(true, None, now), t("hosts.catalog.online"));
    assert_eq!(presence(false, None, now), t("hosts.catalog.offline"));
    assert_eq!(
        presence(false, Some("never"), now),
        t("hosts.catalog.offline")
    );
    let at = |seconds: i64| {
        chrono::DateTime::from_timestamp(now - seconds, 0)
            .unwrap()
            .to_rfc3339()
    };
    let seen = |time: String| tf("hosts.catalog.lastSeen", &[("time", time.into())]);
    assert_eq!(
        presence(false, Some(&at(5 * 60)), now),
        seen(localization::relative_past(5, TimeUnit::Minute))
    );
    assert_eq!(
        presence(false, Some(&at(3 * 3600)), now),
        seen(localization::relative_past(3, TimeUnit::Hour))
    );
    assert_eq!(
        presence(false, Some(&at(5 * 86_400)), now),
        seen(localization::relative_past(5, TimeUnit::Day))
    );
}
