use super::*;
use po_contracts::agent::contract::session_port::SessionSummary;

use po_client::application::computers::cloud::directory::rows;
use po_client::cloud_access::catalog;

impl State {
    pub(crate) fn admit_fixture(&mut self, id: &str) -> MachineTarget {
        let target = MachineTarget::cloud(id.into(), self.cloud.admission(id).unwrap());
        if !self.contains_project(&target) {
            self.computers.push(ComputerInfo {
                compute: Default::default(),
                compute_issue: None,
                target: target.clone(),
                name: "Test".into(),
                shape: String::new(),
                color: String::new(),
                space_id: None,
                space_name: None,
                updated_ms: None,
                can_rename: false,
                can_delete: false,
            });
        }
        target
    }
}

#[test]
fn directory_hints_follow_the_history_fold_without_granting_approval() {
    for state in ["waiting_approval", "needs_approval", "needs_answer"] {
        assert_eq!(activity(Some(state)), Some(SessionActivity::NeedsReview));
    }
    for state in ["running", "IN_PROGRESS", "queued", "publishing"] {
        assert_eq!(activity(Some(state)), Some(SessionActivity::Working));
    }
    for state in [None, Some("unknown"), Some("completed"), Some("failed")] {
        assert_eq!(activity(state), None);
    }
}

#[test]
fn machine_discovery_is_independent_of_folder_access_and_alias_order() {
    use po_client::application::computers::directory::{DirectoryFailure, ComputerDirectory};
    use po_client::application::computers::parse_catalog;
    use po_server_runtime::testing::DEVICE;
    let mut dir = ComputerDirectory::default();
    let load = dir.begin().unwrap();
    assert!(dir.begin().is_none());
    let rows = parse_catalog(&serde_json::json!({"devices":[
        {"id": DEVICE,"name":"Mac","online":true,"state":"active","folders":[]},
        {"id":"12134816-c549-4a0d-9608-88ae1778aad8","name":"Mac","online":false,"state":"active"},
        {"id":"02020202-1223-4a88-92d0-000000000000","name":"VM","managed_by":"cloud"},
        {"id":"03030303-1223-4a88-92d0-000000000000","name":"Gone","state":"revoked"}
    ]})).unwrap();
    assert_eq!(dir.finish(load, Ok(rows)), Some(true));
    assert_eq!(dir.peers().count(), 2);
    let peer = dir.peer(DEVICE).unwrap();
    assert!(peer.reachable() && peer.paths.is_empty());
    let retry = dir.begin().unwrap();
    assert_eq!(dir.finish(load, Ok(vec![])), None);
    assert_eq!(
        dir.finish(retry, Err(DirectoryFailure::Unavailable)),
        Some(false)
    );
    assert!(dir.peers().all(|peer| !peer.reachable()));
    assert!(dir.failure.is_some() && dir.peer(DEVICE).is_none());
    assert_eq!(dir.peers().count(), 2);
    assert!(dir.link("project", Some(DEVICE.to_owned())));
    assert_eq!(dir.peers().count(), 1);
    assert_eq!(dir.finish(load, Ok(vec![])), None);
}

#[test]
fn retiring_a_login_clears_personal_routes_and_stops_pending_retries() {
    use po_client::application::computers::directory::{DirectoryFailure, ComputerDirectory};
    use po_client::application::computers::parse_catalog;
    use po_server_runtime::testing::DEVICE;
    let mut dir = ComputerDirectory::default();
    let load = dir.begin().unwrap();
    let rows = parse_catalog(&serde_json::json!({"devices":[{"id":DEVICE,"name":"PC"}]})).unwrap();
    assert_eq!(dir.finish(load, Ok(rows)), Some(false));
    assert_eq!(dir.peers().count(), 1);
    let load = dir.begin().unwrap();
    assert!(dir.begin().is_none());
    let error = DirectoryFailure::from_catalog("session_revoked", 403);
    assert_eq!(dir.finish(load, Err(error)), Some(false));
    assert!(dir.begin().is_none());
    assert_eq!(dir.peers().count(), 0);
    assert_eq!(DirectoryFailure::from_catalog("unknown", 403), DirectoryFailure::Denied);
    assert_eq!(DirectoryFailure::from_catalog("device_revoked", 403), DirectoryFailure::DeviceRevoked);
    let hint = crate::PersonalIssue::from(error);
    assert!(!hint.retryable && hint.message.contains("Sign out"));
    assert!(ComputerDirectory::default().begin().is_some());
}

