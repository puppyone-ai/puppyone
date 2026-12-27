use super::*;
use serde_json::json;

const API: &str = "https://qubits-api.puppyone.ai";

#[test]
fn only_a_missing_bundled_endpoint_can_select_legacy_defaults() {
    for base in [API, "https://api.puppyone.ai/api/v1"] {
        let deployment = Deployment::discover(base, 404, &Value::Null).unwrap();
        assert_eq!(deployment.source, Source::Legacy);
        assert_eq!(deployment.directories, ComputerDirectories::Both);
        for status in [200, 302, 401, 403, 429, 500, 503] {
            assert!(Deployment::discover(base, status, &Value::Null).is_none());
        }
    }
    for base in [
        "https://api.puppyone.ai.other.test",
        "http://api.puppyone.ai",
        "https://api.puppyone.ai:8443",
        "https://qubits-api.puppyone.ai/tenant",
        "https://api.local",
    ] {
        assert!(Deployment::discover(base, 404, &Value::Null).is_none());
    }
}

#[test]
fn published_flags_are_independent_and_survive_projection() {
    for (personal, cloud, expected) in [
        (false, false, ComputerDirectories::Disabled),
        (true, false, ComputerDirectories::Personal),
        (false, true, ComputerDirectories::Cloud),
        (true, true, ComputerDirectories::Both),
    ] {
        let doc = json!({"schemaVersion":1,"source":"legacy","directories":"both",
            "capabilities":{"personalComputers":personal,"cloudComputers":cloud,
            "billing":false,"inference":"native","screenRelay":false,"secret":"not public"}});
        let deployment = Deployment::discover(API, 200, &doc).unwrap();
        let public = serde_json::to_value(deployment).unwrap();
        assert!(public["capabilities"].get("secret").is_none());
        let snapshot = Deployment::read_snapshot(&public).unwrap();
        assert_eq!(snapshot.source, Source::Published);
        assert_eq!(snapshot.directories, expected);
        assert_eq!(snapshot.directories.personal(), personal);
        assert_eq!(snapshot.directories.cloud(), cloud);
        assert_eq!(snapshot.capabilities.cloud_screen, cloud);
        assert_eq!(snapshot.capabilities.isolated_agents, cloud);
        assert!(Deployment::read_snapshot(&doc).is_none());
    }
}
