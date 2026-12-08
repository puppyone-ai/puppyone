use super::errors::{
    format_api_error, format_wake_error, is_not_running_conflict, is_transient_open_error,
    should_fallback_to_legacy_http,
};
use super::picker_rows::build_cloud_menu_notice;
use super::store::{discover_and_inspect_all, open_and_wait_until_running_detailed};
use super::*;
use crate::agent::host::remote_byo::RemoteByoUpdate;
use crate::features::chat_session::AgentSessionControlId;
use crate::features::cloud::hosted_installation;
use crate::features::session_ports::ByoTurn;
use crate::localization::{Arg, t, tf};
use crate::workspace::cloud::agent_compute_api::{
    Client, CloudCliAuthMethod, CloudCliModel, DiscoveredCloudCliAgent, PersonalAgentRunRequest,
    PersonalAgentWorkbench, ReasoningEffort,
};
use crate::workspace::cloud::services::Error as ServiceError;
use core::prelude::v1::test;
use gpui::{AppContext as _, TestAppContext};
use std::sync::Arc;

fn sample_running_wb() -> PersonalAgentWorkbench {
    PersonalAgentWorkbench {
        id: "wb-personal-1".into(),
        state: "running".into(),
        operation: None,
        profile: Some("personal_agent".into()),
        workbench_kind: Some("personal_agent".into()),
        host_workbench_id: Some("wb-host-1".into()),
        collaboration_mode: Some("personal_byo".into()),
        internet_access: true,
    }
}

#[test]
fn workbench_waking_matches_real_backend_states_and_operation_pending() {
    let queued: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
        "id": "wb-1",
        "state": "retired",
        "operation": { "pending": true, "phase": "queued", "error": null, "retryable": false }
    }))
    .unwrap();
    assert!(queued.is_waking());
    assert!(!queued.is_running());

    let allocating: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
        "id": "wb-1",
        "state": "allocating",
        "operation": { "pending": true, "phase": "allocating", "error": null }
    }))
    .unwrap();
    assert!(allocating.is_waking());

    let resuming: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
        "id": "wb-1",
        "state": "resuming",
        "operation": { "pending": true, "phase": "connecting", "error": null }
    }))
    .unwrap();
    assert!(resuming.is_waking());

    let failed: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
        "id": "wb-1",
        "state": "allocating",
        "operation": { "pending": false, "phase": "failed", "error": "workbench_start_timeout" }
    }))
    .unwrap();
    assert!(!failed.is_waking());
    assert_eq!(failed.operation_error(), Some("workbench_start_timeout"));

    let running: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
        "id": "wb-1",
        "state": "running",
        "operation": { "pending": false, "phase": "ready", "error": null }
    }))
    .unwrap();
    assert!(running.is_running());
    assert!(!running.is_waking());
}

fn sample_codex(logged_in: bool) -> DiscoveredCloudCliAgent {
    DiscoveredCloudCliAgent {
        id: "codex".into(),
        name: "Codex".into(),
        tier: 1,
        installed: true,
        installable: false,
        binary_path: Some("/usr/local/bin/codex".into()),
        version: Some("0.9.0".into()),
        installed_version: Some("0.9.0".into()),
        wanted_version: Some("0.9.0".into()),
        needs_update: false,
        auth_state: if logged_in {
            "logged_in".into()
        } else {
            "logged_out".into()
        },
        auth_methods: vec!["device_code".into(), "loopback".into()],
        account: None,
        models: vec![
            CloudCliModel {
                id: "gpt-5.4".into(),
                label: "GPT-5.4".into(),
                reasoning: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
                default_reasoning: Some("medium".into()),
                is_default: true,
                provider_id: None,
            },
            CloudCliModel {
                id: "gpt-5.3-codex".into(),
                label: "GPT-5.3 Codex".into(),
                reasoning: vec!["medium".into(), "high".into()],
                default_reasoning: Some("high".into()),
                is_default: false,
                provider_id: None,
            },
        ],
        modes: vec![],
    }
}

#[test]
fn installation_id_roundtrip_matches_cli_agent_ids() {
    for cli in [CliAgentId::Codex, CliAgentId::Claude, CliAgentId::Copilot] {
        let id = cloud_byo_installation_id(cli);
        assert_eq!(cloud_byo_agent_from_installation_id(id), Some(cli));
    }
    assert_eq!(
        cloud_byo_agent_from_installation_id(hosted_installation().id),
        None
    );
}

#[test]
fn controls_only_appear_when_logged_in_and_project_models_and_effort() {
    let mut project = ProjectPersonalAgent {
        vm_state: PersonalVmState::Running(sample_running_wb()),
        selected_agent: Some(CliAgentId::Codex),
        ..Default::default()
    };
    project.apply_discovered_agents(vec![sample_codex(false)]);
    assert!(project.controls_for(CliAgentId::Codex).is_empty());

    project.apply_discovered_agents(vec![sample_codex(true)]);
    let controls = project.controls_for(CliAgentId::Codex);
    assert_eq!(controls.len(), 2);
    assert_eq!(controls[0].id, AgentSessionControlId::Model);
    assert_eq!(controls[0].value.as_deref(), Some("gpt-5.4"));
    assert_eq!(controls[0].options.len(), 2);
    assert_eq!(controls[1].id, AgentSessionControlId::Effort);
    assert_eq!(controls[1].value.as_deref(), Some("medium"));

    project
        .selected_models
        .insert(CliAgentId::Codex, "gpt-5.3-codex".into());
    project
        .selected_efforts
        .insert(CliAgentId::Codex, ReasoningEffort::High);
    let sel = project.active_selection().unwrap();
    assert_eq!(sel.agent_id, CliAgentId::Codex);
    assert_eq!(sel.model.as_deref(), Some("gpt-5.3-codex"));
    assert_eq!(sel.reasoning_effort, Some(ReasoningEffort::High));
}

#[test]
fn visible_installations_hide_byo_when_server_reports_unsupported() {
    let mut store = PersonalAgentStore::default();
    let default_list = cloud_visible_installations(&store, "proj-1");
    assert_eq!(default_list[0].id, hosted_installation().id);
    assert!(default_list.iter().any(|i| i.id == "codex"));
    assert!(default_list.iter().any(|i| i.id == "claude"));
    assert!(default_list.iter().any(|i| i.id == "github-copilot"));
    // Legacy `cloud-byo-*` aliases still resolve cleanly.
    assert_eq!(
        cloud_byo_agent_from_installation_id("cloud-byo-codex"),
        Some(CliAgentId::Codex)
    );
    assert_eq!(
        cloud_byo_agent_from_installation_id("cloud-byo-claude"),
        Some(CliAgentId::Claude)
    );
    assert_eq!(
        cloud_byo_agent_from_installation_id("cloud-byo-copilot"),
        Some(CliAgentId::Copilot)
    );

    store.projects.insert(
        "proj-1".into(),
        ProjectPersonalAgent {
            vm_state: PersonalVmState::Unsupported,
            ..Default::default()
        },
    );
    let fallback = cloud_visible_installations(&store, "proj-1");
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].id, hosted_installation().id);
}