#[test]
fn screen_route_uses_current_registration_not_the_stable_computer_id() {
    use po_client::application::computers::directory::{DirectoryFailure, ComputerDirectory};
    use po_client::application::computers::parse_catalog;
    use po_server_runtime::testing::DEVICE;
    let mut dir = ComputerDirectory::default();
    let stable = "43124816-c549-4a0d-9608-88ae1778aad8";
    let rows = parse_catalog(&serde_json::json!({"devices":[{"id":DEVICE,"registration_id":DEVICE,
        "device_id":stable,"name":"PC","online":true,"state":"active"}]})).unwrap();
    let load = dir.begin().unwrap();
    dir.finish(load, Ok(rows)).unwrap();
    assert_eq!(dir.registration(stable), Some(DEVICE));
    let load = dir.begin().unwrap();
    dir.finish(load, Err(DirectoryFailure::Unavailable)).unwrap();
    assert_eq!(dir.registration(stable), None);
}

#[test]
fn creation_errors_keep_the_machine_readable_problem_and_the_translated_message() {
    use po_client::cloud_access::services::Error;
    for (source, expected) in [
        (Error::ProjectLimitReached, CreationProblem::ProjectLimitReached),
        (Error::Status(401), CreationProblem::SignInRequired),
        (Error::Status(403), CreationProblem::PermissionDenied),
        (Error::Status(500), CreationProblem::Unavailable),
        (Error::Invalid("membership"), CreationProblem::ScopeChanged),
        (Error::Unknown, CreationProblem::OutcomeUnknown),
        (Error::Invalid("response"), CreationProblem::Other),
    ] {
        let crate::MobileError::Creation { problem, reason } = CreationProblem::from(&source).into()
            else { panic!("lost creation problem") };
        assert_eq!(problem, expected);
        assert_eq!(reason, po_platform::localization::t(expected.message_key()));
        assert!(!reason.is_empty());
        assert_ne!(reason, expected.message_key());
    }
}

#[test]
fn creation_is_never_offered_for_an_ambiguous_or_invalid_organization() {
    let membership = |id: &str| organizations::OrganizationMembership {
        id: id.into(),
        can_create_projects: true,
        ..Default::default()
    };
    let list = [membership("a"), membership("a"), membership(" "), membership("b")];
    let options = spaces_from_organizations(&list, true);
    assert_eq!(options.iter().filter(|s| s.can_create_projects)
        .map(|s| s.id.as_str()).collect::<Vec<_>>(), ["b"]);
    let stale = spaces_from_organizations(&list, false);
    assert!(stale.iter().all(|s| !s.can_create_projects));
    assert!(crate::creation_options(stale, None).choices.is_empty());
    let fresh = crate::creation_options(options.clone(), None);
    assert_eq!(fresh.choices.len(), 1);
    assert_eq!(fresh.selected.unwrap().id, "b");
    assert!(crate::creation_options(options, Some("a".into())).selected.is_none());
}

