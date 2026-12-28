use super::*;
use crate::cloud_access::{projects::*, organizations::*, computers::sandbox::SandboxSettings};
use serde_json::json;
use core::prelude::v1::test;

impl Client {
    /// Only for disposable projects created by this test. Production deletion
    /// must retain the owner's chat history. Revoke before losing the binding.
    pub(crate) fn remove_test_project(&self, id: &str) -> Result<()> {
        let endpoint = format!("/projects/{}/agent-compute", segment(id)?);
        let status = unwrap(self.send(Method::GET, endpoint, None, None)?);
        let machine = status
            .get("personal_agent")
            .ok_or(Error::Invalid("agent status"))?;
        if let Some(raw) = machine.get("host_device_id").filter(|v| !v.is_null()) {
            if machine["project_id"] != id
                || !matches!(
                    machine["workbench_kind"].as_str(),
                    Some("project_host" | "personal_agent")
                )
            {
                return Err(Error::Invalid("test computer binding"));
            }
            let device = uuid::Uuid::parse_str(raw.as_str().unwrap_or_default())
                .map_err(|_| Error::Invalid("test device"))?;
            let revoked = self.send(
                Method::DELETE,
                format!("/hosts/devices/{device}"),
                None,
                None,
            )?;
            if unwrap(revoked)["revoked"] != true {
                return Err(Error::Invalid("test device revocation"));
            }
        }
        self.delete_project(id)
    }
}

struct Reply(Value);
impl Transport for Reply {
    fn request(&self, _: ApiRequest) -> Result<Value> {
        Ok(self.0.clone())
    }
}
fn client(value: Value) -> Client {
    Client::new(Arc::new(Reply(value)))
}

#[test]
fn identifiers_never_reach_a_path_unescaped() {
    assert!(client(json!({})).project("../x").is_err());
    assert!(
        client(json!({"id": "other", "name": "N"}))
            .project("p")
            .is_err()
    );
    assert!(client(json!({})).delete_project("a/b").is_err());
    assert!(client(json!({})).create_project("N", "o/x", "op").is_err());
}

struct Recorded(std::sync::Mutex<Vec<ApiRequest>>, Value);
impl Transport for Recorded {
    fn request(&self, request: ApiRequest) -> Result<Value> {
        let deleted = request.method == Method::DELETE && request.path == "/projects/p";
        self.0.lock().unwrap().push(request);
        if deleted {
            return Ok(json!({"data": {
                "project_id": "p", "deletion_job_id": "job", "status": "pending"
            }}));
        }
        Ok(self.1.clone())
    }
}

#[test]
fn project_deletion_accepts_only_a_matching_job_or_empty_success() {
    for status in ["pending", "running", "completed"] {
        let receipt = json!({"project_id": "p", "deletion_job_id": "job", "status": status});
        assert_eq!(client(receipt).delete_project("p"), Ok(()));
    }
    assert_eq!(client(json!({"data": null})).delete_project("p"), Ok(()));
    for receipt in [
        json!({"project_id": "other", "status": "pending"}),
        json!({"project_id": "p", "status": "failed"}),
        json!({"project_id": "p", "status": "unknown"}),
        json!({"project_id": "p"}),
        json!({}),
    ] {
        assert_eq!(
            client(json!({"data": receipt})).delete_project("p"),
            Err(Error::Unknown)
        );
    }
}

#[test]
fn a_project_is_updated_with_put_and_deleted_with_delete() {
    let transport = Arc::new(Recorded(
        Default::default(),
        json!({"id": "p", "name": "Notes"}),
    ));
    let client = Client::new(transport.clone());
    let update = ProjectUpdate {
        name: Some("  Notes ".into()),
        description: Some(None),
        ..Default::default()
    };
    assert_eq!(client.update_project("p", update).unwrap().name, "Notes");
    client.delete_project("p").unwrap();
    let sent = transport.0.lock().unwrap();
    assert_eq!(sent[0].method, Method::PUT);
    assert_eq!(sent[0].path, "/projects/p");
    assert_eq!(
        sent[0].body,
        Some(json!({"name": "Notes", "description": null}))
    );
    assert_eq!(sent[1].method, Method::DELETE);
    assert_eq!(sent[1].path, "/projects/p");
    assert_eq!(sent[1].body, None);
}

