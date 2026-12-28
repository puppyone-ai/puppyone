use super::*;
use crate::application::computers::{Operation, PeerPresence, parse_catalog};
use serde_json::{Value, json};

const DEVICE: &str = "43124816-c549-4a0d-9608-88ae1778aad8";
const REGISTRATION: &str = "12134816-c549-4a0d-9608-88ae1778aad8";
const OTHER: &str = "22224816-c549-4a0d-9608-88ae1778aad8";
const PATH: &str = "55554816-c549-4a0d-9608-88ae1778aad8";

fn computer() -> Value {
    json!({
        "id":REGISTRATION,"device_id":DEVICE,"name":"  Windows  ","platform":"win32",
        "state":"active","online":true, "last_seen_at":"2026-12-24T09:00:00.123456+08:00",
        "folders":[{"id":PATH,"name":"Project","state":"active","is_home":true,
        "capabilities":["folder.read","folder.write","folder.agent","folder.shell"]}]
    })
}
fn read(directory: &mut ComputerDirectory, rows: &[Value]) {
    let revision = directory.begin().unwrap();
    assert_eq!(
        directory.finish(
            revision,
            Ok(parse_catalog(&json!({"devices": rows})).unwrap())
        ),
        Some(false)
    );
}

#[test]
fn windows_without_folders_is_visible_with_no_local_server_and_offline_is_visible_too() {
    let mut dir = ComputerDirectory::default();
    let mut row = computer();
    row["folders"] = json!([]);
    read(&mut dir, &[row.clone()]);
    assert_eq!(dir.registration(DEVICE), Some(REGISTRATION));
    assert!(dir.peer(DEVICE).unwrap().paths.is_empty());
    let summaries = dir.summaries();
    assert_eq!(summaries[0].name, "Windows");
    assert_eq!(summaries[0].status, PeerPresence::Online);
    assert_eq!(summaries[0].last_seen_at, Some(1798074000123));
    row["routes"] = json!([]);
    read(&mut dir, &[row.clone()]);
    assert_eq!(dir.summaries()[0].status, PeerPresence::Offline);
    assert_eq!(dir.registration(DEVICE), None);
    row["inbound_paused"] = json!(true);
    read(&mut dir, &[row]);
    assert_eq!(dir.summaries()[0].status, PeerPresence::Paused);
}

#[test]
fn stale_metadata_has_no_live_route_and_an_authoritative_denial_clears_even_its_name() {
    let mut dir = ComputerDirectory::default();
    read(&mut dir, &[computer()]);
    let revision = dir.begin().unwrap();
    dir.finish(revision, Err(DirectoryFailure::Unavailable))
        .unwrap();
    assert_eq!(dir.summaries()[0].status, PeerPresence::Offline);
    assert!(dir.peer(DEVICE).is_none());
    assert!(
        !dir.registry()
            .relay(DEVICE)
            .unwrap()
            .availability(Operation::Agent(PATH))
            .ready()
    );
    assert!(
        dir.registry()
            .relay(DEVICE)
            .unwrap()
            .screen_registration()
            .is_none()
    );
    for status in [401, 403, 404, 410] {
        read(&mut dir, &[computer()]);
        let revision = dir.begin().unwrap();
        dir.finish(
            revision,
            Err(DirectoryFailure::from_catalog("denied", status)),
        )
        .unwrap();
        assert!(dir.summaries().is_empty());
    }
    for status in [0, 408, 425, 429, 499, 503] {
        assert_eq!(
            DirectoryFailure::from_catalog("", status),
            DirectoryFailure::Unavailable
        );
    }
}

#[test]
fn logout_and_revocation_fence_old_responses_even_on_same_user_signin() {
    let mut dir = ComputerDirectory::default();
    let old = dir.begin().unwrap();
    dir.reset();
    let new = dir.begin().unwrap();
    assert_ne!(old, new);
    assert_eq!(dir.finish(old, Ok(vec![])), None);
    dir.finish(
        new,
        Ok(parse_catalog(&json!({"devices":[computer()]})).unwrap()),
    )
    .unwrap();
    assert_eq!(dir.peers().count(), 1);
    let retry = dir.begin().unwrap();
    assert!(dir.remove(DEVICE).is_some());
    assert_eq!(dir.finish(retry, Ok(vec![])), None);
    assert!(dir.peers().next().is_none());
}

