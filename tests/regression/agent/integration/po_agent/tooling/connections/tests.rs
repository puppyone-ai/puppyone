//! `tests/integration/agent/runtimes/discovery/electron.agent-local-inventory.test.mjs`
//! (the executable-candidate and process-budget cases live with
//! `platform/local_agent_installation`) and
//! `tests/unit/agent/runtimes/discovery/localAgentConnectionPolicy.test.mjs`.
use super::local_agent_connection_policy::derive_local_connection;
use super::local_agent_inventory::{
    LocalAgentInventoryOptions, ResolveCandidate, create_local_agent_inventory,
};
use super::probes::bounded_probe_command::create_probe_environment;
use super::tools::local_agent_tool_registry::{
    LocalAgentToolDescriptor, LocalToolProbe,
};
use crate::agent::application::tests_support::run_local;
use crate::agent::domain::agent_error::AgentError;
use crate::agent::tooling::discovery::command_environment::{EnvMap, EnvironmentSnapshot};
use crate::agent::tooling::discovery::executable_discovery_port::ReadEnvironment;
use crate::agent::tooling::installation::executable_resolver::ResolvedCandidate;
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::cell::Cell;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

fn fixed_candidate(executable_path: &str, invoked_as: &str) -> ResolvedCandidate {
    ResolvedCandidate {
        executable_path: executable_path.into(),
        canonical_identity: executable_path.into(),
        invoked_as: invoked_as.into(),
        source: "user-installation".into(),
        ..Default::default()
    }
}

fn provided_environment() -> ReadEnvironment {
    Rc::new(|env, _homedir, _platform, _signal| {
        Box::pin(async move {
            Ok(EnvironmentSnapshot {
                environment: env,
                complete: true,
                source: "provided".into(),
                reason_code: None,
            })
        })
    })
}

fn ready_codex() -> Value {
    json!({
        "id": "codex",
        "displayName": "Codex",
        "installation": "detected",
        "version": "0.144.1",
        "authentication": "signed-in",
        "protocolCompatible": true,
        "hasModels": true,
        "source": "user-installation",
    })
}

fn probe_returning(result: Value) -> LocalToolProbe {
    Rc::new(move |_request| {
        let result = result.clone();
        Box::pin(async move { Ok(result) })
    })
}

fn resolve_fixed(path: &'static str) -> ResolveCandidate {
    Rc::new(move |tool, _context| {
        let candidate = fixed_candidate(
            if path.is_empty() {
                format!("/tools/{}", tool.id)
            } else {
                path.to_string()
            }
            .as_str(),
            &tool.executable_names[0],
        );
        Box::pin(async move { Ok(Some(candidate)) })
    })
}

fn codex_descriptor(probe: LocalToolProbe) -> LocalAgentToolDescriptor {
    LocalAgentToolDescriptor {
        id: "codex".into(),
        installation_id: None,
        display_name: "Codex".into(),
        executable_names: Some(vec!["codex".into()]),
        probe: Some(probe),
        unavailable_message: "Codex unavailable.".into(),
    }
}