#[test]
fn visible_installations_follow_what_the_computer_offers_after_it_answers() {
    // An older server whose catalog has Codex but not Copilot.
    let mut store = PersonalAgentStore::default();
    let mut project = ProjectPersonalAgent {
        vm_state: PersonalVmState::Running(sample_running_wb()),
        ..Default::default()
    };
    project.apply_discovered_agents(vec![sample_codex(false)]);
    store.projects.insert("proj-old".into(), project);
    let ids: Vec<_> = cloud_visible_installations(&store, "proj-old")
        .iter()
        .map(|i| i.id)
        .collect();
    assert_eq!(ids, vec![hosted_installation().id, "codex"]);

    // The chosen CLI stays listed so its status row can explain itself.
    store.projects.get_mut("proj-old").unwrap().selected_agent = Some(CliAgentId::Copilot);
    let ids: Vec<_> = cloud_visible_installations(&store, "proj-old")
        .iter()
        .map(|i| i.id)
        .collect();
    assert!(ids.contains(&"github-copilot"));
    assert_eq!(
        cloud_cli_readiness(store.project("proj-old").unwrap(), CliAgentId::Copilot),
        CloudCliReadiness::NotOffered
    );
}

#[test]
fn trigger_summary_names_the_agent_when_logged_out_and_the_model_when_logged_in() {
    let mut store = PersonalAgentStore::default();
    let mut project = ProjectPersonalAgent {
        vm_state: PersonalVmState::Running(sample_running_wb()),
        selected_agent: Some(CliAgentId::Codex),
        ..Default::default()
    };
    project.apply_discovered_agents(vec![sample_codex(false)]);
    store.projects.insert("proj-1".into(), project);

    let (icon, label, hint) = cloud_trigger_summary(&store, "proj-1");
    assert_eq!(icon.as_deref(), Some("codex"));
    assert_eq!(label, "Codex");
    // What it waits on is the status row's job, not the trigger's.
    assert_eq!(hint, None);

    store
        .projects
        .get_mut("proj-1")
        .unwrap()
        .apply_discovered_agents(vec![sample_codex(true)]);
    let (icon, label, effort) = cloud_trigger_summary(&store, "proj-1");
    assert_eq!(icon.as_deref(), Some("codex"));
    assert_eq!(label, "GPT-5.4");
    assert!(effort.is_some());
}

#[gpui::test]
fn store_probe_discovers_running_vm_and_inspects_cli_models(cx: &mut gpui::TestAppContext) {
    use crate::cloud::auth::model::ApiRequest;
    use crate::workspace::cloud::services::Transport;
    use serde_json::{Value, json};

    struct MockPersonalTransport;
    impl Transport for MockPersonalTransport {
        fn request(&self, req: ApiRequest) -> crate::workspace::cloud::services::Result<Value> {
            if req.path.ends_with("/workbench/personal-agent") {
                return Ok(json!({
                    "personal_agent": {
                        "id": "wb-p-1",
                        "state": "running",
                        "profile": "personal_agent",
                        "workbench_kind": "personal_agent",
                        "internet_access": true
                    }
                }));
            }
            if req.path.ends_with("/workbench/personal-agent/agents") {
                return Ok(json!({
                    "agents": [{
                        "id": "codex",
                        "name": "Codex",
                        "tier": 1,
                        "installed": true,
                        "installable": false,
                        "auth_state": "logged_in"
                    }]
                }));
            }
            if req.path.ends_with("/workbench/personal-agent/agents/codex") {
                return Ok(json!({
                    "id": "codex",
                    "name": "Codex",
                    "tier": 1,
                    "installed": true,
                    "installable": false,
                    "auth_state": "logged_in",
                    "models": [{
                        "id": "gpt-5.4",
                        "label": "GPT-5.4",
                        "reasoning": ["low", "medium", "high"]
                    }]
                }));
            }
            Err(ServiceError::Status(404))
        }
    }

    let store = cx.update(global_personal_agent);
    store.update(cx, |s, cx| {
        s.set_client_factory(Some(Arc::new(|| {
            Some(Client::new(Arc::new(MockPersonalTransport)))
        })));
        s.probe_status("proj-live", cx);
    });

    cx.run_until_parked();

    store.read_with(cx, |s, _| {
        assert!(s.is_vm_running("proj-live"));
        assert!(s.is_cli_logged_in("proj-live", CliAgentId::Codex));
        let controls = s
            .project("proj-live")
            .unwrap()
            .controls_for(CliAgentId::Codex);
        assert_eq!(controls.len(), 2);
        assert_eq!(controls[0].value.as_deref(), Some("gpt-5.4"));
    });

    // Also verify seed_for_test helper.
    store.update(cx, |s, cx| {
        s.seed_for_test(
            "proj-seed",
            sample_running_wb(),
            vec![sample_codex(true)],
            cx,
        );
    });
    assert!(store.read_with(cx, |s, _| {
        s.is_cli_logged_in("proj-seed", CliAgentId::Codex)
    }));
}

#[gpui::test]
fn uninstalled_byo_cli_offers_one_sign_in_that_installs_along_the_way(
    cx: &mut gpui::TestAppContext,
) {
    let store = cx.update(global_personal_agent);
    let uninstalled_claude = DiscoveredCloudCliAgent {
        id: "claude".into(),
        name: "Claude Code".into(),
        tier: 1,
        installed: false,
        installable: true,
        binary_path: None,
        version: None,
        installed_version: None,
        wanted_version: Some("2.1.337".into()),
        needs_update: false,
        auth_state: "not_installed".into(),
        auth_methods: Vec::new(),
        account: None,
        models: Vec::new(),
        modes: Vec::new(),
    };
    store.update(cx, |s, cx| {
        s.seed_for_test(
            "proj-fresh",
            sample_running_wb(),
            vec![uninstalled_claude],
            cx,
        );
        s.select_agent("proj-fresh", Some(CliAgentId::Claude), cx);
    });

    store.read_with(cx, |s, _| {
        // The trigger only names the Agent; no install/sign-in jargon.
        let (_icon, label, hint) = cloud_trigger_summary(s, "proj-fresh");
        assert_eq!(label, "Claude Code");
        assert_eq!(hint, None);
        let project = s.project("proj-fresh").unwrap();
        assert_eq!(
            cloud_cli_readiness(project, CliAgentId::Claude),
            CloudCliReadiness::NeedsSignIn { expired: false }
        );
        let row = cloud_status_row_model(s, "proj-fresh", "Trash can", false).unwrap();
        assert_eq!(
            row.actions,
            vec![StatusAction::SignIn {
                label: tf(
                    "cloud.agentCompute.signIn",
                    &[("account", Arg::Text("Claude".to_owned()))]
                )
            }]
        );
        assert_eq!(
            s.readiness_notice("proj-fresh", CliAgentId::Claude, "Trash can"),
            row.text
        );
        let notice = build_cloud_menu_notice(
            "proj-fresh",
            "Trash can",
            Some(CliAgentId::Claude),
            project,
            false,
            &store,
        )
        .expect("sign-in card");
        assert_eq!(notice.selector, "cloud-byo-sign-in");
        let setup = notice.setup.expect("first-use card");
        assert_eq!(
            setup.title.as_ref(),
            tf(
                "cloud.agentCompute.setup.firstUseTitle",
                &[
                    ("agent", Arg::Text("Claude Code".to_owned())),
                    ("computer", Arg::Text("Trash can".to_owned())),
                ]
            )
        );
        assert_eq!(
            notice.heading.as_deref(),
            Some(
                tf(
                    "cloud.agentCompute.billing.byo",
                    &[("plan", Arg::Text("Claude".to_owned()))]
                )
                .as_str()
            )
        );
    });
}

