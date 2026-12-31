use super::*;

#[test]
fn keep_a_creation_key_only_for_an_unchanged_request() {
    let request = CreationIntent::prepare(None, Some("org"), "  Lab ", "shape", "blue");
    assert_eq!(request.name, "Lab");
    assert_eq!(
        uuid::Uuid::parse_str(&request.operation)
            .unwrap()
            .get_version_num(),
        4
    );
    let repeat =
        |org, name, shape, color| CreationIntent::prepare(Some(&request), org, name, shape, color);
    assert_eq!(repeat(Some("org"), "Lab", "shape", "blue"), request);
    for next in [
        repeat(Some("other"), "Lab", "shape", "blue"),
        repeat(None, "Lab", "shape", "blue"),
        repeat(Some("org"), "Office", "shape", "blue"),
        repeat(Some("org"), "Lab", "other", "blue"),
        repeat(Some("org"), "Lab", "shape", "red"),
    ] {
        assert_ne!(next.operation, request.operation);
    }
    let fresh = CreationIntent::prepare(None, Some("org"), "Lab", "shape", "blue");
    assert_ne!(fresh.operation, request.operation);
}

#[test]
fn restored_operations_must_match_the_cloud_wire_format() {
    let mut saved = CreationIntent::prepare(None, Some("org"), "Lab", "shape", "blue");
    for invalid in [
        "not-a-uuid",
        "8e5b3b6043ed41aa80e6aba25a234e4f",
        "8E5B3B60-43ED-41AA-80E6-ABA25A234E4F",
        "8e5b3b60-43ed-11aa-80e6-aba25a234e4f",
        "8e5b3b60-43ed-41aa-00e6-aba25a234e4f",
    ] {
        saved.operation = invalid.into();
        let next = CreationIntent::prepare(Some(&saved), Some("org"), "Lab", "shape", "blue");
        assert_ne!(next.operation, invalid);
        assert!(next.valid_operation());
    }
}

#[test]
fn only_a_confirmed_project_limit_reports_a_quota_problem() {
    for (error, problem) in [
        (
            Error::ProjectLimitReached,
            CreationProblem::ProjectLimitReached,
        ),
        (Error::Status(403), CreationProblem::PermissionDenied),
        (Error::Status(401), CreationProblem::SignInRequired),
        (Error::Invalid("membership"), CreationProblem::ScopeChanged),
        (Error::Unavailable, CreationProblem::Unavailable),
        (Error::Status(503), CreationProblem::Unavailable),
        (Error::Unknown, CreationProblem::OutcomeUnknown),
        (Error::Invalid("name"), CreationProblem::Other),
        (
            Error::Detailed {
                status: 403,
                code: Some("forbidden"),
                stage: None,
                retryable: None,
                request_id: None,
            },
            CreationProblem::PermissionDenied,
        ),
    ] {
        assert_eq!(CreationProblem::from(&error), problem);
    }
}