/// `cloudApi.client.test.ts`: "updates native Project settings through
/// the secure Cloud bridge" — every setting given, trimmed, in one PUT;
/// an empty update or a blank name is refused before anything is sent.
#[test]
fn project_settings_are_trimmed_into_one_put_and_empty_ones_are_refused() {
    let transport = Arc::new(Recorded(
        Default::default(),
        json!({"id": "p", "name": "Atlas", "visibility": "private"}),
    ));
    let client = Client::new(transport.clone());
    let update = ProjectUpdate {
        name: Some("  Atlas  ".into()),
        description: Some(None),
        bound_git_branch: Some("  main  ".into()),
        visibility: Some("private"),
        ..Default::default()
    };
    assert_eq!(client.update_project("p", update).unwrap().name, "Atlas");
    assert!(
        client
            .update_project("p", ProjectUpdate::default())
            .is_err()
    );
    let blank = ProjectUpdate {
        name: Some("  ".into()),
        ..Default::default()
    };
    assert!(client.update_project("p", blank).is_err());
    let sent = transport.0.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].method.as_str(), sent[0].path.as_str()),
        ("PUT", "/projects/p")
    );
    assert_eq!(
        sent[0].body,
        Some(
            json!({"name": "Atlas", "description": null, "bound_git_branch": "main",
                "visibility": "private"})
        )
    );
}

#[test]
fn a_new_cloud_project_names_its_space_and_keeps_its_operation_key() {
    let transport = Arc::new(Recorded(
        Default::default(),
        json!({"data": {"id": "p", "name": "Plan"}}),
    ));
    let client = Client::new(transport.clone());
    assert_eq!(
        client.create_project(" Plan ", "org-1", "op-1").unwrap().id,
        "p"
    );
    assert!(client.create_project("  ", "org-1", "op-1").is_err());
    let sent = transport.0.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, Method::POST);
    assert_eq!(sent[0].path, "/projects/");
    assert_eq!(
        sent[0].body,
        Some(json!({"name": "Plan", "org_id": "org-1"}))
    );
    assert_eq!(sent[0].idempotency_key.as_deref(), Some("op-1"));
}

#[test]
fn a_cloud_computer_choice_is_put_on_the_projects_workbench() {
    let transport = Arc::new(Recorded(
        Default::default(),
        json!({"code": 0, "data": {
            "profile": "desktop",
            "next_profile": "desktop",
            "settings": {"desktop": true},
            "features": [{"id": "screen_stream", "installed": true, "enabled": true, "transport": "vnc"}]
        }}),
    ));
    let client = Client::new(transport.clone());
    let desktop = SandboxSettings {
        desktop: Some(true),
        ..Default::default()
    };
    let sandbox = client.update_project_sandbox("p", &desktop).unwrap();
    assert!(sandbox.screen_present());
    assert_eq!(sandbox.settings.desktop, Some(true));
    assert!(client.update_project_sandbox("a/b", &desktop).is_err());
    assert!(
        client
            .update_project_sandbox("p", &SandboxSettings::default())
            .is_err()
    );
    let sent = transport.0.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, Method::PUT);
    assert_eq!(sent[0].path, "/projects/p/workbench/sandbox");
    assert_eq!(sent[0].body, Some(json!({"desktop": true})));
    assert_eq!(sent[0].idempotency_key, None);
}