struct ScriptedTransport {
    responses:
        std::sync::Mutex<std::collections::VecDeque<Result<serde_json::Value, ServiceError>>>,
    paths: std::sync::Mutex<Vec<(reqwest::Method, String)>>,
}

impl ScriptedTransport {
    fn new(responses: Vec<Result<serde_json::Value, ServiceError>>) -> Arc<Self> {
        Arc::new(Self {
            responses: std::sync::Mutex::new(responses.into()),
            paths: std::sync::Mutex::new(Vec::new()),
        })
    }
}

impl crate::workspace::cloud::services::Transport for ScriptedTransport {
    fn request(
        &self,
        request: crate::cloud::auth::model::ApiRequest,
    ) -> Result<serde_json::Value, ServiceError> {
        self.paths
            .lock()
            .unwrap()
            .push((request.method, request.path));
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(ServiceError::Unavailable))
    }
}

#[test]
fn open_and_wait_surfaces_backend_operation_error_immediately() {
    let transport = ScriptedTransport::new(vec![Ok(serde_json::json!({
        "personal_agent": {
            "id": "wb-1",
            "state": "allocating",
            "operation": {
                "pending": false,
                "phase": "failed",
                "error": "workbench_host_export_unsupported"
            }
        }
    }))]);
    let client = Client::new(transport);
    let err = open_and_wait_until_running_detailed(&client, "proj-1", |_| {}).unwrap_err();
    assert_eq!(
        format_wake_error(err),
        t("cloud.agentCompute.error.startFailed")
    );
}

#[test]
fn starting_computer_reads_as_one_preparing_line_with_no_vm_jargon() {
    let mut store = PersonalAgentStore::default();
    let entry = store.projects.entry("proj-waking".into()).or_default();
    entry.vm_state = PersonalVmState::Waking;
    entry.selected_agent = Some(CliAgentId::Codex);
    *entry.wake_phase.lock().unwrap() = Some("allocating".into());

    let (_icon, label, chip) = cloud_trigger_summary(&store, "proj-waking");
    assert_eq!(label, "Codex");
    assert_eq!(chip, None);
    let row = cloud_status_row_model(&store, "proj-waking", "Trash can", false).unwrap();
    assert_eq!(row.tone, StatusTone::Busy);
    assert_eq!(
        row.text,
        tf(
            "cloud.agentCompute.status.preparing",
            &[
                ("agent", Arg::Text("Codex".to_owned())),
                ("computer", Arg::Text("Trash can".to_owned())),
            ]
        )
    );
    assert_eq!(row.hint, None);
    // A sent message waiting on it says it goes out on its own.
    let row = cloud_status_row_model(&store, "proj-waking", "Trash can", true).unwrap();
    assert_eq!(
        row.hint.as_deref(),
        Some(t("cloud.agentCompute.status.thenSend"))
    );
    // After "Sign in" the same line promises the sign-in page instead.
    store
        .projects
        .get_mut("proj-waking")
        .unwrap()
        .sign_in_requested = Some(CliAgentId::Codex);
    let row = cloud_status_row_model(&store, "proj-waking", "Trash can", true).unwrap();
    assert_eq!(
        row.hint.as_deref(),
        Some(t("cloud.agentCompute.status.thenSignIn"))
    );
    for text in [row.text.as_str(), row.hint.as_deref().unwrap()] {
        for jargon in ["VM", "Step", "1/2", "quota"] {
            assert!(!text.contains(jargon), "{text:?} contains {jargon}");
        }
    }
}

#[gpui::test]
fn install_cli_auto_wakes_paused_vm_on_409_and_retries_install(cx: &mut gpui::TestAppContext) {
    let transport = ScriptedTransport::new(vec![
        // 1. First install attempt hits 409 because VM auto-paused while idle.
        Err(ServiceError::Status(409)),
        // 2. Client automatically calls POST /personal-agent/open -> running.
        Ok(serde_json::json!({
            "personal_agent": {
                "id": "wb-personal-1",
                "state": "running",
                "operation": { "pending": false, "phase": "ready", "error": null }
            }
        })),
        // 3. Client retries POST .../agents/codex/install -> succeeds.
        Ok(serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "auth_state": "needs_auth",
            "models": []
        })),
        // 4. Refresh calls GET .../agents -> reports codex installed.
        Ok(serde_json::json!({
            "agents": [{
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "needs_auth",
                "models": []
            }]
        })),
        // 5. inspect_agent for installed codex.
        Ok(serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "auth_state": "needs_auth",
            "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium", "high"] }]
        })),
    ]);
    let transport_ref = transport.clone();
    let store = cx.update(global_personal_agent);
    store.update(cx, |s, cx| {
        s.set_client_factory(Some(Arc::new(move || {
            Some(Client::new(transport_ref.clone()))
        })));
        s.seed_for_test("proj-409-install", sample_running_wb(), vec![], cx);
        s.install_cli("proj-409-install", CliAgentId::Codex, cx);
    });
    cx.run_until_parked();

    store.read_with(cx, |s, _| {
        let proj = s.project("proj-409-install").unwrap();
        assert!(
            proj.last_error.is_none(),
            "unexpected error: {:?}",
            proj.last_error
        );
        assert!(
            proj.discovered_cli(CliAgentId::Codex)
                .is_some_and(|a| a.installed)
        );
    });
    let paths = transport.paths.lock().unwrap();
    assert_eq!(
        paths[0].1,
        "/projects/proj-409-install/workbench/personal-agent/agents/codex/install"
    );
    assert_eq!(
        paths[1].1,
        "/projects/proj-409-install/workbench/personal-agent/open"
    );
    assert_eq!(
        paths[2].1,
        "/projects/proj-409-install/workbench/personal-agent/agents/codex/install"
    );
}

#[gpui::test]
fn refresh_agents_auto_wakes_paused_vm_on_409_and_recovers(cx: &mut gpui::TestAppContext) {
    let transport = ScriptedTransport::new(vec![
        // 1. First discover hits 409 because VM auto-paused.
        Err(ServiceError::Status(409)),
        // 2. Client automatically wakes VM via POST /personal-agent/open.
        Ok(serde_json::json!({
            "personal_agent": {
                "id": "wb-personal-1",
                "state": "running",
                "operation": { "pending": false, "phase": "ready", "error": null }
            }
        })),
        // 3. Client retries discover -> returns logged-in Codex.
        Ok(serde_json::json!({
            "agents": [{
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "logged_in",
                "models": []
            }]
        })),
        // 4. inspect_agent enriches models.
        Ok(serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "auth_state": "logged_in",
            "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium", "high"] }]
        })),
    ]);
    let transport_ref = transport.clone();
    let store = cx.update(global_personal_agent);
    store.update(cx, |s, cx| {
        s.set_client_factory(Some(Arc::new(move || {
            Some(Client::new(transport_ref.clone()))
        })));
        s.seed_for_test("proj-409-refresh", sample_running_wb(), vec![], cx);
        s.refresh_agents("proj-409-refresh", cx);
    });
    cx.run_until_parked();

    store.read_with(cx, |s, _| {
        let proj = s.project("proj-409-refresh").unwrap();
        assert!(
            proj.last_error.is_none(),
            "unexpected error: {:?}",
            proj.last_error
        );
        assert!(proj.is_cli_logged_in(CliAgentId::Codex));
    });
}

