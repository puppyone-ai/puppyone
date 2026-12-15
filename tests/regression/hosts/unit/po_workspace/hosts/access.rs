use super::*;
use Capability::*;

#[test]
fn explicit_folder_selection_is_strict_while_new_machine_selection_prefers_agent() {
    use super::super::remote::Device;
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

#[test]
fn verified_owners_use_native_agents_even_without_a_guest_sandbox() {
    use super::AgentAuthority::{CloudOwner, Guest, PersonalOwner};
    assert_eq!(
        FolderAccess::for_host(true, false, PersonalOwner, true).capabilities(),
        [Read, Write, Agent]
    );
    assert_eq!(
        FolderAccess::for_host(true, false, PersonalOwner, false).capabilities(),
        [Read, Write]
    );
    assert!(
        FolderAccess::for_host(false, true, PersonalOwner, true)
            .capabilities()
            .is_empty()
    );
    let managed = FolderAccess::for_host(false, false, CloudOwner, true);
    assert_eq!(managed.capabilities(), [Read, Write, Agent]);
    assert_eq!(
        FolderAccess::for_host(false, false, CloudOwner, false).capabilities(),
        [Read, Write]
    );
    assert_eq!(
        FolderAccess::for_host(true, false, Guest, true).capabilities(),
        [Read, Write]
    );
    assert_eq!(
        FolderAccess::for_host(true, true, Guest, false).capabilities(),
        [Read, Write, Shell, Git]
    );
    let grants = FolderAccess::personal(true, true).execution;
    assert_eq!(
        managed.restrict_execution(grants),
        Execution {
            agent: true,
            ..Default::default()
        }
    );
}

#[test]
fn guest_execution_needs_both_file_grants_and_a_supported_sandbox() {
    for mask in 0..32 {
        let grants: Vec<_> = [Read, Write, Shell, Git, Agent]
            .into_iter()
            .enumerate()
            .filter_map(|(i, cap)| (mask & (1 << i) != 0).then_some(cap))
            .collect();
        let offered = FolderAccess::from_grants(&grants);
        assert_eq!(offered.read, mask & 1 == 1);
        assert_eq!(offered.write, mask & 3 == 3);
        assert_eq!(offered.execution.terminal, mask & 7 == 7);
        assert_eq!(offered.execution.git, mask & 11 == 11);
        assert_eq!(offered.execution.agent, mask & 19 == 19);
        assert_eq!(FolderAccess::from_grants(&offered.capabilities()), offered);
    }
    assert_eq!(
        FolderAccess::personal(true, false).capabilities(),
        [Read, Write]
    );
    assert!(
        FolderAccess::personal(false, true)
            .capabilities()
            .is_empty()
    );
    assert!(
        !FolderAccess::personal(true, false).permits_execution(Execution {
            agent: true,
            ..Default::default()
        })
    );
}