/// `SpaceSettings`: every change names its space and member in the path
/// and nothing else; names are trimmed and bounded.
#[test]
fn member_changes_are_shaped_as_the_product_sends_them() {
    let transport = Arc::new(Recorded(
        Default::default(),
        json!({"invite_url": "https://puppyone.ai/invite/x"}),
    ));
    let client = Client::new(transport.clone());
    assert_eq!(
        client
            .invite("org-1", " a@b.co ", MemberRole::Member)
            .unwrap()
            .as_deref(),
        Some("https://puppyone.ai/invite/x")
    );
    client
        .set_member_role("org-1", "u-2", MemberRole::Viewer)
        .unwrap();
    client.remove_member("org-1", "u-2").unwrap();
    client.transfer_ownership("org-1", "u-2").unwrap();
    client.rename_space("org-1", " Design ").unwrap();
    let sent = transport.0.lock().unwrap();
    let shape: Vec<(String, String, Option<Value>)> = sent
        .iter()
        .map(|r| (r.method.to_string(), r.path.clone(), r.body.clone()))
        .collect();
    assert_eq!(
        shape,
        [
            (
                "POST".into(),
                "/organizations/org-1/invite".into(),
                Some(json!({"email": "a@b.co", "role": "member"}))
            ),
            (
                "PUT".into(),
                "/organizations/org-1/members/u-2/role".into(),
                Some(json!({"role": "viewer"}))
            ),
            (
                "DELETE".into(),
                "/organizations/org-1/members/u-2".into(),
                None
            ),
            (
                "POST".into(),
                "/organizations/org-1/ownership/transfer".into(),
                Some(json!({"user_id": "u-2"}))
            ),
            (
                "PUT".into(),
                "/organizations/org-1".into(),
                Some(json!({"name": "Design"}))
            ),
        ]
    );
    assert!(client.rename_space("org-1", &"x".repeat(81)).is_err());
    assert!(client.create_space("  ").is_err());
    assert!(client.remove_member("org-1", "../x").is_err());
}

#[test]
fn spaces_keep_what_the_server_says_and_nothing_more() {
    let orgs = client(json!([
        {"id": "a", "name": "Alex", "is_default": true, "role": "owner",
            "can_manage_space": true, "can_create_projects": true, "billing_plan_id": "team_v2"},
        {"id": "b", "name": "Design", "role": "viewer", "can_create_projects": false},
        {"id": "c", "name": "Old"}
    ]))
    .organizations()
    .unwrap();
    assert_eq!(orgs[0].is_default, Some(true));
    assert_eq!(orgs[0].role.as_deref(), Some("owner"));
    assert_eq!(orgs[0].can_manage_space, Some(true));
    assert_eq!(orgs[0].billing_plan_id.as_deref(), Some("team_v2"));
    assert_eq!(orgs[1].can_create_projects, Some(false));
    assert_eq!(orgs[1].is_default, None);
    assert_eq!(orgs[2].can_create_projects, None);
    assert_eq!(orgs[2].billing_plan_id, None);
}

#[test]
fn personal_agent_response_diagnostics_survive_http_boundary_without_breaking_plain_403() {
    let body = json!({
        "code": 50000,
        "message": "Request failed",
        "data": {
            "code": "personal_agent_connection_unavailable",
            "stage": "remount_host_export",
            "retryable": true
        }
    });
    let diag = auth::model::Diagnostic::read(&body, Some("req_e2e_123"));
    let err = Error::from_auth(auth::Error::Response(
        503,
        crate::cloud_access::failure::personal_agent_code("personal_agent_connection_unavailable"),
        diag,
    ));
    assert_eq!(err.status_code(), Some(503));
    assert_eq!(err.code(), Some("personal_agent_connection_unavailable"));
    assert_eq!(err.stage(), Some("remount_host_export"));
    assert_eq!(err.retryable(), Some(true));
    assert_eq!(err.request_id(), Some("req_e2e_123"));

    // Plain 403 without personal_agent_* code stays Error::Status(403) for all existing callers.
    assert_eq!(Error::from_auth(auth::Error::Http(403)), Error::Status(403));

    // Arbitrary prose in stage is rejected.
    let bad = json!({"data": {"stage": "not valid prose!!"}});
    assert_eq!(auth::model::Diagnostic::read(&bad, None).stage, None);
}