#[gpui::test]
fn start_oauth_login_auto_wakes_on_409_and_completes_via_proxy_absolute_uri(
    cx: &mut gpui::TestAppContext,
) {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let free_port = probe.local_addr().unwrap().port();
    drop(probe);

    let transport = ScriptedTransport::new(vec![
        // 1. start_auth hits 409 because VM auto-paused.
        Err(ServiceError::Status(409)),
        // 2. Transparent wake via POST /personal-agent/open.
        Ok(serde_json::json!({
            "personal_agent": {
                "id": "wb-personal-1",
                "state": "running",
                "operation": { "pending": false, "phase": "ready", "error": null }
            }
        })),
        // 3. Retry start_auth succeeds with OpenAI-style 127.0.0.1 callback URL.
        Ok(serde_json::json!({
            "session_id": "sess-e2e-1",
            "agent_id": "codex",
            "auth_url": format!(
                "https://auth.openai.com/oauth/authorize?response_type=code&redirect_uri=http%3A%2F%2F127.0.0.1%3A{free_port}%2Fauth%2Fcallback&state=st_e2e"
            ),
            "callback_port": free_port,
            "mode": "loopback"
        })),
        // 4. complete_auth confirms logged_in.
        Ok(serde_json::json!({
            "status": "logged_in",
            "agent_id": "codex",
            "auth_state": "logged_in",
            "exit_code": 0
        })),
        // 5. Post-login refresh_agents -> discover_agents.
        Ok(serde_json::json!({
            "agents": [{
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "logged_in",
                "models": []
            }]
        })),
        // 6. inspect_agent enriches Codex models.
        Ok(serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "auth_state": "logged_in",
            "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium", "high"] }]
        })),
    ]);

    let browser_resp = Arc::new(std::sync::Mutex::new(String::new()));
    let browser_resp_bg = browser_resp.clone();
    let browser_handle = Arc::new(std::sync::Mutex::new(None));
    let browser_handle_bg = browser_handle.clone();
    let transport_ref = transport.clone();

    let store = cx.update(global_personal_agent);
    store.update(cx, |s, cx| {
        s.set_client_factory(Some(Arc::new(move || Some(Client::new(transport_ref.clone())))));
        s.set_browser_opener(Some(Arc::new(move |auth_url| {
            assert!(auth_url.contains("auth.openai.com"));
            let resp_slot = browser_resp_bg.clone();
            let handle = std::thread::spawn(move || {
                // Simulate Chrome speculative preconnect + proxy absolute-form GET.
                let _idle_preconnect = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                let mut stream = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                let req = format!(
                    "GET http://127.0.0.1:{free_port}/auth/callback?code=ac.1.e2e_ok&state=st_e2e HTTP/1.1\r\nHost: 127.0.0.1:{free_port}\r\n\r\n"
                );
                stream.write_all(req.as_bytes()).unwrap();
                let mut resp = String::new();
                let _ = stream.read_to_string(&mut resp);
                *resp_slot.lock().unwrap() = resp;
            });
            *browser_handle_bg.lock().unwrap() = Some(handle);
            Ok(())
        })));
        s.seed_for_test("proj-oauth-e2e", sample_running_wb(), vec![sample_codex(false)], cx);
        s.start_oauth_login("proj-oauth-e2e", CliAgentId::Codex, cx);
    });

    cx.run_until_parked();
    if let Some(handle) = browser_handle.lock().unwrap().take() {
        handle.join().unwrap();
    }

    let resp = browser_resp.lock().unwrap().clone();
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "browser got: {resp}");
    assert!(resp.contains("Signed in"), "browser got: {resp}");

    store.read_with(cx, |s, _| {
        let proj = s.project("proj-oauth-e2e").unwrap();
        assert!(proj.auth_in_flight.is_none());
        assert!(
            proj.last_error.is_none(),
            "unexpected error: {:?}",
            proj.last_error
        );
        assert!(proj.is_cli_logged_in(CliAgentId::Codex));
    });
}