#[test]
fn conflicting_canonical_or_registration_addresses_never_depend_on_wire_order() {
    let mut dir = ComputerDirectory::default();
    let good = computer();
    for (key, replacement) in [("id", OTHER), ("device_id", OTHER), ("name", "Conflicting")] {
        let mut other = good.clone();
        other[key] = json!(replacement);
        read(&mut dir, &[good.clone(), other.clone()]);
        assert!(dir.summaries().is_empty());
        read(&mut dir, &[other, good.clone()]);
        assert!(dir.summaries().is_empty());
    }
    read(&mut dir, &[good.clone(), good]);
    assert_eq!(dir.summaries().len(), 1);
}

#[test]
fn a_projects_cloud_computers_share_its_address_and_all_stay_listed() {
    let mut files = computer();
    files["device_id"] = json!(format!("vm:{DEVICE}"));
    let mut agents = files.clone();
    agents["id"] = json!(OTHER);
    let listed = parse_catalog(&json!({"devices": [files, agents]})).unwrap();
    let ids: Vec<_> = listed.iter().map(|d| d.registration()).collect();
    assert_eq!(ids, [REGISTRATION, OTHER]);
    assert!(listed.iter().all(|d| d.matches_address(&format!("vm:{DEVICE}"))));
}

#[test]
fn rollout_and_malformed_grants_never_hide_the_machine_or_add_permissions() {
    let mut dir = ComputerDirectory::default();
    let mut row = computer();
    row["client_disabled"] = json!(["screen.control", "agent"]);
    row["folders"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": OTHER}));
    read(&mut dir, &[row.clone()]);
    let view = &dir.summaries()[0];
    assert!(view.screen_control_disabled && !view.screen_disabled);
    assert_eq!(view.folders.len(), 1);
    assert!(!view.folders[0].agent && view.folders[0].terminal);
    row["folders"][1] = row["folders"][0].clone();
    read(&mut dir, &[row]);
    assert!(dir.summaries()[0].folders.is_empty());
}

#[test]
fn a_new_registration_or_more_restrictive_grant_retires_open_paths() {
    let mut dir = ComputerDirectory::default();
    read(&mut dir, &[computer()]);
    let snapshot = |row: Value| parse_catalog(&json!({"devices":[row]})).unwrap();
    assert!(dir.retired_paths(&snapshot(computer())).is_empty());
    let mut replacement = computer();
    replacement["id"] = json!(OTHER);
    let mut download_only = computer();
    download_only["folders"][0]["capabilities"] = json!(["folder.read"]);
    let mut renewed = computer();
    renewed["folders"][0]["revision"] = json!(2);
    for row in [replacement, download_only, renewed] {
        assert_eq!(dir.retired_paths(&snapshot(row)), vec![PATH]);
    }
    assert_eq!(dir.retired_paths(&[]), vec![PATH]);
}

#[test]
fn repeated_pages_across_a_disconnect_keep_only_an_offline_row() {
    let mut dir = ComputerDirectory::default();
    let mut offline = computer();
    offline["online"] = json!(false);
    for pages in [[offline.clone(), computer()], [computer(), offline]] {
        read(&mut dir, &pages);
        assert_eq!(dir.peers().count(), 1);
        assert_eq!(dir.summaries()[0].status, PeerPresence::Offline);
        assert!(dir.registration(DEVICE).is_none());
    }
}

#[test]
fn exported_folder_revisions_survive_the_javascript_integer_boundary() {
    let mut dir = ComputerDirectory::default();
    let mut row = computer();
    row["folders"][0]["revision"] = json!(i64::MAX);
    read(&mut dir, &[row]);
    let rows = serde_json::to_value(dir.summaries()).unwrap();
    assert_eq!(rows[0]["folders"][0]["revision"], i64::MAX.to_string());
}
