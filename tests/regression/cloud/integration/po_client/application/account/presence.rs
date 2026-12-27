use super::*;
use crate::cloud_access::account::{self, responding_account_fixture};
use serde_json::json;
use std::sync::Mutex;

#[test]
fn an_optional_heartbeat_is_probed_once_and_falls_back_to_the_same_organization() {
    for code in [404, 405] {
        let paths = Arc::new(Mutex::new(vec![]));
        let log = paths.clone();
        let (broker, _) = responding_account_fixture(Arc::new(move |req| {
            log.lock().unwrap().push(req.path.clone());
            match req.path.as_str() {
                "/projects/p/workbench/presence" => Err(account::Error::Http(code)),
                "/organizations/org/members" => Ok(json!({"data":[]})),
                _ => panic!("foreign target"),
            }
        }));
        let scope = ProjectPresence::new(
            broker.clone(),
            broker.signed_in_binding().unwrap(),
            "p".into(),
        );
        for _ in 0..2 {
            let snapshot = scope.refresh(Some("org"), None, None, None).unwrap();
            assert!(snapshot.members.iter().any(|m| m.user_id == "alice"));
        }
        scope.leave();
        assert_eq!(paths.lock().unwrap().len(), 3);
    }
}

#[test]
fn rejection_or_an_unrelated_reply_cannot_turn_into_legacy_or_keep_the_old_roster() {
    for code in [401, 403, 410, 503, 200] {
        let (broker, _) = responding_account_fixture(Arc::new(move |req| {
            assert_eq!(req.path, "/projects/p/workbench/presence");
            if code == 200 {
                Ok(json!({"project_id":"another"}))
            } else {
                Err(account::Error::Http(code))
            }
        }));
        let scope = ProjectPresence::new(
            broker.clone(),
            broker.signed_in_binding().unwrap(),
            "p".into(),
        );
        let error = scope.refresh(Some("org"), None, None, None).unwrap_err();
        assert_eq!(ProjectPresence::withdraw(&error), code != 503);
    }
}