#[gpui::test]
fn start_oauth_login_surfaces_502_failure_and_clears_in_flight_state(
    cx: &mut gpui::TestAppContext,
) {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let free_port = probe.local_addr().unwrap().port();
    drop(probe);

    let transport = ScriptedTransport::new(vec![
        Ok(serde_json::json!({
            "session_id": "sess-e2e-fail",
            "agent_id": "codex",
            "auth_url": format!(
                "https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A{free_port}%2Fauth%2Fcallback"
            ),
            "callback_port": free_port,
            "mode": "loopback"
        })),
        Err(ServiceError::Status(502)),
    ]);

    let browser_resp = Arc::new(std::sync::Mutex::new(String::new()));
    let browser_resp_bg = browser_resp.clone();
    let browser_handle = Arc::new(std::sync::Mutex::new(None));
    let browser_handle_bg = browser_handle.clone();
    let transport_ref = transport.clone();

    let store = cx.update(global_personal_agent);
    store.update(cx, |s, cx| {
        s.set_client_factory(Some(Arc::new(move || Some(Client::new(transport_ref.clone())))));
        s.set_browser_opener(Some(Arc::new(move |_auth_url| {
            let resp_slot = browser_resp_bg.clone();
            let handle = std::thread::spawn(move || {
                let mut stream = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                stream
                    .write_all(
                        b"GET /auth/callback?code=bad_code&state=st HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                    )
                    .unwrap();
                let mut resp = String::new();
                let _ = stream.read_to_string(&mut resp);
                *resp_slot.lock().unwrap() = resp;
            });
            *browser_handle_bg.lock().unwrap() = Some(handle);
            Ok(())
        })));
        s.seed_for_test("proj-oauth-fail", sample_running_wb(), vec![sample_codex(false)], cx);
        s.start_oauth_login("proj-oauth-fail", CliAgentId::Codex, cx);
    });

    cx.run_until_parked();
    if let Some(handle) = browser_handle.lock().unwrap().take() {
        handle.join().unwrap();
    }

    let resp = browser_resp.lock().unwrap().clone();
    assert!(
        resp.starts_with("HTTP/1.1 502 Bad Gateway"),
        "browser got: {resp}"
    );
    assert!(
        resp.contains("Sign-in did not complete"),
        "browser got: {resp}"
    );

    store.read_with(cx, |s, _| {
        let proj = s.project("proj-oauth-fail").unwrap();
        assert!(proj.auth_in_flight.is_none());
        assert_eq!(
            proj.last_error.as_deref(),
            Some(t("cloud.agentCompute.error.requestFailed"))
        );
        assert!(!proj.is_cli_logged_in(CliAgentId::Codex));
    });
}

#[test]
fn issue_exec_ticket_with_wake_retries_once_after_409_and_flags_legacy_fallback_statuses() {
    let transport = ScriptedTransport::new(vec![
        Err(ServiceError::Status(409)),
        Ok(serde_json::json!({
            "personal_agent": { "id": "pa-1", "state": "running" }
        })),
        Ok(serde_json::json!({
            "ticket": "p.sig",
            "protocol": "puppyone.agent-exec.v1",
            "ticket_protocol_prefix": "puppyone.agent-exec.ticket.",
            "expires_at": 1_900_000_000
        })),
    ]);
    let client = Client::new(transport.clone());
    let ticket = issue_exec_ticket_with_wake(&client, "proj-wake", true).unwrap();
    assert_eq!(ticket.protocol, "puppyone.agent-exec.v1");
    assert!(should_fallback_to_legacy_http(&ServiceError::Status(404)));
    assert!(should_fallback_to_legacy_http(&ServiceError::Status(405)));
    assert!(should_fallback_to_legacy_http(&ServiceError::Status(503)));
    assert!(!should_fallback_to_legacy_http(&ServiceError::Status(401)));
    assert!(!should_fallback_to_legacy_http(&ServiceError::Status(403)));
}

#[test]
fn spawn_personal_byo_stream_turn_falls_back_cleanly_without_broker() {
    let transport = ScriptedTransport::new(vec![Ok(serde_json::json!({
        "run_id": "byo-legacy-1",
        "status": "completed",
        "text": "Legacy reply OK",
        "exit_code": 0
    }))]);
    let client = Client::new(transport);
    let mut handle = spawn_personal_byo_stream_turn(ByoTurn {
        broker_and_binding: None,
        client,
        project_id: "proj-legacy".into(),
        vm_known_running: true,
        request: PersonalAgentRunRequest {
            agent_id: CliAgentId::Codex,
            prompt: "hello".into(),
            model: None,
            reasoning_effort: None,
            cwd: None,
            session_id: None,
            run_id: Some("byo-legacy-1".into()),
        },
        provider_session_id: None,
    });
    let update = handle.updates.recv_blocking().unwrap();
    assert_eq!(
        update,
        RemoteByoUpdate::Completed {
            text: "Legacy reply OK".into(),
            provider_session_id: None,
        }
    );
    assert!(handle.request_stop());
}

#[test]
fn open_and_discover_retry_transient_503_before_succeeding() {
    let transport = ScriptedTransport::new(vec![
        Err(ServiceError::Status(503)),
        Ok(serde_json::json!({
            "personal_agent": {
                "id": "wb-retry-1",
                "state": "running",
                "operation": { "pending": false, "phase": "ready", "error": null }
            }
        })),
        Err(ServiceError::Status(503)),
        Ok(serde_json::json!({
            "agents": [{
                "id": "codex",
                "name": "Codex",
                "installed": true,
                "auth_state": "logged_in",
                "models": []
            }]
        })),
        Ok(serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "installed": true,
            "auth_state": "logged_in",
            "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["high"] }]
        })),
    ]);
    let client = Client::new(transport);
    let wb = open_and_wait_until_running(&client, "proj-503").unwrap();
    assert!(wb.is_running());
    let agents = discover_and_inspect_all(None, &client, "proj-503").unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].models.len(), 1);
}

#[test]
fn structured_personal_agent_errors_surface_code_stage_request_id_and_retry_policy() {
    let req_id = crate::cloud::auth::model::RequestId::parse("req_diag_503").unwrap();
    let detailed_503 = ServiceError::Detailed {
        status: 503,
        code: Some("personal_agent_connection_unavailable"),
        stage: Some("connect"),
        retryable: Some(true),
        request_id: Some(req_id),
    };
    assert!(is_transient_open_error(&detailed_503));
    assert!(!should_fallback_to_legacy_http(&detailed_503));
    let formatted = format_api_error(detailed_503);
    assert_eq!(
        formatted,
        t("cloud.agentCompute.error.startingOrReconnecting")
    );
    assert!(!formatted.contains("HTTP 503"), "formatted: {formatted}");
    assert!(
        !formatted.contains("personal_agent_connection_unavailable"),
        "formatted: {formatted}"
    );

    // Non-retryable 503 (`personal_agent_thin_executor_unsupported`) stops open retries
    // and triggers graceful legacy HTTP fallback instead.
    let unsupported = ServiceError::Detailed {
        status: 503,
        code: Some("personal_agent_thin_executor_unsupported"),
        stage: Some("exec_capabilities"),
        retryable: Some(false),
        request_id: Some(req_id),
    };
    assert!(!is_transient_open_error(&unsupported));
    assert!(should_fallback_to_legacy_http(&unsupported));
    assert_eq!(
        format_api_error(unsupported),
        t("cloud.agentCompute.error.runtimeUpdating")
    );

    // 409 Detailed error still triggers auto-wake conflict handling.
    let not_running = ServiceError::Detailed {
        status: 409,
        code: Some("personal_agent_not_running"),
        stage: Some("connect_worker_lost"),
        retryable: Some(true),
        request_id: Some(req_id),
    };
    assert!(is_not_running_conflict(&not_running));
    let formatted_409 = format_api_error(not_running);
    assert_eq!(formatted_409, t("cloud.agentCompute.error.paused"));
    assert!(!formatted_409.contains("stage:"));
    assert!(!formatted_409.contains("ref:"));

    // Rebuilding compute maps to friendly restarting copy without VM/HTTP jargon.
    let rebuilding = ServiceError::Detailed {
        status: 503,
        code: Some("workbench_preparing"),
        stage: Some("recreate"),
        retryable: Some(true),
        request_id: None,
    };
    assert_eq!(
        format_api_error(rebuilding),
        t("cloud.agentCompute.error.restarting")
    );
}

