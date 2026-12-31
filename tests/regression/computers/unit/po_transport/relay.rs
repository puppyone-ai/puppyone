use super::TunnelTarget;

const ID: &str = "0a62b59a-8b1a-40db-9239-6b660a77a6be";
const API: &str = "https://api.example.test/api/v1";

#[test]
fn folder_and_computer_use_different_proofs_even_when_the_ids_are_identical() {
    let folder = TunnelTarget::Folder(ID.to_owned());
    let computer = TunnelTarget::Computer(ID.to_owned());
    let (url, scope) = folder.endpoint(API, None).unwrap();
    assert_eq!(
        url.as_str(),
        format!("wss://api.example.test/api/v1/hosts/folders/{ID}/tunnel")
    );
    assert_eq!(scope, ID);
    let (url, scope) = computer
        .endpoint(API, Some("https://relay.example.test"))
        .unwrap();
    assert_eq!(
        url.as_str(),
        format!("wss://relay.example.test/api/v1/hosts/devices/{ID}/tunnel")
    );
    assert_eq!(scope, format!("device-exec-v1:{ID}"));
    let (url, scope) = TunnelTarget::Apps(ID.into()).endpoint(API, None).unwrap();
    assert_eq!(
        url.as_str(),
        format!("wss://api.example.test/api/v1/hosts/devices/{ID}/apps")
    );
    assert_eq!(scope, format!("apps-v1:{ID}"));
}

#[test]
fn tunnel_addresses_reject_cleartext_downgrades_and_malformed_inputs() {
    let target = TunnelTarget::Folder(ID.to_uppercase());
    let (url, scope) = target
        .endpoint(API, Some("wss://relay.example.test:8443"))
        .unwrap();
    assert_eq!(
        url.as_str(),
        format!("wss://relay.example.test:8443/api/v1/hosts/folders/{ID}/tunnel")
    );
    assert_eq!(scope, ID);
    for bad in [
        "not-an-origin",
        "file:///tmp/relay",
        "http://relay.example.test",
        "ws://relay.example.test",
        "https://user@wrong.test",
        "https://r.test/?q=1",
        "https://r.test/#frag",
    ] {
        assert!(target.endpoint(API, Some(bad)).is_err());
    }
    for id in [format!("{ID}/x"), "12345".into(), ID.replace('-', "")] {
        assert!(TunnelTarget::Computer(id).endpoint(API, None).is_err());
    }
    let (url, _) = target
        .endpoint("http://127.0.0.1:8900/api/v1", Some(""))
        .unwrap();
    assert_eq!(url.scheme(), "ws");
}
