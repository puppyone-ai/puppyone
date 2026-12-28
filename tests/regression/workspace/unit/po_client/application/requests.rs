use super::*;

#[test]
fn retired_services_are_unreachable_even_under_new_operation_names() {
    let registry = catalog();
    for (name, Spec(_, path, _)) in registry.cloud.iter().chain(registry.server.iter()) {
        assert!(
            !path.split('/').any(|segment| matches!(
                segment,
                "synchronize" | "sandbox-endpoints" | "conflicts"
            )),
            "retired service in {name}: {path}"
        );
    }
    assert_eq!(
        plan("imports.providers", &[], "").unwrap().endpoint,
        "/api/v1/imports/providers"
    );
}

#[test]
fn every_operation_has_one_owner_a_known_adapter_and_a_fixed_destination() {
    let registry = catalog();
    let mut seen = std::collections::HashSet::new();
    for (name, Spec(verb, template, transport)) in
        registry.cloud.iter().chain(registry.server.iter())
    {
        let args = vec!["test".into(); template.matches('{').count()];
        let operation = plan(name, &args, "").unwrap();
        assert!(seen.insert((verb, template)), "duplicate operation: {name}");
        assert!(!operation.endpoint.contains(['{', '}']));
        assert!(
            operation.endpoint.starts_with("/api/")
                || *transport == Transport::Sdk
                || (*transport == Transport::Local
                    && operation.endpoint.starts_with("/data/projects/"))
        );
        if verb != "GET" {
            assert!(!operation.retry, "unsafe retry: {name}");
        }
        match transport {
            Transport::Sdk => assert_eq!(verb, "SDK"),
            Transport::Socket | Transport::Relay => assert_eq!(verb, "WS"),
            _ => assert!(matches!(
                verb.as_str(),
                "GET" | "POST" | "PUT" | "PATCH" | "DELETE"
            )),
        }
    }
}

#[test]
fn inventory_is_the_native_read_and_target_operations_keep_their_semantic_owner() {
    let listing = plan("computers.list", &[], "").unwrap();
    let native = crate::cloud_access::devices::inventory_request();
    assert_eq!(listing.endpoint, format!("/api/v1{}", native.path));
    assert_eq!(listing.method, native.method.as_str());
    assert_eq!(listing.retry, native.safe_session_retry());
    assert_eq!(listing.access, Access::Cloud);
    let project = &["win".to_owned()];
    assert_eq!(
        plan("screens.admit", project, "").unwrap().access,
        Access::Cloud
    );
    assert_eq!(
        plan("screens.signal", project, "").unwrap().access,
        Access::Server
    );
    assert_eq!(
        plan("agent.submit", project, "").unwrap().access,
        Access::Server
    );
    assert_eq!(
        plan("workspace.read", project, "path=test").unwrap().access,
        Access::Server
    );
    assert!(!plan("agent.submit", project, "").unwrap().retry);
}

#[test]
fn no_escape_from_named_operations_or_grant_destinations() {
    assert!(plan("https://other.invalid", &[], "").is_err());
    assert!(plan("workspace.read", &[], "").is_err());
    assert!(plan("computers.list", &["extra".into()], "").is_err());
    assert!(plan("screens.personal", &["x".into()], "token=bad").is_err());
    assert!(plan("etl.read", &["x".into()], "p%61th=other").is_err());
    for id in [".", "..", "", "bad\nname", "p/../other", "\\bad"] {
        assert!(plan("projects.read", &[id.to_owned()], "").is_err());
    }
    assert_eq!(
        plan("history.audit", &["目录/a?b#".into()], "?limit=1")
            .unwrap()
            .endpoint,
        "/api/v1/nodes/%E7%9B%AE%E5%BD%95/a%3Fb%23/audit-logs?limit=1"
    );
    assert_eq!(
        plan("projects.read", &["a/b".into()], "").unwrap().endpoint,
        "/api/v1/projects/a%2Fb"
    );
}