#[gpui::test]
fn device_code_oauth_polls_to_logged_in_shows_account_and_logout_wipes_cloud_state(
    cx: &mut TestAppContext,
) {
    let transport = ScriptedTransport::new(vec![
        // 1. POST .../auth/start { method: "device_code" }
        Ok(serde_json::json!({
            "session_id": "sess-dev-e2e",
            "agent_id": "codex",
            "mode": "device_code",
            "auth_url": "https://auth.openai.com/codex/device",
            "user_code": "N0MH-PGNC8",
            "callback_port": null,
            "expires_at": "2099-01-01T00:00:00Z"
        })),
        // 2. First GET .../auth/status -> pending
        Ok(serde_json::json!({
            "status": "pending",
            "agent_id": "codex",
            "mode": "device_code",
            "auth_state": "needs_auth",
            "auth_url": "https://auth.openai.com/codex/device",
            "user_code": "N0MH-PGNC8"
        })),
        // 3. Second GET .../auth/status -> logged_in
        Ok(serde_json::json!({
            "status": "logged_in",
            "agent_id": "codex",
            "mode": "device_code",
            "auth_state": "logged_in",
            "account": { "label": "alice@puppyone.dev (Plus)", "email": "alice@puppyone.dev", "plan": "plus" }
        })),
        // 4. Post-login refresh_agents -> discover_agents
        Ok(serde_json::json!({
            "agents": [{
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"],
                "account": { "label": "alice@puppyone.dev (Plus)", "email": "alice@puppyone.dev", "plan": "plus" },
                "models": []
            }]
        })),
        // 5. Post-login inspect_agent
        Ok(serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "auth_state": "logged_in",
            "auth_methods": ["device_code", "loopback"],
            "account": { "label": "alice@puppyone.dev (Plus)", "email": "alice@puppyone.dev", "plan": "plus" },
            "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium", "high"], "default_reasoning": "high", "is_default": true }]
        })),
        // 6. POST .../auth/logout
        Ok(serde_json::json!({
            "status": "logged_out",
            "agent_id": "codex",
            "auth_state": "needs_auth"
        })),
    ]);
    let opened_urls = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let opened_clone = opened_urls.clone();
    let store = cx.new(|_| PersonalAgentStore::default());
    let transport_clone = transport.clone();
    store.update(cx, |s, cx| {
        s.set_client_factory(Some(Arc::new(move || {
            Some(Client::new(transport_clone.clone()))
        })));
        s.set_browser_opener(Some(Arc::new(move |url| {
            opened_clone.lock().unwrap().push(url.to_owned());
            Ok(())
        })));
        s.seed_for_test(
            "proj-dev-e2e",
            sample_running_wb(),
            vec![sample_codex(false)],
            cx,
        );
        s.start_oauth_login_with_method(
            "proj-dev-e2e",
            CliAgentId::Codex,
            CloudCliAuthMethod::DeviceCode,
            cx,
        );
    });
    cx.run_until_parked();

    // Device-code login finished: verification page opened, account & live models loaded.
    assert_eq!(
        opened_urls.lock().unwrap().as_slice(),
        ["https://auth.openai.com/codex/device"]
    );
    store.read_with(cx, |s, _| {
        let proj = s.project("proj-dev-e2e").unwrap();
        assert!(proj.auth_in_flight.is_none());
        assert!(proj.last_error.is_none());
        assert!(proj.is_cli_logged_in(CliAgentId::Codex));
        let notice = build_cloud_menu_notice(
            "proj-dev-e2e",
            "Trash can",
            Some(CliAgentId::Codex),
            proj,
            false,
            &store,
        )
        .unwrap();
        assert_eq!(notice.selector, "cloud-byo-ready");
        assert_eq!(
            notice.footer_account.as_deref(),
            Some(
                tf(
                    "cloud.agentCompute.signedInAs",
                    &[
                        ("computer", Arg::Text("Trash can".into())),
                        ("label", Arg::Text("alice@puppyone.dev (Plus)".into())),
                    ]
                )
                .as_str()
            )
        );
        assert!(notice.footer_action_label.is_some());
    });

    // Sign out wipes only the Cloud VM CLI credentials & restores Sign-in buttons.
    store.update(cx, |s, cx| {
        s.logout_cli("proj-dev-e2e", CliAgentId::Codex, cx);
    });
    cx.run_until_parked();
    store.read_with(cx, |s, _| {
        let proj = s.project("proj-dev-e2e").unwrap();
        assert!(proj.logging_out.is_none());
        assert!(!proj.is_cli_logged_in(CliAgentId::Codex));
        let notice = build_cloud_menu_notice(
            "proj-dev-e2e",
            "Trash can",
            Some(CliAgentId::Codex),
            proj,
            false,
            &store,
        )
        .unwrap();
        assert_eq!(notice.selector, "cloud-byo-sign-in");
        // One button, one account: "Sign in to ChatGPT".
        assert_eq!(
            notice.setup.map(|setup| setup.action_label.to_string()),
            Some(tf(
                "cloud.agentCompute.signIn",
                &[("account", Arg::Text("ChatGPT".into()))]
            ))
        );
    });
}

#[gpui::test]
fn t10_unknown_auth_state_shows_checking_with_retry_and_never_prompts_login(
    cx: &mut gpui::TestAppContext,
) {
    let store = cx.new(|_| PersonalAgentStore::default());
    let unknown_claude = DiscoveredCloudCliAgent {
        id: "claude".into(),
        name: "Claude Code".into(),
        tier: 1,
        installed: true,
        installable: true,
        binary_path: Some("/home/node/.local/bin/claude".into()),
        version: Some("2.1.337".into()),
        installed_version: Some("2.1.337".into()),
        wanted_version: Some("2.1.337".into()),
        needs_update: false,
        auth_state: "unknown".into(),
        auth_methods: vec!["loopback".into(), "code_paste".into()],
        account: None,
        models: Vec::new(),
        modes: vec!["agent".into(), "plan".into()],
    };
    assert!(unknown_claude.is_auth_unknown());
    assert!(!unknown_claude.is_logged_in());
    assert!(!unknown_claude.needs_auth());

    store.update(cx, |s, cx| {
        s.seed_for_test(
            "proj-unknown",
            sample_running_wb(),
            vec![unknown_claude.clone()],
            cx,
        );
        s.select_agent("proj-unknown", Some(CliAgentId::Claude), cx);
    });

    store.read_with(cx, |s, _| {
        let proj = s.project("proj-unknown").unwrap();
        let (_icon, _label, chip) = cloud_trigger_summary(s, "proj-unknown");
        assert_eq!(chip, None);
        let (_icon, _label, pinned_chip) =
            cloud_pinned_byo_trigger_summary(s, "proj-unknown", CliAgentId::Claude, None, None);
        assert_eq!(pinned_chip, None);
        assert_eq!(
            cloud_cli_readiness(proj, CliAgentId::Claude),
            CloudCliReadiness::CheckingSignIn
        );
        let row = cloud_status_row_model(s, "proj-unknown", "Trash can", false).unwrap();
        assert_eq!(row.tone, StatusTone::Busy);
        assert_eq!(row.actions, vec![StatusAction::Retry]);
        assert_eq!(
            s.readiness_notice("proj-unknown", CliAgentId::Claude, "Trash can"),
            row.text
        );
        // The menu never offers a sign-in while the answer is unknown.
        let notice = build_cloud_menu_notice(
            "proj-unknown",
            "Trash can",
            Some(CliAgentId::Claude),
            proj,
            false,
            &store,
        )
        .unwrap();
        assert_eq!(notice.selector, "cloud-byo-loading");
        assert!(notice.setup.is_none());
        assert!(proj.auth_in_flight.is_none());
    });
}