#[test]
fn build_computers_sorts_latest_first_and_attaches_space_metadata() {
    let machines = vec![organizations::OrganizationMembership {
        id: "org-1".into(),
        name: "Personal".into(),
        is_default: true,
        can_create_projects: true,
        ..Default::default()
    }];
    let entries = vec![
        catalog::CloudEntry {
            id: "proj-old".into(),
            name: "Older".into(),
            org: Some("org-1".into()),
            updated: Some(1_000),
            capabilities_known: true,
            can_rename: true,
            can_delete: false,
            can_manage_members: false,
            appearance: None,
        },
        catalog::CloudEntry {
            id: "proj-new".into(),
            name: "Newer".into(),
            org: Some("org-1".into()),
            updated: Some(2_000),
            capabilities_known: true,
            can_rename: true,
            can_delete: true,
            can_manage_members: false,
            appearance: None,
        },
    ];
    let computers = build_computers(rows(&entries, &machines), &mut CloudDirectory::new(None));
    assert_eq!(computers.len(), 2);
    assert_eq!(computers[0].target.id, "proj-new");
    assert_eq!(computers[0].target.kind, ComputerKind::Cloud);
    assert_eq!(computers[0].space_id.as_deref(), Some("org-1"));
    assert_eq!(computers[0].space_name.as_deref(), Some("Personal"));
    assert!(computers[0].color.starts_with('#'));
    assert!(!computers[0].shape.is_empty());
    assert_eq!(computers[1].target.id, "proj-old");
    assert!(!computers[1].can_delete);
}

#[test]
fn server_session_info_maps_agents_falls_back_title_and_filters_unknown_provider() {
    use po_client::application::computers::cloud::built_in_agent;
    // This test calls the mapper without constructing the mobile client.
    po_provider_catalog::install();
    assert!(!built_in_agent().is_empty());

    let built_in_chat = SessionSummary {
        id: "s-1".into(),
        title: Some("   ".into()),
        provider_id: Some(built_in_agent()),
        updated_at: "2026-12-11T01:00:00Z".into(),
        ..Default::default()
    };
    let unknown = SessionSummary {
        provider_id: None,
        ..built_in_chat.clone()
    };
    assert!(server_session_info("comp-1", &unknown).is_none());
    let info = server_session_info("comp-1", &built_in_chat).expect("built-in session");
    assert_eq!(info.title, "New chat");
    assert_eq!(info.agent_id, "puppy");
    assert_eq!(info.computer_id, "comp-1");

    let cli_chat = SessionSummary {
        id: "s-2".into(),
        title: Some("Fix tests".into()),
        provider_id: Some("codex".into()),
        updated_at: "2026-12-11T02:00:00Z".into(),
        ..Default::default()
    };
    let cli_info = server_session_info("comp-1", &cli_chat).expect("codex session");
    assert_eq!(cli_info.title, "Fix tests");
    assert_eq!(cli_info.agent_id, "codex");

    for (provider, picker_id) in [
        ("cloud-pi", "puppy"),
        ("puppyone-agent", "puppy"),
        ("github-copilot", "copilot"),
        ("copilot", "copilot"),
        ("claude-code", "claude"),
        ("CODEX", "codex"),
    ] {
        let row = SessionSummary {
            provider_id: Some(provider.into()),
            ..cli_chat.clone()
        };
        let cloud = server_session_info("cloud", &row).expect(provider);
        assert_eq!(cloud.agent_id, picker_id);
        let personal = session_info("personal", &row, provider.into()).unwrap();
        assert_eq!(personal.agent_id, provider);
    }

    // An artwork alias is not authority to use a managed provider.
    let mark = SessionSummary {
        provider_id: Some("cloud_pi".into()),
        ..cli_chat.clone()
    };
    assert!(server_session_info("cloud", &mark).is_none());
    let personal = session_info("personal", &mark, "cloud_pi".into()).unwrap();
    assert_eq!(personal.agent_id, "cloud_pi");

    let unknown_chat = SessionSummary {
        id: "s-3".into(),
        title: Some("Unknown".into()),
        provider_id: Some("unsupported-agent".into()),
        updated_at: "2026-12-11T03:00:00Z".into(),
        ..Default::default()
    };
    assert!(server_session_info("comp-1", &unknown_chat).is_none());
}

#[test]
fn a_named_owner_requires_current_membership_and_cannot_be_replaced_by_the_default() {
    let entry = catalog::CloudEntry {
        id: "pc".into(), org: Some("revoked".into()), ..Default::default()
    };
    let current = organizations::OrganizationMembership {
        id: "active".into(),
        is_default: true,
        ..Default::default()
    };
    assert!(build_computers(rows(&[entry], &[current]), &mut CloudDirectory::new(None)).is_empty());
}
