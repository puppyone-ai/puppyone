use super::*;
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
                assert_eq!(req.body, Some(json!({"desktop":true})));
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

fn intent(cloud: &Arc<Cloud>) -> CreateProject {
    let org = OrganizationMembership {
        id: "chosen".into(),
        can_create_projects: true,
        ..Default::default()
    };
    CreateProject::prepare(
        Client::new(cloud.clone()),
        &[org],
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
    assert!(intent(&cloud).setup(true).is_ok());
    assert!(intent(&cloud).setup(false).is_ok());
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
    let project = intent(&cloud).create_private().unwrap();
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
        assert!(intent(&cloud).create_private().is_err());
        assert_eq!(cloud.calls.lock().unwrap().len(), 2);
    }
    let cloud = Arc::new(Cloud {
        member: Some(Error::Status(500)),
        ..Default::default()
    });
    let error = intent(&cloud)
        .create_private()
        .unwrap()
        .invite_selected(&["user".into()], &["add@example.test".into()])
        .unwrap_err();
    assert_eq!(error, Error::Status(500));
    assert_eq!(cloud.calls.lock().unwrap().len(), 3);
}
