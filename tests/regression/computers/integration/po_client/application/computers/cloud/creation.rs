use super::*;
use crate::cloud_access::organizations::OrganizationMembership;
use po_contracts::cloud::ApiRequest;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Cloud {
    calls: Mutex<Vec<String>>,
    privacy: Option<Error>,
    public: bool,
    member: Option<Error>,
}

impl services::Transport for Cloud {
    fn request(&self, req: ApiRequest) -> services::Result<Value> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{} {}", req.method, req.path));
        let project = |visibility: &str| {
            json!({"data":{
                "id":"computer","name":"My computer","org_id":"chosen","visibility":visibility
            }})
        };
        match req.path.as_str() {
            "/projects/" => {
                assert_eq!(req.idempotency_key.as_deref(), Some("intent"));
                assert_eq!(
                    req.body,
                    Some(json!({"name":"My computer","org_id":"chosen"}))
                );
                Ok(project("org"))
            }
            "/projects/computer/workbench/sandbox" => {
                let body = req.body.unwrap();
                assert!(body == json!({"desktop":true}) || body == json!({"platform":"windows"}));
                Ok(json!({"data":{"desktop":true}}))
            }
            "/projects/computer" => {
                assert_eq!(req.body, Some(json!({"visibility":"private"})));
                if let Some(error) = &self.privacy {
                    return Err(error.clone());
                }
                Ok(project(if self.public { "org" } else { "private" }))
            }
            "/projects/computer/members" => {
                assert_eq!(req.body, Some(json!({"user_id":"user","role":"editor"})));
                if let Some(error) = &self.member {
                    return Err(error.clone());
                }
                Ok(json!({}))
            }
            "/organizations/chosen/invite" => {
                assert_eq!(req.body.as_ref().unwrap()["email"], "add@example.test");
                Ok(json!({}))
            }
            _ => panic!("unexpected call {}", req.path),
        }
    }
}

fn store() -> OrganizationStore {
    let org = OrganizationMembership {
        id: "chosen".into(),
        can_create_projects: true,
        ..Default::default()
    };
    OrganizationStore::with_seeded(
        Some("login".into()),
        Some(("login".into(), vec![org], false)),
        None,
        1,
        None,
    )
}

fn intent(cloud: &Arc<Cloud>, store: &OrganizationStore) -> CreateProject {
    CreateProject::prepare(
        Client::new(cloud.clone()),
        store,
        Destination::Selected("chosen"),
        " My computer ",
        "intent",
        None,
    )
    .unwrap()
}

#[test]
fn desktop_setting_precedes_launch_and_retries_keep_the_same_intent() {
    let cloud = Arc::new(Cloud::default());
    assert!(intent(&cloud, &store()).setup(true).is_ok());
    assert!(intent(&cloud, &store()).setup(false).is_ok());
    assert_eq!(
        *cloud.calls.lock().unwrap(),
        [
            "POST /projects/",
            "PUT /projects/computer/workbench/sandbox",
            "POST /projects/"
        ]
    );
}

#[test]
fn windows_is_chosen_on_the_private_computer_before_anyone_is_invited() {
    let cloud = Arc::new(Cloud::default());
    let owner = store();
    let project = intent(&cloud, &owner).create_private().unwrap();
    project.run_windows().unwrap();
    assert!(!project.invite_selected(&["user".into()], &[]).unwrap());
    assert_eq!(
        *cloud.calls.lock().unwrap(),
        [
            "POST /projects/",
            "PUT /projects/computer",
            "PUT /projects/computer/workbench/sandbox",
            "POST /projects/computer/members"
        ]
    );
}

#[test]
fn invitations_are_bound_to_the_created_project_and_the_selected_organization() {
    let cloud = Arc::new(Cloud {
        member: Some(Error::Detailed {
            status: 409,
            code: Some("seat_purchase_required"),
            stage: None,
            retryable: None,
            request_id: None,
        }),
        ..Default::default()
    });
    let owner = store();
    let project = intent(&cloud, &owner).create_private().unwrap();
    assert_eq!(project.id(), "computer");
    assert!(
        project
            .invite_selected(&["user".into()], &["add@example.test".into()])
            .unwrap()
    );
    assert_eq!(
        *cloud.calls.lock().unwrap(),
        [
            "POST /projects/",
            "PUT /projects/computer",
            "POST /projects/computer/members",
            "POST /organizations/chosen/invite"
        ]
    );
}

#[test]
fn denied_or_unconfirmed_visibility_cannot_issue_an_invite_and_errors_are_not_seat_limits() {
    for public in [false, true] {
        let cloud = Arc::new(Cloud {
            privacy: (!public).then_some(Error::Status(403)),
            public,
            ..Default::default()
        });
        assert!(intent(&cloud, &store()).create_private().is_err());
        assert_eq!(cloud.calls.lock().unwrap().len(), 2);
    }
    let cloud = Arc::new(Cloud {
        member: Some(Error::Status(500)),
        ..Default::default()
    });
    let error = intent(&cloud, &store())
        .create_private()
        .unwrap()
        .invite_selected(&["user".into()], &["add@example.test".into()])
        .unwrap_err();
    assert_eq!(error, Error::Status(500));
    assert_eq!(cloud.calls.lock().unwrap().len(), 3);
}

#[test]
fn a_revoked_creation_cannot_send_later_requests_or_invite_after_readmission() {
    let cloud = Arc::new(Cloud::default());
    let mut original = store();
    let creation = intent(&cloud, &original);
    let project = intent(&cloud, &original).create_private().unwrap();
    let old = creation.scope();
    assert!(old.current());
    original.ensure_for_binding(false, false, false, true, None);
    let new_login = store();
    assert!(intent(&cloud, &new_login).scope().current());
    assert!(!old.current());
    assert_eq!(creation.run().unwrap_err(), Error::Invalid("membership"));
    assert_eq!(
        project
            .invite_selected(&["user".into()], &["add@example.test".into()])
            .unwrap_err(),
        Error::Invalid("membership")
    );
    assert_eq!(
        *cloud.calls.lock().unwrap(),
        ["POST /projects/", "PUT /projects/computer"]
    );
}
