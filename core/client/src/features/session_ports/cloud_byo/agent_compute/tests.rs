//! The CLI lifecycle without any UI: scripted Cloud answers in, the states
//! and error words desktop and the phones show out. [`drive`] runs every job
//! inline, the way a host would run them on its threads.

use super::super::cli::{cloud_byo_agent_from_installation_id, default_cloud_byo_agents};
use super::super::turn::ByoTurn;
use super::errors::{
    format_api_error, format_wake_error, is_not_running_conflict, is_transient_open_error,
    should_fallback_to_legacy_http,
};
use super::*;
use po_providers::remote_byo::RemoteByoUpdate;
use crate::features::chat_session::domain::session_controls::AgentSessionControlId;
use crate::localization::{Arg, t, tf};
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, Client, CloudCliAuthMethod, CloudCliModel, DiscoveredCloudCliAgent,
    PersonalAgentRunRequest, PersonalAgentWorkbench, ReasoningEffort,
};
use crate::workspace::cloud::services::Error as ServiceError;
use std::sync::{Arc, Mutex};

/// Runs `step`'s jobs and every job they lead to, in order, on this thread;
/// returns what went on the clipboard.
fn drive(agents: &mut PersonalAgents, access: &Access, step: Step) -> Vec<String> {
    let mut copied: Vec<String> = step.copy.into_iter().collect();
    let mut jobs: std::collections::VecDeque<Job> = step.jobs.into();
    while let Some(job) = jobs.pop_front() {
        let next = agents.finish(job.run(), Some(access.clone()));
        copied.extend(next.copy);
        jobs.extend(next.jobs);
    }
    copied
}

fn scripted(
    responses: Vec<Result<serde_json::Value, ServiceError>>,
) -> (Arc<ScriptedTransport>, Access) {
    let transport = ScriptedTransport::new(responses);
    let access = Access {
        client: Client::new(transport.clone()),
        broker_and_binding: None,
    };
    (transport, access)
}

fn agents_opening_into(opened: Arc<Mutex<Vec<String>>>) -> PersonalAgents {
    PersonalAgents::new(
        Pace::FAST,
        Arc::new(move |url: &str| {
            opened.lock().unwrap().push(url.to_owned());
            Ok(())
        }),
    )
}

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
        host_device_id: None,
    }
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
    let err =
        open_and_wait_until_running_detailed(&client, "proj-1", Pace::FAST, |_| {}).unwrap_err();
    assert_eq!(
        format_wake_error(err),
        t("cloud.agentCompute.error.startFailed")
    );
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
    let ticket = issue_exec_ticket_with_wake(&client, "proj-wake", true, Pace::FAST).unwrap();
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
    let wb = open_and_wait_until_running(&client, "proj-503", Pace::FAST).unwrap();
    assert!(wb.is_running());
    let agents = discover_and_inspect_all(None, &client, "proj-503", Pace::FAST).unwrap();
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

#[test]
fn the_cli_catalog_names_every_cloud_cli_without_the_app_registering_it() {
    let clis = default_cloud_byo_agents();
    for cli in [CliAgentId::Codex, CliAgentId::Claude, CliAgentId::Copilot] {
        assert!(clis.contains(&cli), "{clis:?}");
    }
    assert_eq!(
        super::super::cli::cli_label(CliAgentId::Claude),
        "Claude Code"
    );
    assert_eq!(
        cloud_byo_agent_from_installation_id("cloud-byo-codex"),
        Some(CliAgentId::Codex)
    );
}