#[test]
fn passive_connection_reads_never_invoke_a_cli_on_cold_or_expired_caches() {
    run_local(async {
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let now = Rc::new(Cell::new(1000));
        let time = now.clone();
        let inventory = create_local_agent_inventory(LocalAgentInventoryOptions {
            resolve_candidate: Some(resolve_fixed("/tools/codex")),
            tool_descriptors: Some(vec![codex_descriptor(Rc::new(move |_| {
                count.set(count.get() + 1);
                Box::pin(async { Ok(ready_codex()) })
            }))]),
            now: Some(Rc::new(move || time.get())),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(inventory.snapshot()["connections"], json!([]));
        assert_eq!(calls.get(), 0);
        let scanned = inventory.discover(true, None).await.unwrap();
        assert_eq!(inventory.snapshot(), scanned);
        now.set(31 * 24 * 60 * 60 * 1000);
        assert_eq!(inventory.snapshot()["connections"], json!([]));
        assert_eq!(calls.get(), 1);
    });
}

#[test]
fn uses_a_minimal_probe_environment_and_never_forwards_credential_shaped_variables() {
    let environment = create_probe_environment(&EnvMap::from([
        ("HOME".into(), "/Users/example".into()),
        ("PATH".into(), "/usr/bin".into()),
        ("TMPDIR".into(), "/tmp".into()),
        ("LANG".into(), "en_US.UTF-8".into()),
        ("OPENAI_API_KEY".into(), "secret".into()),
        ("CURSOR_API_KEY".into(), "secret".into()),
        ("AWS_SECRET_ACCESS_KEY".into(), "secret".into()),
    ]));
    for (key, value) in [
        ("HOME", "/Users/example"),
        ("PATH", "/usr/bin"),
        ("TMPDIR", "/tmp"),
        ("LANG", "en_US.UTF-8"),
        ("TERM", "dumb"),
        ("PUPPYONE_AGENT_PROBE", "1"),
    ] {
        assert_eq!(environment[key], value);
    }
    assert!(!environment.values().any(|value| value.contains("secret")));
    assert!(!environment.contains_key("OPENAI_API_KEY"));
    assert!(!environment.contains_key("CURSOR_API_KEY"));
}

#[test]
fn derives_native_selectability_from_protocol_auth_model_and_workspace_gates() {
    let detected = ready_codex();
    let ready = derive_local_connection(Some(&detected), None);
    assert_eq!(ready["integration"], "ready");
    assert_eq!(ready["selectable"], true);
    let denied =
        derive_local_connection(Some(&detected), Some(&json!({ "workspaceAllowed": false })));
    assert_eq!(denied["integration"], "setup-required");
    assert_eq!(denied["selectable"], false);
}

#[test]
fn lets_explicit_refresh_supersede_an_in_flight_scan_without_caching_aborted_failures() {
    run_local(async {
        let calls = Rc::new(Cell::new(0));
        let probe: LocalToolProbe = {
            let calls = calls.clone();
            Rc::new(move |request| {
                calls.set(calls.get() + 1);
                let first = calls.get() == 1;
                Box::pin(async move {
                    if first {
                        request.signal.cancelled().await;
                        return Err(AgentError::new("cancelled").with_name("AbortError"));
                    }
                    Ok(ready_codex())
                })
            })
        };
        let inventory = create_local_agent_inventory(LocalAgentInventoryOptions {
            read_environment: Some(provided_environment()),
            tool_descriptors: Some(vec![codex_descriptor(probe)]),
            resolve_candidate: Some(resolve_fixed("/tools/codex")),
            ..Default::default()
        })
        .unwrap();
        let first = inventory.discover(false, None);
        wait_until(|| calls.get() == 1).await;
        assert_eq!(calls.get(), 1);
        let refreshed = inventory.discover(true, None);
        let error = first.await.unwrap_err();
        assert_eq!(error.name.as_deref(), Some("AbortError"));
        let snapshot = refreshed.await.unwrap();
        assert_eq!(snapshot["connections"][0]["id"], "codex");
        assert_eq!(snapshot["connections"][0]["selectable"], true);
        assert_eq!(calls.get(), 2);
        inventory.dispose();
    });
}

#[test]
fn reuses_a_sanitized_persisted_inventory_snapshot_across_application_restarts() {
    run_local(async {
        let directory = tempfile::tempdir().unwrap();
        let cache_file_path = directory.path().join("agent-runtime-inventory.json");
        let first_calls = Rc::new(Cell::new(0));
        let first_probe: LocalToolProbe = {
            let calls = first_calls.clone();
            Rc::new(move |_request| {
                calls.set(calls.get() + 1);
                Box::pin(async { Ok(ready_codex()) })
            })
        };
        let first = create_local_agent_inventory(LocalAgentInventoryOptions {
            read_environment: Some(provided_environment()),
            now: Some(Rc::new(|| 1_000)),
            cache_file_path: Some(cache_file_path.clone()),
            tool_descriptors: Some(vec![codex_descriptor(first_probe)]),
            resolve_candidate: Some(resolve_fixed("/tools/codex")),
            ..Default::default()
        })
        .unwrap();
        let scanned = first.discover(false, None).await.unwrap();
        assert_eq!(first_calls.get(), 1);
        let persisted = std::fs::read_to_string(&cache_file_path).unwrap();
        assert!(
            !regex::Regex::new(r"(?i)/tools/codex|executablePath|environment|credential")
                .unwrap()
                .is_match(&persisted)
        );
        assert_eq!(
            std::fs::metadata(&cache_file_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        first.dispose();

        let restarted_calls = Rc::new(Cell::new(0));
        let restarted_probe: LocalToolProbe = {
            let calls = restarted_calls.clone();
            Rc::new(move |_request| {
                calls.set(calls.get() + 1);
                Box::pin(async { Err(AgentError::new("must not rescan")) })
            })
        };
        let restarted = create_local_agent_inventory(LocalAgentInventoryOptions {
            read_environment: Some(provided_environment()),
            now: Some(Rc::new(|| 2_000)),
            cache_file_path: Some(cache_file_path.clone()),
            tool_descriptors: Some(vec![codex_descriptor(restarted_probe)]),
            resolve_candidate: Some(resolve_fixed("/changed/codex")),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(restarted.discover(false, None).await.unwrap(), scanned);
        assert_eq!(restarted_calls.get(), 0);
        restarted.discover(true, None).await.unwrap();
        assert_eq!(restarted_calls.get(), 1);
        restarted.dispose();
    });
}

#[test]
fn adds_a_new_inventory_tool_through_one_validated_descriptor_without_changing_inventory_orchestration()
 {
    run_local(async {
        let inventory = create_local_agent_inventory(LocalAgentInventoryOptions {
            read_environment: Some(provided_environment()),
            tool_descriptors: Some(vec![LocalAgentToolDescriptor {
                id: "claude-code".into(),
                installation_id: None,
                display_name: "Claude Code".into(),
                executable_names: Some(vec!["claude".into()]),
                probe: Some(probe_returning(json!({
                    "id": "claude-code",
                    "displayName": "Claude Code",
                    "installation": "detected",
                    "version": "2.1.0",
                    "authentication": "signed-in",
                    "protocolCompatible": true,
                    "hasModels": true,
                    "source": "user-installation",
                }))),
                unavailable_message: "Claude Code native SDK is unavailable.".into(),
            }]),
            resolve_candidate: Some(resolve_fixed("/tools/claude")),
            ..Default::default()
        })
        .unwrap();
        let snapshot = inventory.discover(true, None).await.unwrap();
        let connections = snapshot["connections"].as_array().unwrap();
        assert_eq!(connections.len(), 1);
        assert_eq!(connections[0]["id"], "claude-code");
        assert_eq!(connections[0]["displayName"], "Claude Code");
        assert_eq!(connections[0]["integration"], "ready");
        assert_eq!(connections[0]["selectable"], true);
        assert!(
            connections[0]["statusMessage"]
                .as_str()
                .unwrap()
                .contains("ready for native Agent sessions")
        );
        inventory.dispose();
    });
}

// ---------------------------------------------------------------------------
// Local connection characterization (the product's snapshots, regenerated
// from `local-agent-connection-policy.mjs`).

#[test]
fn preserves_the_local_connection_characterization() {
    let cases: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../../../../fixtures/agent/connections/local-connection-policy.json"
    ))
    .unwrap();
    assert_eq!(cases.len(), 26);
    for case in cases {
        let probe = Some(&case["probe"]).filter(|p| !p.is_null());
        let gates = Some(&case["gates"]).filter(|g| !g.is_null());
        assert_eq!(
            derive_local_connection(probe, gates),
            case["expected"],
            "{}",
            case["name"]
        );
    }
}

#[test]
fn does_not_read_admission_gates_before_the_probe_is_ready() {
    let probe = crate::agent::contract::js::with(&ready_codex(), "installation", "not-found");
    assert_eq!(
        derive_local_connection(Some(&probe), Some(&Value::Null))["integration"],
        "inventory-only"
    );
}

#[test]
fn does_not_read_the_workspace_gate_after_backend_denial() {
    let gates = json!({ "backendRegistered": false });
    assert_eq!(
        derive_local_connection(Some(&ready_codex()), Some(&gates))["integration"],
        "setup-required"
    );
}

async fn wait_until(ready: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !ready() {
        assert!(
            std::time::Instant::now() < deadline,
            "inventory operation was not dispatched"
        );
        tokio::task::yield_now().await;
    }
}
