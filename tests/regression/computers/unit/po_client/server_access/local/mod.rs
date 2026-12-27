use super::*;
use crate::server_access::{access::Execution, identity::Owner};
use serde_json::json;

#[test]
fn local_handshake_fences_profile_and_legacy_version() {
    let id = uuid::Uuid::new_v4();
    let status = json!({"hostProtocol":control::SERVER_PROTOCOL,"machineId":id});
    assert!(verify_status(&status, "test", |machine| machine == id).is_ok());
    assert!(verify_status(&status, "test", |_| false).is_err());
    assert!(verify_status(&json!({"appVersion":"test"}), "test", |_| false).is_ok());
    assert!(verify_status(&json!({"appVersion":"old"}), "test", |_| true).is_err());
    assert!(
        verify_status(
            &json!({"appVersion":"test","hostProtocol":null}),
            "test",
            |_| true
        )
        .is_err()
    );
    assert!(
        verify_status(
            &json!({"appVersion":"test","machineId":"unknown"}),
            "test",
            |_| true
        )
        .is_err()
    );
}

#[test]
fn the_local_server_wire_contract_does_not_follow_rust_renames() {
    let registration = Registration {
        account_id: "account".into(),
        generation: "3:4".into(),
        name: "Windows".into(),
    };
    let identity = json!({"accountId":"account","generation":"3:4","name":"Windows"});
    assert_eq!(
        LocalCommand::Reconnect(registration.clone()).encode(),
        ("reconnect", identity.clone())
    );
    let mut presence = identity;
    presence["personalHome"] = json!(true);
    assert_eq!(
        LocalCommand::EnsurePresence(registration).encode(),
        ("ensurePresence", presence)
    );
    let update = FolderUpdate {
        owner: Owner {
            account_id: "account".into(),
            device_id: "pc".into(),
        },
        name: "Work".into(),
        folder_id: "directory".into(),
        writable: true,
        execution: Execution {
            terminal: false,
            git: false,
            agent: true,
        },
    };
    let body = json!({"accountId":"account","deviceId":"pc","name":"Work","folderId":"directory",
        "writable":true, "terminal":false, "git":false, "agent":true});
    assert_eq!(
        LocalCommand::SetAccess(update.clone()).encode(),
        ("registrySetAccess", body.clone())
    );
    assert_eq!(
        LocalCommand::SetExecution(update.clone()).encode(),
        ("registrySetExecution", body.clone())
    );
    assert_eq!(
        LocalCommand::EnableOwnerPath(update).encode(),
        ("registryEnableOwnerPath", body)
    );
}