#[test]
fn starting_computer_reads_as_one_preparing_line_with_no_vm_jargon() {
    let mut agents = PersonalAgents::new(Pace::FAST, Arc::new(|_: &str| Ok(())));
    let entry = agents.projects.entry("proj-waking".into()).or_default();
    entry.vm_state = PersonalVmState::Waking;
    entry.selected_agent = Some(CliAgentId::Codex);
    *entry.wake_phase.lock().unwrap() = Some("allocating".into());

    let row = cloud_status_row_model(&agents, "proj-waking", "Trash can", false).unwrap();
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
    let row = cloud_status_row_model(&agents, "proj-waking", "Trash can", true).unwrap();
    assert_eq!(
        row.hint.as_deref(),
        Some(t("cloud.agentCompute.status.thenSend"))
    );
    // After "Sign in" the same line promises the sign-in page instead.
    agents
        .projects
        .get_mut("proj-waking")
        .unwrap()
        .sign_in_requested = Some(CliAgentId::Codex);
    let row = cloud_status_row_model(&agents, "proj-waking", "Trash can", true).unwrap();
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

/// The phone's path: one "Sign in" installs Codex, starts its device-code
/// sign-in (code on the clipboard, page opened), polls it to signed in and
/// lists the models — with no UI framework, jobs run in order.
#[test]
fn one_sign_in_request_installs_signs_in_and_lists_models_without_a_ui() {
    let installed_needs_auth = serde_json::json!({
        "id": "codex", "name": "Codex", "tier": 1,
        "installed": true, "installable": true,
        "binary_path": "/home/node/.local/bin/codex",
        "installed_version": "0.174.0", "wanted_version": "0.174.0",
        "auth_state": "needs_auth",
        "auth_methods": ["device_code", "loopback"],
        "models": []
    });
    let (transport, access) = scripted(vec![
        Ok(installed_needs_auth.clone()),
        Ok(serde_json::json!({ "agents": [installed_needs_auth] })),
        Ok(serde_json::json!({
            "session_id": "sess-chain", "agent_id": "codex", "mode": "device_code",
            "auth_url": "https://github.com/login/device", "user_code": "KQ7M-4XR2P",
            "callback_port": null, "expires_at": "2099-01-01T00:00:00Z"
        })),
        Ok(serde_json::json!({
            "status": "logged_in", "agent_id": "codex", "mode": "device_code",
            "auth_state": "logged_in"
        })),
        Ok(serde_json::json!({
            "agents": [{
                "id": "codex", "name": "Codex", "tier": 1,
                "installed": true, "installable": true, "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"], "models": []
            }]
        })),
        Ok(serde_json::json!({
            "id": "codex", "name": "Codex", "tier": 1,
            "installed": true, "installable": true, "auth_state": "logged_in",
            "auth_methods": ["device_code", "loopback"],
            "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium"], "is_default": true }]
        })),
    ]);
    let opened = Arc::new(Mutex::new(Vec::new()));
    let mut agents = agents_opening_into(opened.clone());
    let mut uninstalled = sample_codex(false);
    uninstalled.installed = false;
    uninstalled.installable = true;
    uninstalled.auth_state = "not_installed".into();
    uninstalled.models.clear();
    agents.seed_running("proj-chain", sample_running_wb(), vec![uninstalled]);

    let step = agents.request_sign_in("proj-chain", CliAgentId::Codex, Some(access.clone()));
    assert_eq!(
        cloud_cli_readiness(agents.project("proj-chain").unwrap(), CliAgentId::Codex),
        CloudCliReadiness::Preparing
    );
    let copied = drive(&mut agents, &access, step);

    assert_eq!(copied, ["KQ7M-4XR2P"]);
    assert_eq!(
        opened.lock().unwrap().as_slice(),
        ["https://github.com/login/device"]
    );
    assert!(
        transport
            .paths
            .lock()
            .unwrap()
            .iter()
            .any(|(_, p)| p.ends_with("/agents/codex/install"))
    );
    let project = agents.project("proj-chain").unwrap();
    assert_eq!(project.sign_in_requested, None);
    assert!(project.auth_in_flight.is_none());
    assert_eq!(
        cloud_cli_readiness(project, CliAgentId::Codex),
        CloudCliReadiness::Ready
    );
    assert_eq!(
        agents.active_selection("proj-chain"),
        None,
        "signing in does not choose the CLI for the person"
    );
    let step = agents.select_agent("proj-chain", Some(CliAgentId::Codex), Some(access.clone()));
    assert!(
        step.jobs.is_empty(),
        "a signed-in CLI on a running computer needs nothing"
    );
    let selection = agents.active_selection("proj-chain").unwrap();
    assert_eq!(selection.model.as_deref(), Some("gpt-5.4"));
}

#[test]
fn a_failed_step_drops_the_sign_in_intent_and_offers_retry() {
    let (_transport, access) = scripted(vec![Err(ServiceError::Status(500))]);
    let mut agents = PersonalAgents::new(Pace::FAST, Arc::new(|_: &str| Ok(())));
    let mut uninstalled = sample_codex(false);
    uninstalled.installed = false;
    uninstalled.installable = true;
    uninstalled.auth_state = "not_installed".into();
    agents.seed_running("proj-fail", sample_running_wb(), vec![uninstalled]);
    let step = agents.select_agent("proj-fail", Some(CliAgentId::Codex), Some(access.clone()));
    let step =
        step.and(agents.request_sign_in("proj-fail", CliAgentId::Codex, Some(access.clone())));
    drive(&mut agents, &access, step);

    let project = agents.project("proj-fail").unwrap();
    assert_eq!(project.sign_in_requested, None);
    assert!(matches!(
        cloud_cli_readiness(project, CliAgentId::Codex),
        CloudCliReadiness::Failed { .. }
    ));
    let row = cloud_status_row_model(&agents, "proj-fail", "Trash can", false).unwrap();
    assert_eq!(row.tone, StatusTone::Failed);
    assert_eq!(row.actions, vec![StatusAction::Retry]);
}

#[test]
fn without_cloud_access_nothing_starts_and_nothing_changes() {
    let mut agents = PersonalAgents::new(Pace::FAST, Arc::new(|_: &str| Ok(())));
    assert!(agents.probe_status("proj-x", None).jobs.is_empty());
    assert!(agents.ensure_ready("proj-x", None).jobs.is_empty());
    assert!(
        agents
            .install_cli("proj-x", CliAgentId::Codex, None)
            .jobs
            .is_empty()
    );
    assert!(agents.project("proj-x").is_none());
}
