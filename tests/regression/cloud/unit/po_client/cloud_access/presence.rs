use super::*;
use std::sync::Mutex;

struct Recorded(Mutex<Vec<ApiRequest>>, Value);
impl Transport for Recorded {
    fn request(&self, request: ApiRequest) -> Result<Value> {
        self.0.lock().unwrap().push(request);
        Ok(self.1.clone())
    }
}

#[test]
fn heartbeat_posts_path_and_decodes_snapshot() {
    let transport = Arc::new(Recorded(
        Default::default(),
        json!({
            "project_id": "proj-1",
            "org_id": "org-1",
            "members": [
                {
                    "user_id": "u-1",
                    "display_name": "Lina Chen",
                    "email": "lina@acme.test",
                    "role": "owner",
                    "here": true,
                    "working": true,
                    "doing": "Updating landing copy"
                }
            ],
            "activity_buckets": [0.2, 0.6],
            "active_runs": 1
        }),
    ));
    let client = Client::new(transport.clone());
    let snap = client
        .heartbeat("proj-1", Some("docs/spec.md"), false)
        .unwrap();
    assert_eq!(snap.project_id, "proj-1");
    assert_eq!(snap.members.len(), 1);
    assert!(snap.members[0].working);
    assert_eq!(snap.members[0].label(), "Lina Chen");
    assert_eq!(snap.members[0].initial(), "L");
    let sent = transport.0.lock().unwrap();
    assert_eq!(sent[0].method, Method::POST);
    assert_eq!(sent[0].path, "/projects/proj-1/workbench/presence");
    assert_eq!(sent[0].body, Some(json!({"active_path": "docs/spec.md"})));
}
