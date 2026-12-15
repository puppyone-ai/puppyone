use super::*;
use crate::features::hosts::SharedFolder;

fn device(folders: serde_json::Value) -> Device {
    serde_json::from_value(serde_json::json!({
        "id": "d", "name": "Studio Mac", "folders": folders
    }))
    .unwrap()
}
fn status(state: &str, paused: bool, folders: Vec<SharedFolder>) -> HostStatus {
    HostStatus {
        state: state.into(),
        paused,
        folders,
        ..Default::default()
    }
}

#[test]
fn the_host_says_what_is_shared_and_the_catalog_says_what_opens_settings() {
    let mine = device(serde_json::json!([
        {"id": "a", "name": "notes", "state": "active", "capabilities": ["folder.read", "folder.write"]},
        {"id": "b", "name": "old", "state": "paused"}
    ]));
    assert_eq!(shared_rows(None, None), None);
    let from_catalog = shared_rows(None, Some(&mine)).unwrap();
    assert_eq!(from_catalog.len(), 1, "only active folders");
    assert!(from_catalog[0].writable && from_catalog[0].manageable);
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
fn sharing_status_and_presence_follow_the_page() {
    assert_eq!(sharing_status(None, None), t("common.status.loading"));
    let paused = status("online", true, vec![]);
    assert_eq!(
        sharing_status(Some(&paused), Some(2)),
        t("hosts.sharing.paused")
    );
    let outdated = status("outdated", true, vec![]);
    assert_eq!(
        sharing_status(Some(&outdated), None),
        t("hosts.sharing.outdated")
    );
    let online = status("online", false, vec![]);
    assert_eq!(
        sharing_status(Some(&online), Some(0)),
        t("hosts.settings.sharingOff")
    );
    assert_eq!(
        sharing_status(Some(&online), Some(2)),
        tf("hosts.settings.folderCount", &[("count", 2i64.into())])
    );
    let mut discovered = online.clone();
    discovered.registered = Some(crate::workspace::hosts::identity::Owner {
        account_id: "me".into(),
        device_id: "here".into(),
    });
    assert_eq!(
        sharing_status(Some(&discovered), Some(0)),
        format!("{} · {}", t("hosts.catalog.online"), t("hosts.paths.none"))
    );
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