#[test]
fn project_appearance_round_trips_extensible_keys_and_falls_back_on_legacy_422() {
    let raw = json!({
        "version": 1,
        "shape": "macpro13",
        "color": "#5D7D9C",
        "banner": { "kind": "livery", "family": "camo", "seed": 445, "v2_glow": true },
        "sticker": "retro-84"
    });
    let parsed: ProjectAppearance = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!(parsed.shape.as_deref(), Some("macpro13"));
    assert_eq!(parsed.color.as_deref(), Some("#5D7D9C"));
    assert_eq!(parsed.extra.get("sticker"), Some(&json!("retro-84")));
    assert_eq!(
        parsed.banner.as_ref().and_then(|b| b.extra.get("v2_glow")),
        Some(&json!(true))
    );
    assert_eq!(serde_json::to_value(&parsed).unwrap(), raw);

    // `create_project_with_appearance` retries cleanly without `appearance` on legacy HTTP 422.
    struct FallbackTransport {
        seen_bodies: std::sync::Mutex<Vec<Option<Value>>>,
    }
    impl Transport for FallbackTransport {
        fn request(&self, request: ApiRequest) -> Result<Value> {
            let mut seen = self.seen_bodies.lock().unwrap();
            seen.push(request.body);
            if seen.len() == 1 {
                return Err(Error::Status(422));
            }
            Ok(json!({"code": 0, "data": {"id": "p-1", "name": "Trash Can"}}))
        }
    }
    let transport = Arc::new(FallbackTransport {
        seen_bodies: std::sync::Mutex::new(Vec::new()),
    });
    let client = Client::new(transport.clone());
    let project = client
        .create_project_with_appearance("Trash Can", "org-1", "op-1", Some(&parsed))
        .unwrap();
    assert_eq!(project.id, "p-1");
    let calls = transport.seen_bodies.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].as_ref().unwrap().get("appearance").is_some());
    assert!(calls[1].as_ref().unwrap().get("appearance").is_none());
}

#[test]
fn fixture_cleanup_rejects_unbound_or_foreign_devices() {
    let device = "aaaaaaaa-1111-4111-8111-111111111111";
    for machine in [
        json!({"project_id": "other", "workbench_kind": "project_host", "host_device_id": device}),
        json!({"project_id": "p", "workbench_kind": "personal_device", "host_device_id": device}),
        json!({"project_id": "p", "workbench_kind": "project_host", "host_device_id": "../p"}),
    ] {
        assert!(
            client(json!({"personal_agent": machine}))
                .remove_test_project("p")
                .is_err()
        );
    }
    assert!(
        Client::new(Arc::new(Recorded(
            Default::default(),
            json!({"personal_agent": null}),
        )))
        .remove_test_project("p")
        .is_ok()
    );
}

#[test]
fn creation_rejects_a_different_owner_or_computer() {
    for row in [
        json!({"id":"pc","name":"Work","org_id":"other"}),
        json!({"id":"pc","name":"Work","org_id":"org","computer":{
            "id":"wrong","organization_id":"org","kind":"cloud"
        }}),
    ] {
        assert!(
            client(json!({"data":row}))
                .create_project("Work", "org", "op")
                .is_err()
        );
    }
}

#[test]
fn a_seat_purchase_requires_the_explicit_conflict_status() {
    use crate::cloud_access::account::Error;
    for status in [403, 409, 503] {
        let error = crate::cloud_access::services::Error::from_auth(Error::Response(
            status,
            Some("seat_purchase_required"),
            Default::default(),
        ));
        assert_eq!(error.seat_purchase_required(), status == 409);
    }
}
