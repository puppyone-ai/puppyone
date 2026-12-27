use super::*;
use http::Method;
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
