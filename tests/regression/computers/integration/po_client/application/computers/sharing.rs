use super::*;
use crate::cloud_access::account::responding_account_fixture;
use crate::server_access::{access::FolderAccess, identity::Owner};
use serde_json::json;
use std::sync::Mutex;

const DEVICE: &str = "e1624a39-bf19-489b-84d9-b3fc7e592199";
const FOLDER: &str = "a52e2675-f407-4db4-9541-7da23f87dcd5";

fn sharing(binding: &Binding) -> LocalServerStatus {
    LocalServerStatus {
        active: Some(Owner {
            account_id: binding.user.clone(),
            device_id: DEVICE.into(),
        }),
        deployment: Some(binding.environment.api().trim_end_matches('/').into()),
        supported: Some(FolderAccess::personal(true, true)),
        folders: vec![SharedFolder {
            name: "Work".into(),
            folder_id: FOLDER.into(),
            root_path: "Work".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn new_grants_are_fenced_by_session_profile_path_and_current_capabilities() {
    let (broker, _) = responding_account_fixture(Arc::new(|_| panic!("no HTTP")));
    let binding = broker.signed_in_binding().unwrap();
    let status = sharing(&binding);
    let folder = &status.folders[0];
    let mut stale = folder.clone();
    stale.writable = true;
    assert!(FolderChange::prepare(&status, &stale, true, Execution::default(), None).is_none());
    stale.root_path = "moved".into();
    assert!(FolderChange::prepare(&status, &stale, false, Execution::default(), None).is_none());
    assert!(FolderChange::prepare(&status, folder, true, Execution::default(), None).is_none());
    let change =
        FolderChange::prepare(&status, folder, true, Execution::default(), Some(&binding)).unwrap();
    assert!(change.cloud_first() && change.applies_to(&status, Some(&binding)));
    let mut other = binding.clone();
    other.epoch += 1;
    assert!(!change.applies_to(&status, Some(&other)));
    assert!(!change.applies_to(&status, None));
    let mut current = status.clone();
    current.active.as_mut().unwrap().device_id = "different".into();
    assert!(!change.applies_to(&current, Some(&binding)));
    let mut current = status.clone();
    current.paused = true;
    assert!(!change.applies_to(&current, Some(&binding)));
    let mut current = status.clone();
    current.folders[0].root_path = "Elsewhere".into();
    assert!(!change.applies_to(&current, Some(&binding)));
    let mut current = status.clone();
    current.supported = Some(FolderAccess::default());
    assert!(!change.applies_to(&current, Some(&binding)));
    assert!(change.publish(Some((broker, other))).is_err());
}

#[test]
fn a_local_restriction_does_not_need_an_active_account_and_clears_execution() {
    let (broker, _) = responding_account_fixture(Arc::new(|_| panic!("no HTTP")));
    let mut status = sharing(&broker.signed_in_binding().unwrap());
    status.paused = true;
    status.supported = Some(FolderAccess::default());
    let folder = &mut status.folders[0];
    folder.writable = true;
    folder.execution.agent = true;
    let folder = folder.clone();
    let change = FolderChange::prepare(&status, &folder, false, folder.execution, None).unwrap();
    assert!(!change.cloud_first());
    assert!(change.applies_to(&status, None));
    let (LocalCommand::SetAccess(access), Some(LocalCommand::SetExecution(execution))) =
        change.commands()
    else {
        panic!("missing local revocation")
    };
    assert!(!access.writable);
    assert_eq!(execution.execution, Execution::default());
    assert!(change.publish(None).is_err());
}

#[test]
fn cloud_approval_is_bound_to_a_fresh_revision_and_rejects_a_paused_registration() {
    for paused in [false, true] {
        let patches = Arc::new(Mutex::new(Vec::new()));
        let received = patches.clone();
        let (broker, _) = responding_account_fixture(Arc::new(move |request| {
            if request.method == http::Method::GET {
                assert_eq!(request.path, "/hosts");
                return Ok(json!({"devices":[{
                    "id": DEVICE, "name":"Desktop", "platform":"windows",
                    "state":"active", "online":true, "inbound_paused":paused,
                    "folders":[{"id":FOLDER,"name":"Work","revision":32,
                        "capabilities":["folder.read"],"state":"active"}]
                }]}));
            }
            assert_eq!(request.method, http::Method::PATCH);
            assert_eq!(
                request.path,
                format!("/hosts/devices/{DEVICE}/folders/{FOLDER}")
            );
            received.lock().unwrap().push(request.body.clone().unwrap());
            Ok(json!({}))
        }));
        let binding = broker.signed_in_binding().unwrap();
        let status = sharing(&binding);
        let change = FolderChange::prepare(
            &status,
            &status.folders[0],
            true,
            Execution::default(),
            Some(&binding),
        )
        .unwrap();
        let result = change.publish(Some((broker, binding)));
        if paused {
            assert!(result.is_err());
            assert!(patches.lock().unwrap().is_empty());
        } else {
            result.unwrap();
            assert_eq!(
                *patches.lock().unwrap(),
                vec![json!({
                    "name":"Work","writable":true,"agent":false,"git":false,"terminal":false,"expected_revision":32
                })]
            );
        }
    }
}
