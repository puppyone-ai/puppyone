use super::*;
use crate::cloud_access::account::responding_account_fixture;
use serde_json::json;
use std::sync::Arc;

#[test]
fn mobile_and_desktop_distinguish_malformed_and_empty_lists() {
    for (reply, valid) in [
        (json!({"data": []}), true),
        (json!({"data":{}}), false),
        (json!({}), false),
    ] {
        let (broker, _) = responding_account_fixture(Arc::new(move |request| {
            assert_eq!(request.method, Method::GET);
            assert_eq!(request.path, "/projects/");
            Ok(reply.clone())
        }));
        let binding = broker.signed_in_binding().unwrap();
        let result = read_projects(&broker, &binding);
        if valid {
            assert!(result.unwrap().is_empty());
        } else {
            assert!(matches!(result, Err(Error::InvalidResponse)));
        }
    }
}

#[test]
fn activity_uses_a_single_project_and_ignores_a_missing_date() {
    let (broker, _) = responding_account_fixture(Arc::new(move |request| {
        assert_eq!(request.path, "/content/first/commits");
        assert_eq!(
            request.query,
            vec![
                ("limit".into(), "1".into()),
                ("order".into(), "topo".into())
            ]
        );
        Ok(json!({"data":{"commits":[{},{"created_at":"2025-01-01T00:00:00Z"}]}}))
    }));
    let binding = broker.signed_in_binding().unwrap();
    assert_eq!(
        last_activity(&broker, &binding, "first"),
        Some(1_735_689_600_000)
    );
    assert_eq!(last_activity(&broker, &binding, "first/second"), None);
}