#[gpui::test]
fn selecting_outdated_cli_triggers_background_reinstall_without_requiring_relogin(
    cx: &mut gpui::TestAppContext,
) {
    let transport = ScriptedTransport::new(vec![
        Ok(serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "binary_path": "/home/node/.local/bin/codex",
            "version": "codex-cli 0.174.0",
            "installed_version": "0.174.0",
            "wanted_version": "0.174.0",
            "needs_update": false,
            "auth_state": "logged_in",
            "auth_methods": ["device_code", "loopback"],
            "models": []
        })),
        Ok(serde_json::json!({
            "agents": [{
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "binary_path": "/home/node/.local/bin/codex",
                "version": "codex-cli 0.174.0",
                "installed_version": "0.174.0",
                "wanted_version": "0.174.0",
                "needs_update": false,
                "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"]
            }]
        })),
        Ok(serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "binary_path": "/home/node/.local/bin/codex",
            "version": "codex-cli 0.174.0",
            "installed_version": "0.174.0",
            "wanted_version": "0.174.0",
            "needs_update": false,
            "auth_state": "logged_in",
            "auth_methods": ["device_code", "loopback"],
            "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "is_default": true }]
        })),
    ]);

    let store = cx.new(|_| PersonalAgentStore::default());
    let outdated_codex = DiscoveredCloudCliAgent {
        id: "codex".into(),
        name: "Codex".into(),
        tier: 1,
        installed: true,
        installable: true,
        binary_path: Some("/home/node/.local/bin/codex".into()),
        version: Some("codex-cli 0.170.0".into()),
        installed_version: Some("0.170.0".into()),
        wanted_version: Some("0.174.0".into()),
        needs_update: true,
        auth_state: "logged_in".into(),
        auth_methods: vec!["device_code".into(), "loopback".into()],
        account: None,
        models: Vec::new(),
        modes: vec!["agent".into()],
    };
    assert!(outdated_codex.needs_version_update());

    store.update(cx, |s, cx| {
        let t: Arc<dyn crate::workspace::cloud::services::Transport> = transport.clone();
        s.set_client_factory(Some(Arc::new(move || Some(Client::new(t.clone())))));
        s.seed_for_test(
            "proj-upgrade",
            sample_running_wb(),
            vec![outdated_codex],
            cx,
        );
        s.select_agent("proj-upgrade", Some(CliAgentId::Codex), cx);
    });
    cx.run_until_parked();

    let paths = transport.paths.lock().unwrap();
    assert!(
        paths
            .iter()
            .any(|(m, p)| *m == reqwest::Method::POST && p.ends_with("/agents/codex/install")),
        "expected background install request, got {:?}",
        *paths
    );
    store.read_with(cx, |s, _| {
        let proj = s.project("proj-upgrade").unwrap();
        let codex = proj.discovered_cli(CliAgentId::Codex).unwrap();
        assert_eq!(codex.installed_version.as_deref(), Some("0.174.0"));
        assert_eq!(codex.wanted_version.as_deref(), Some("0.174.0"));
        assert!(!codex.needs_version_update());
        assert!(codex.is_logged_in());
        assert!(proj.auth_in_flight.is_none());
    });
}

fn claude_with_auth(installed: bool, auth_state: &str) -> DiscoveredCloudCliAgent {
    DiscoveredCloudCliAgent {
        id: "claude".into(),
        name: "Claude Code".into(),
        tier: 1,
        installed,
        installable: true,
        binary_path: installed.then(|| "/home/node/.local/bin/claude".into()),
        version: installed.then(|| "2.1.337".into()),
        installed_version: installed.then(|| "2.1.337".into()),
        wanted_version: Some("2.1.337".into()),
        needs_update: false,
        auth_state: auth_state.into(),
        auth_methods: vec!["loopback".into()],
        account: None,
        models: Vec::new(),
        modes: vec!["agent".into()],
    }
}

#[gpui::test]
fn readiness_tracks_install_sign_in_unknown_and_clears_when_ready(cx: &mut gpui::TestAppContext) {
    let store = cx.new(|_| PersonalAgentStore::default());
    let readiness = |cx: &mut gpui::TestAppContext| {
        store.read_with(cx, |s, _| {
            cloud_cli_readiness(s.project("proj-card").unwrap(), CliAgentId::Claude)
        })
    };

    // Not installed yet: still one sign-in (it installs along the way).
    store.update(cx, |s, cx| {
        s.seed_for_test(
            "proj-card",
            sample_running_wb(),
            vec![claude_with_auth(false, "not_installed")],
            cx,
        );
        s.select_agent("proj-card", Some(CliAgentId::Claude), cx);
    });
    assert_eq!(
        readiness(cx),
        CloudCliReadiness::NeedsSignIn { expired: false }
    );

    store.update(cx, |s, cx| {
        s.seed_for_test(
            "proj-card",
            sample_running_wb(),
            vec![claude_with_auth(true, "needs_auth")],
            cx,
        );
    });
    assert_eq!(
        readiness(cx),
        CloudCliReadiness::NeedsSignIn { expired: false }
    );

    store.update(cx, |s, cx| {
        s.seed_for_test(
            "proj-card",
            sample_running_wb(),
            vec![claude_with_auth(true, "expired")],
            cx,
        );
    });
    assert_eq!(
        readiness(cx),
        CloudCliReadiness::NeedsSignIn { expired: true }
    );

    store.update(cx, |s, cx| {
        s.seed_for_test(
            "proj-card",
            sample_running_wb(),
            vec![claude_with_auth(true, "unknown")],
            cx,
        );
    });
    assert_eq!(readiness(cx), CloudCliReadiness::CheckingSignIn);

    // Signed in but no models yet: says so, never asks to sign in again.
    store.update(cx, |s, cx| {
        s.seed_for_test(
            "proj-card",
            sample_running_wb(),
            vec![claude_with_auth(true, "logged_in")],
            cx,
        );
    });
    assert_eq!(readiness(cx), CloudCliReadiness::NoModels);

    let mut ready = claude_with_auth(true, "logged_in");
    ready.models = sample_codex(true).models;
    store.update(cx, |s, cx| {
        s.seed_for_test("proj-card", sample_running_wb(), vec![ready], cx);
    });
    assert_eq!(readiness(cx), CloudCliReadiness::Ready);
    store.read_with(cx, |s, _| {
        assert_eq!(
            cloud_status_row_model(s, "proj-card", "Trash can", true),
            None
        );
    });

    // A computer whose catalog does not list the CLI says so instead of spinning.
    store.update(cx, |s, cx| {
        s.seed_for_test(
            "proj-card",
            sample_running_wb(),
            vec![sample_codex(true)],
            cx,
        );
    });
    assert_eq!(readiness(cx), CloudCliReadiness::NotOffered);
}

#[test]
fn sign_in_prefers_device_codes_and_names_the_right_account() {
    assert_eq!(
        preferred_auth_method(CliAgentId::Codex, None),
        CloudCliAuthMethod::DeviceCode
    );
    assert_eq!(
        preferred_auth_method(CliAgentId::Copilot, None),
        CloudCliAuthMethod::DeviceCode
    );
    assert_eq!(
        preferred_auth_method(CliAgentId::Claude, None),
        CloudCliAuthMethod::Loopback
    );
    assert_eq!(
        preferred_auth_method(
            CliAgentId::Claude,
            Some(&claude_with_auth(true, "needs_auth"))
        ),
        CloudCliAuthMethod::Loopback
    );
    assert_eq!(
        preferred_auth_method(CliAgentId::Codex, Some(&sample_codex(false))),
        CloudCliAuthMethod::DeviceCode
    );
    assert_eq!(cli_account_name(CliAgentId::Codex), "ChatGPT");
    assert_eq!(cli_account_name(CliAgentId::Claude), "Claude");
    assert_eq!(cli_account_name(CliAgentId::Copilot), "GitHub");
    assert_eq!(cli_plan_name(CliAgentId::Copilot), "GitHub Copilot");
}

