use super::*;
use core::prelude::v1::test;

fn record() -> Record {
    super::super::initial_record(
        &super::super::Request {
            root: "/repo".into(),
            api_base_url: "https://api.puppyone.ai/api/v1".into(),
            user_id: "user-1".into(),
            organization_id: "org-1".into(),
            project_name: "Untitled Project".into(),
            source_branch: "main".into(),
            operation_id: None,
            action: super::super::Action::Initialize,
        },
        "fingerprint",
        "0123456789abcdef0123456789abcdef01234567",
    )
}

/// `electron.cloud-publish-error-contract.test.mjs`: a service that is
/// being upgraded is told by its structured reason alone; a message that
/// merely sounds like one is not.
#[test]
fn a_service_upgrade_is_read_from_the_reason_never_the_message() {
    for reason in [
        "database_schema_outdated",
        "schema_migration_required",
        "service_upgrade_required",
    ] {
        let error = mutation_error(
            Code::ProjectCreateFailed,
            "Request failed",
            &AuthError::Response(503, Some(reason), Default::default()),
        );
        assert_eq!(error.code, Code::ServiceUpgradeRequired, "{reason}");
        assert!(error.retryable);
    }
    let prose = mutation_error(
        Code::ProjectCreateFailed,
        "database schema migration required",
        &AuthError::Response(503, None, Default::default()),
    );
    assert_eq!(prose.code, Code::ProjectCreateFailed);
}

/// `cloudPublishContract`: `contracts/cloud-project-publish-v1.json` is
/// the backend-compatible contract the product pins, byte for byte, and
/// these requests follow it: the organization is an explicit request
/// field, the Project is the server's, the target is the Project root,
/// nothing binds the folder or registers the device, and the issued
/// credential is never echoed back.
#[test]
fn the_publish_requests_follow_the_pinned_cloud_contract() {
    use sha2::Digest;
    const CONTRACT: &str =
        include_str!("../../../../../../../../contracts/cloud-project-publish-v1.json");
    let digest = sha2::Sha256::digest(CONTRACT.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "6158201c48957b88fc103aca756417316305d25ea3109cbe5d3e2cf1f3d1823d"
    );
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    assert_eq!(contract["contract"], "puppyone.cloud-project-publish");
    assert_eq!(contract["version"], 1);
    assert_eq!(
        contract["identity"],
        json!({
            "organization": "explicit request field",
            "project": "server-created Project id",
            "repository_target": "project_root",
            "local_binding": false,
            "device_registration": false,
        })
    );
    let operations = &contract["operations"];
    let create = &operations["create_empty_project"];
    assert_eq!(create["request"]["org_id"], "required string");
    let record = record();
    let payload = serde_json::to_value(&record.create_payload).unwrap();
    let mut sent: Vec<&String> = payload.as_object().unwrap().keys().collect();
    let mut declared: Vec<&String> = create["request"].as_object().unwrap().keys().collect();
    sent.sort();
    declared.sort();
    assert_eq!(sent, declared, "no additional properties");
    assert_eq!(payload["org_id"], "org-1");
    let issue = &operations["issue_project_root_credential"];
    assert_eq!(issue["response_echoes_credential"], false);
    assert_eq!(issue["response"]["remote"]["username"], GIT_USERNAME);
    assert_eq!(issue["request"]["target"]["kind"], "project_root");
    assert_eq!(contract["git"]["remote_name"], super::super::git::REMOTE);
    assert_eq!(
        contract["git"]["destination_ref"],
        super::super::git::DESTINATION_REF
    );
    assert_eq!(contract["git"]["force_push"], false);
}

/// `accepts a server-allocated display name without losing the durable
/// Project identity`; `rejects a Project response that omits the
/// explicitly requested Organization`.
#[test]
fn a_created_project_is_its_identity_in_the_requested_organization() {
    let record = record();
    for answer in [
        json!({"id": "project-1", "org_id": "org-1", "name": "Untitled Project 2"}),
        json!({"code": 0, "data": {"id": "project-1", "org_id": "org-1", "name": "Other"}}),
    ] {
        assert_eq!(created_project(answer, &record).unwrap(), "project-1");
    }
    for answer in [
        json!({"id": "project-1", "name": "Untitled Project"}),
        json!({"id": "project-1", "org_id": "org-2"}),
        json!({"id": "../project", "org_id": "org-1"}),
        json!({"org_id": "org-1"}),
    ] {
        let error = created_project(answer.clone(), &record).unwrap_err();
        assert_eq!(error.code, Code::ProjectCreateFailed, "{answer}");
        assert!(!error.retryable, "{answer}");
    }
}
