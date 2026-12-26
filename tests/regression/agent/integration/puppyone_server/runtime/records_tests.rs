use super::*;
use crate::runtime::config::KeyStorage;
use crate::runtime::file_keys::{FileKeys, key_dir};
use crate::runtime::testing::{ACCOUNT, API, DEVICE, provision};
use po_client::server_access::identity::{
    CALLER_DEVICE_HEADER, CALLER_SIGNATURE_HEADER, CALLER_TIMESTAMP_HEADER, Owner,
    caller_request_payload,
};
use std::path::PathBuf;

fn config(data_dir: PathBuf, records: Records, deployment: Option<&str>) -> ServerConfig {
    ServerConfig {
        data_dir,
        version: "0.6.0".into(),
        deployment: deployment.map(str::to_string),
        keys: KeyStorage::Files,
        records,
        gated: false,
        enrollment: None,
        cli_manifest: None,
    }
}

/// A provisioned cloud computer's records go to the Cloud under its own
/// device, each request signed with its device key over the method, the
/// path and the body (the signature the Cloud checks for every device
/// call).
#[test]
fn a_cloud_computers_records_go_to_the_cloud_signed_by_its_device() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let workspace = data_dir.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision(&data_dir, &workspace);
    let keys = FileKeys::shared(key_dir(&data_dir));

    let RecordsLocation::Cloud(endpoint) =
        records_location(&config(data_dir.clone(), Records::Cloud, Some(API)), keys.clone()).unwrap()
    else {
        panic!("cloud records");
    };
    assert_eq!(
        endpoint.base_url,
        format!("{API}/hosts/devices/{DEVICE}/chat-records")
    );
    let body = br#"{"start_sequence":1}"#;
    let headers = (endpoint.sign)("POST", "/api/v1/hosts/devices/x/chat-records/sessions/s1/events", body);
    let header = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .unwrap()
    };
    assert_eq!(header(CALLER_DEVICE_HEADER), DEVICE);
    assert_eq!(header(OWNER_HEADER), ACCOUNT);
    let target = records_target(
        "POST",
        "/api/v1/hosts/devices/x/chat-records/sessions/s1/events",
        body,
    );
    assert!(target.starts_with("POST /api/v1/hosts/devices/x/chat-records/sessions/s1/events sha256:"));
    let payload = caller_request_payload(
        ACCOUNT,
        DEVICE,
        RECORDS_SCOPE,
        &target,
        header(CALLER_TIMESTAMP_HEADER).parse().unwrap(),
    );
    let identity = DeviceIdentity::new(
        state_dir(&data_dir).join("host-device-identity.json"),
        keys(),
        API,
    );
    let owner = Owner {
        account_id: ACCOUNT.into(),
        device_id: DEVICE.into(),
    };
    // Ed25519 signatures are deterministic: the same key signs the same
    // payload the same way.
    assert_eq!(header(CALLER_SIGNATURE_HEADER), identity.sign(&owner, &payload).unwrap());
}

/// Local records stay local; Cloud records are refused for a Host that is
/// no device yet, or that was provisioned for another Cloud.
#[test]
fn cloud_records_need_a_provisioned_device_of_the_same_cloud() {
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let keys = FileKeys::shared(key_dir(&data_dir));
    assert!(matches!(
        records_location(&config(data_dir.clone(), Records::Local, None), keys.clone()),
        Ok(RecordsLocation::Local)
    ));
    assert!(
        records_location(&config(data_dir.clone(), Records::Cloud, Some(API)), keys.clone())
            .err()
            .unwrap()
            .contains("provision")
    );
    let workspace = data_dir.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision(&data_dir, &workspace);
    assert!(
        records_location(
            &config(data_dir, Records::Cloud, Some("https://staging.puppyone.ai/api/v1")),
            keys
        )
        .err()
        .unwrap()
        .contains("provisioned for")
    );
}