#[gpui::test]
fn one_sign_in_request_installs_then_signs_in_then_clears(cx: &mut gpui::TestAppContext) {
    let installed_needs_auth = serde_json::json!({
        "id": "codex",
        "name": "Codex",
        "tier": 1,
        "installed": true,
        "installable": true,
        "binary_path": "/home/node/.local/bin/codex",
        "installed_version": "0.174.0",
        "wanted_version": "0.174.0",
        "auth_state": "needs_auth",
        "auth_methods": ["device_code", "loopback"],
        "models": []
    });
    let transport = ScriptedTransport::new(vec![
        // 1. POST .../agents/codex/install
        Ok(installed_needs_auth.clone()),
        // 2. Refresh after install: discover (not signed in, so no inspect)
        Ok(serde_json::json!({ "agents": [installed_needs_auth] })),
        // 3. The intent moves on by itself: POST .../auth/start (device code)
        Ok(serde_json::json!({
            "session_id": "sess-chain",
            "agent_id": "codex",
            "mode": "device_code",
            "auth_url": "https://github.com/login/device",
            "user_code": "KQ7M-4XR2P",
            "callback_port": null,
            "expires_at": "2099-01-01T00:00:00Z"
        })),
        // 4. GET .../auth/status -> logged_in
        Ok(serde_json::json!({
            "status": "logged_in",
            "agent_id": "codex",
            "mode": "device_code",
            "auth_state": "logged_in"
        })),
        // 5. Refresh after sign-in: discover + inspect
        Ok(serde_json::json!({
            "agents": [{
                "id": "codex", "name": "Codex", "tier": 1,
                "installed": true, "installable": true,
                "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"],
                "models": []
            }]
        })),
        Ok(serde_json::json!({
            "id": "codex", "name": "Codex", "tier": 1,
            "installed": true, "installable": true,
            "auth_state": "logged_in",
            "auth_methods": ["device_code", "loopback"],
            "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium"], "is_default": true }]
        })),
    ]);
    let opened = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let opened_clone = opened.clone();
    let store = cx.new(|_| PersonalAgentStore::default());
    let mut uninstalled = sample_codex(false);
    uninstalled.installed = false;
    uninstalled.installable = true;
    uninstalled.auth_state = "not_installed".into();
    uninstalled.models.clear();
    store.update(cx, |s, cx| {
        let t: Arc<dyn crate::workspace::cloud::services::Transport> = transport.clone();
        s.set_client_factory(Some(Arc::new(move || Some(Client::new(t.clone())))));
        s.set_browser_opener(Some(Arc::new(move |url| {
            opened_clone.lock().unwrap().push(url.to_owned());
            Ok(())
        })));
        s.seed_for_test("proj-chain", sample_running_wb(), vec![uninstalled], cx);
        s.request_sign_in("proj-chain", CliAgentId::Codex, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        opened.lock().unwrap().as_slice(),
        ["https://github.com/login/device"]
    );
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("KQ7M-4XR2P".to_owned())
    );
    let paths = transport.paths.lock().unwrap().clone();
    assert!(
        paths
            .iter()
            .any(|(_, p)| p.ends_with("/agents/codex/install")),
        "{paths:?}"
    );
    store.read_with(cx, |s, _| {
        let project = s.project("proj-chain").unwrap();
        assert_eq!(project.sign_in_requested, None);
        assert!(project.auth_in_flight.is_none());
        assert_eq!(
            cloud_cli_readiness(project, CliAgentId::Codex),
            CloudCliReadiness::Ready
        );
    });
}

#[gpui::test]
fn a_failed_step_drops_the_sign_in_intent_and_offers_retry(cx: &mut gpui::TestAppContext) {
    let transport = ScriptedTransport::new(vec![Err(ServiceError::Status(500))]);
    let store = cx.new(|_| PersonalAgentStore::default());
    let mut uninstalled = sample_codex(false);
    uninstalled.installed = false;
    uninstalled.installable = true;
    uninstalled.auth_state = "not_installed".into();
    store.update(cx, |s, cx| {
        let t: Arc<dyn crate::workspace::cloud::services::Transport> = transport.clone();
        s.set_client_factory(Some(Arc::new(move || Some(Client::new(t.clone())))));
        s.seed_for_test("proj-fail", sample_running_wb(), vec![uninstalled], cx);
        s.select_agent("proj-fail", Some(CliAgentId::Codex), cx);
        s.request_sign_in("proj-fail", CliAgentId::Codex, cx);
    });
    cx.run_until_parked();
    store.read_with(cx, |s, _| {
        let project = s.project("proj-fail").unwrap();
        assert_eq!(project.sign_in_requested, None);
        assert!(matches!(
            cloud_cli_readiness(project, CliAgentId::Codex),
            CloudCliReadiness::Failed { .. }
        ));
        let row = cloud_status_row_model(s, "proj-fail", "Trash can", false).unwrap();
        assert_eq!(row.tone, StatusTone::Failed);
        assert_eq!(row.actions, vec![StatusAction::Retry]);
    });
}

#[gpui::test]
fn selecting_uninstalled_cli_installs_on_its_own_and_waits_for_sign_in(
    cx: &mut gpui::TestAppContext,
) {
    let transport = ScriptedTransport::new(vec![
        Ok(serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "binary_path": "/home/node/.local/bin/codex",
            "version": "codex-cli 0.174.0",
            "installed_version": "0.174.0",
            "wanted_version": "0.174.0",
            "needs_update": false,
            "auth_state": "needs_auth",
            "auth_methods": ["device_code", "loopback"],
            "models": []
        })),
        Ok(serde_json::json!({
            "agents": [{
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "binary_path": "/home/node/.local/bin/codex",
                "version": "codex-cli 0.174.0",
                "installed_version": "0.174.0",
                "wanted_version": "0.174.0",
                "needs_update": false,
                "auth_state": "needs_auth",
                "auth_methods": ["device_code", "loopback"]
            }]
        })),
    ]);
    let store = cx.new(|_| PersonalAgentStore::default());
    let uninstalled_codex = DiscoveredCloudCliAgent {
        id: "codex".into(),
        name: "Codex".into(),
        tier: 1,
        installed: false,
        installable: true,
        binary_path: None,
        version: None,
        installed_version: None,
        wanted_version: Some("0.174.0".into()),
        needs_update: false,
        auth_state: "not_installed".into(),
        auth_methods: vec!["device_code".into(), "loopback".into()],
        account: None,
        models: Vec::new(),
        modes: vec!["agent".into()],
    };
    store.update(cx, |s, cx| {
        let t: Arc<dyn crate::workspace::cloud::services::Transport> = transport.clone();
        s.set_client_factory(Some(Arc::new(move || Some(Client::new(t.clone())))));
        s.seed_for_test(
            "proj-auto",
            sample_running_wb(),
            vec![uninstalled_codex],
            cx,
        );
        s.select_agent("proj-auto", Some(CliAgentId::Codex), cx);
    });
    cx.run_until_parked();

    store.read_with(cx, |s, _| {
        let project = s.project("proj-auto").unwrap();
        // Choosing the CLI installed it on its own; only the sign-in is left,
        // and nothing opened a sign-in page without a click.
        assert_eq!(
            cloud_cli_readiness(project, CliAgentId::Codex),
            CloudCliReadiness::NeedsSignIn { expired: false }
        );
        assert!(project.auth_in_flight.is_none());
        assert_eq!(project.sign_in_requested, None);
    });
}
