use super::*;

#[test]
fn the_last_remote_folder_is_remembered_per_account_until_left() {
    let temp = tempfile::tempdir().unwrap();
    let entry = Recent {
        deployment: "https://api.puppyone.ai/api/v1".into(),
        account_id: "1E8A6C52-2222-4B3A-9C3F-6B5A4C3D2E1F".into(),
        device_id: "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f".into(),
        folder_id: "6f2c9f43-3c1b-4a8e-9c4e-1a2b3c4d5e6f".into(),
        name: " notes ".into(),
        computer_name: "Studio Mac".into(),
        writable: true,
    };
    let stored = serde_json::to_value(&entry).unwrap();
    assert_eq!(stored["hostName"], "Studio Mac");
    assert!(stored.get("computerName").is_none());
    record(temp.path(), entry.clone());
    let account = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";
    let last = last_active(temp.path(), &entry.deployment, account).unwrap();
    assert_eq!(last.computer_name, entry.computer_name);
    assert_eq!(
        (last.name.as_str(), last.account_id.as_str()),
        ("notes", account)
    );
    assert!(last_active(temp.path(), "https://other/api/v1", account).is_none());
    clear_last_active(temp.path(), &entry.deployment, account);
    assert!(last_active(temp.path(), &entry.deployment, account).is_none());
    // Not three ids: never kept.
    record(
        temp.path(),
        Recent {
            folder_id: "../x".into(),
            ..entry
        },
    );
    assert!(load(temp.path()).0.iter().all(|r| r.folder_id != "../x"));
}
