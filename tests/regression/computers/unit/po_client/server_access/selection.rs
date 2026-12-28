#[test]
fn explicit_folder_selection_is_strict_while_new_machine_selection_prefers_agent() {
    use super::{Capability::*, Device};
    let mut device: Device = serde_json::from_value(serde_json::json!({
        "id": "a", "name": "Office", "state": "active", "online": true,
        "folders": [
            {"id": "notes", "name": "Work", "state": "active", "capabilities": ["folder.read"]},
            {"id": "code", "name": "Work", "state": "active",
             "capabilities": ["folder.read", "folder.write", "folder.agent", "folder.future"]}
        ]
    }))
    .unwrap();
    assert_eq!(device.resolve_folder(None, Read).unwrap().id, "code");
    assert_eq!(
        device.resolve_folder(Some("NOTES"), Read).unwrap().id,
        "notes"
    );
    assert!(device.resolve_folder(Some("notes"), Agent).is_none());
    assert!(device.resolve_folder(Some("gone"), Read).is_none());
    assert!(device.resolve_folder(Some(""), Agent).is_none());
    assert!(device.resolve_folder(Some("code"), Shell).is_none());
    assert_eq!(device.resolve_folder(None, Agent).unwrap().id, "code");
    device.folders[1].state = "paused".into();
    assert!(device.resolve_folder(Some("code"), Read).is_none());
    assert!(device.resolve_folder(None, Agent).is_none());
    assert_eq!(device.resolve_folder(None, Read).unwrap().id, "notes");
    device.state = "paused".into();
    assert!(device.resolve_folder(None, Read).is_none());
    device.state = "active".into();
    device.online = false;
    assert!(device.resolve_folder(Some("notes"), Read).is_none());
}
