#![allow(dead_code, unused_imports)]
//! `tests/integration/agent/runtimes/discovery/electron.agent-local-inventory.test.mjs`
//! (the executable-candidate and process-budget cases live with
//! `platform/local_agent_installation`) and
//! `tests/unit/agent/runtimes/discovery/localAgentConnectionPolicy.test.mjs`.
use crate::agent::tooling::connections::local_agent_connection_policy::derive_local_connection;
use crate::agent::tooling::connections::local_agent_inventory::{
    LocalAgentInventoryOptions, ResolveCandidate, create_local_agent_inventory,
};
use crate::agent::tooling::connections::probes::bounded_probe_command::{create_probe_environment, run_bounded_probe_command};
use crate::agent::tooling::connections::probes::versioned_local_agent_probe::{
    parse_versioned_local_agent_version, probe_versioned_local_agent,
};
use crate::agent::tooling::connections::tools::local_agent_tool_registry::{
    LocalAgentToolDescriptor, LocalToolProbe, local_agent_tool_registry_defaults,
};
use crate::agent::application::tests_support::{
    installed_shell_fixture, run_local, run_paused_local,
};
use crate::agent::domain::agent_error::AgentError;
use crate::agent::runtime::tasks::Canceller;
use crate::agent::runtimes::claude::claude_tool::claude_local_tool;
use crate::agent::runtimes::codex::codex_local_probe::{
    CodexProbeOptions, InspectProtocol, InspectRequest, inspect_codex_protocol,
    parse_codex_local_version, probe_codex_local,
};
use crate::agent::runtimes::cursor::cursor_local_probe::{
    parse_cursor_authentication, parse_cursor_local_version, probe_cursor_local,
};
use crate::agent::runtimes::opencode_native::opencode_tool::opencode_local_tool;
use crate::agent::tooling::discovery::command_environment::{EnvMap, EnvironmentSnapshot};
use crate::agent::tooling::discovery::executable_discovery_port::ReadEnvironment;
use crate::agent::tooling::installation::executable_resolver::{
    ObservationRequest, ResolvedCandidate, resolve_first_executable,
};
use crate::agent::transports::bounded_process_probe::{ProbeResult, ProbeRunner};
use crate::agent::transports::rpc_connection::ConnectionFactory;
use crate::agent::transports::rpc_connection::fake::FakeConnection;
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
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

fn executable(path: &Path, contents: &str) {
    installed_shell_fixture(path, contents);
}

fn runner(answer: impl Fn(&[String]) -> ProbeResult + 'static) -> ProbeRunner {
    Rc::new(move |_file, args, _options| {
        let result = answer(&args);
        Box::pin(async move { Ok(result) })
    })
}

fn output(code: i32, stdout: &str, stderr: &str) -> ProbeResult {
    ProbeResult {
        stdout: stdout.into(),
        stderr: stderr.into(),
        code: Some(code),
        signal: None,
    }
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
fn normalizes_codex_and_cursor_versions_plus_negative_first_cursor_authentication() {
    crate::install();
    assert_eq!(
        parse_codex_local_version("codex-cli 0.144.1").as_deref(),
        Some("0.144.1")
    );
    assert_eq!(
        parse_cursor_local_version("2026.07.09-a3815c0").as_deref(),
        Some("2026.07.09-a3815c0")
    );
    assert_eq!(
        parse_cursor_authentication("Not authenticated. Run cursor-agent login."),
        "signed-out"
    );
    assert_eq!(
        parse_cursor_authentication("Not authenticated: credentials expired."),
        "expired"
    );
    assert_eq!(
        parse_cursor_authentication("Authenticated as local@example.test"),
        "signed-in"
    );
    assert_eq!(
        parse_cursor_authentication("ERROR: SecItemCopyMatching failed -50"),
        "error"
    );
    assert_eq!(
        parse_cursor_authentication("new additive status format"),
        "unknown"
    );
}

#[test]
fn finds_the_active_nvm_claude_through_path_and_opencode_through_its_product_fallback() {
    crate::install();
    run_local(async {
        let home = tempfile::tempdir().unwrap();
        let claude = home.path().join(".nvm/versions/node/v22.17.0/bin/claude");
        let opencode = home.path().join(".opencode/bin/opencode");
        executable(&claude, "#!/bin/sh\necho '2.1.159 (Claude Code)'\n");
        executable(&opencode, "#!/bin/sh\necho 'opencode 1.2.3'\n");
        let inventory = create_local_agent_inventory(LocalAgentInventoryOptions {
            read_environment: Some(provided_environment()),
            env: Some(EnvMap::from([(
                "PATH".into(),
                claude.parent().unwrap().to_string_lossy().into_owned(),
            )])),
            homedir: Some(home.path().to_path_buf()),
            tool_descriptors: Some(vec![claude_local_tool(), opencode_local_tool()]),
            ..Default::default()
        })
        .unwrap();
        let snapshot = inventory.discover(true, None).await.unwrap();
        let connections = snapshot["connections"].as_array().unwrap();
        assert_eq!(connections.len(), 2);
        assert_eq!(connections[0]["id"], "claude");
        assert_eq!(connections[0]["installation"], "detected", "{snapshot:#}");
        assert_eq!(connections[0]["version"], "2.1.159");
        assert_eq!(connections[1]["id"], "opencode");
        assert_eq!(connections[1]["installation"], "detected", "{snapshot:#}");
        assert_eq!(connections[1]["version"], "1.2.3");
        inventory.dispose();
    });
}

fn signed_in_protocol() -> InspectProtocol {
    Rc::new(|_request| {
        Box::pin(async {
            Ok(
                json!({ "authentication": "signed-in", "protocolCompatible": true, "hasModels": true }),
            )
        })
    })
}

fn cursor_status(version: ProbeResult, status: ProbeResult) -> ProbeRunner {
    let (version, status) = (Rc::new(version), Rc::new(status));
    runner(move |args| {
        if args.first().map(String::as_str) == Some("--version") {
            (*version).clone()
        } else {
            (*status).clone()
        }
    })
}

#[test]
fn probes_codex_protocol_account_and_cursor_status_without_exposing_raw_output() {
    crate::install();
    run_local(async {
        let codex = probe_codex_local(CodexProbeOptions {
            candidate: Some(fixed_candidate("/tools/codex", "codex")),
            run_command: Some(runner(|_| output(0, "codex-cli 0.144.1", ""))),
            inspect_protocol: Some(signed_in_protocol()),
            ..Default::default()
        })
        .await;
        assert_eq!(codex["installation"], "detected");
        assert_eq!(codex["version"], "0.144.1");
        assert_eq!(codex["authentication"], "signed-in");
        assert_eq!(codex["protocolCompatible"], true);
        assert_eq!(codex["hasModels"], true);

        let cursor = probe_cursor_local(
            Some(&fixed_candidate("/tools/cursor-agent", "cursor-agent")),
            Some(cursor_status(
                output(0, "2026.07.09-a3815c0", ""),
                output(0, "Authenticated as private@example.test", ""),
            )),
            &EnvMap::new(),
            None,
        )
        .await;
        assert_eq!(cursor["installation"], "detected");
        assert_eq!(cursor["version"], "2026.07.09-a3815c0");
        assert_eq!(cursor["authentication"], "signed-in");
        assert!(!cursor.to_string().contains("private@example.test"));
    });
}

#[test]
fn retains_a_cursor_status_crash_as_probe_evidence_instead_of_treating_it_as_sign_out() {
    crate::install();
    run_local(async {
        let cursor = probe_cursor_local(
            Some(&fixed_candidate("/tools/cursor-agent", "cursor-agent")),
            Some(cursor_status(
                output(0, "2026.07.09-a3815c0", ""),
                output(139, "", "ERROR: SecItemCopyMatching failed -50"),
            )),
            &EnvMap::new(),
            None,
        )
        .await;
        assert_eq!(cursor["installation"], "detected");
        assert_eq!(cursor["authentication"], "error");
        assert_eq!(cursor["authenticationFailure"], "crashed");
        assert_eq!(cursor["authenticationExitCode"], 139);
        let diagnostic =
            regex::Regex::new(r"(?i)exit code 139.*SecItemCopyMatching failed -50").unwrap();
        assert!(diagnostic.is_match(cursor["authenticationDiagnostic"].as_str().unwrap()));
        let connection = derive_local_connection(Some(&cursor), None);
        assert_eq!(connection["authentication"], "error");
        assert_eq!(connection["integration"], "blocked");
        assert_eq!(connection["selectable"], false);
    });
}

#[test]
fn still_kills_an_unresponsive_cursor_status_process_and_blocks_selection() {
    crate::install();
    run_paused_local(async {
        let hanging: ProbeRunner = Rc::new(|file, args, options| {
            Box::pin(async move {
                if args.first().map(String::as_str) == Some("--version") {
                    return Ok(output(0, "2026.10.01-e373342", ""));
                }
                let _ = file;
                assert_eq!(options.timeout_ms, 10_000);
                let started = tokio::time::Instant::now();
                let result = run_bounded_probe_command("/bin/sleep", &["60".into()], options).await;
                assert!(started.elapsed() >= std::time::Duration::from_secs(10));
                result
            })
        });
        let cursor = probe_cursor_local(
            Some(&fixed_candidate("/tools/cursor-agent", "cursor-agent")),
            Some(hanging),
            &std::env::vars().collect(),
            None,
        )
        .await;
        assert_eq!(cursor["installation"], "detected");
        assert_eq!(cursor["authentication"], "error");
        assert_eq!(cursor["authenticationFailure"], "timed-out");
        assert_eq!(
            cursor["authenticationDiagnostic"],
            "Cursor status probe timed out."
        );
        assert_eq!(
            derive_local_connection(Some(&cursor), None)["selectable"],
            false
        );
    });
}

#[test]
fn disposes_an_in_flight_codex_protocol_probe_when_application_inventory_is_cancelled() {
    crate::install();
    run_local(async {
        let controller = Canceller::new();
        let connection = FakeConnection::new();
        {
            let target = Rc::downgrade(&connection);
            connection.answer("initialize", move |_| {
                let target = target.clone();
                Box::pin(async move {
                    // The product's connection rejects pending requests on dispose.
                    loop {
                        if target.upgrade().is_none_or(|c| c.closed.get()) {
                            return Err(AgentError::new("connection closed"));
                        }
                        tokio::task::yield_now().await;
                    }
                })
            });
        }
        let factory: ConnectionFactory = connection.factory();
        let pending = {
            let request = InspectRequest {
                candidate: fixed_candidate("/tools/codex", "codex"),
                app_version: "0.1.2".into(),
                workspace_root: Some("/workspace".into()),
                env: EnvMap::new(),
                signal: Some(controller.signal()),
                connection_factory: Some(factory),
            };
            tokio::task::spawn_local(async move {
                let error = inspect_codex_protocol(request).await.unwrap_err();
                assert!(error.message.contains("connection closed"));
            })
        };
        wait_until(|| !connection.requests.borrow().is_empty()).await;
        let requests = connection.requests.borrow().clone();
        assert_eq!(requests[0]["method"], "initialize");
        assert_eq!(requests[0]["timeoutMs"], 1_500);
        controller.cancel(AgentError::new("cancelled"));
        pending.await.unwrap();
        assert_eq!(
            connection.disposals.borrow()[0].0,
            "Codex inventory probe cancelled."
        );
    });
}

#[test]
fn keeps_unsupported_codex_and_signed_out_cursor_visible_without_running_an_integration_route() {
    crate::install();
    run_local(async {
        let inspected = Rc::new(Cell::new(0));
        let counter = inspected.clone();
        let inspect: InspectProtocol = Rc::new(move |_request| {
            counter.set(counter.get() + 1);
            Box::pin(async { Ok(json!({})) })
        });
        let codex = probe_codex_local(CodexProbeOptions {
            candidate: Some(fixed_candidate("/tools/codex", "codex")),
            run_command: Some(runner(|_| output(0, "codex-cli 0.100.0", ""))),
            inspect_protocol: Some(inspect),
            ..Default::default()
        })
        .await;
        assert_eq!(codex["installation"], "unsupported");
        assert_eq!(codex["version"], "0.100.0");
        assert_eq!(codex["authentication"], "unknown");
        assert_eq!(inspected.get(), 0);

        let cursor = probe_cursor_local(
            Some(&fixed_candidate("/tools/cursor-agent", "cursor-agent")),
            Some(cursor_status(
                output(0, "2026.07.09-a3815c0", ""),
                output(1, "", "Not authenticated. Run cursor-agent login."),
            )),
            &EnvMap::new(),
            None,
        )
        .await;
        assert_eq!(cursor["installation"], "detected");
        assert_eq!(cursor["authentication"], "signed-out");
        let connection = derive_local_connection(Some(&cursor), None);
        assert_eq!(connection["integration"], "setup-required");
        assert_eq!(connection["selectable"], false);
    });
}

#[test]
fn accepts_a_real_cursor_shaped_cli_whose_version_and_status_each_exceed_the_generic_probe_budget()
{
    crate::install();
    run_local(async {
        let directory = tempfile::tempdir().unwrap();
        let script = directory.path().join("cursor-agent");
        executable(
            &script,
            "#!/bin/sh\nsleep 1.8\nif [ \"$1\" = \"--version\" ]; then printf '2026.10.01-e373342'; else printf 'Authenticated as private@example.test'; fi\n",
        );
        let candidate = resolve_first_executable(ObservationRequest {
            names: vec!["cursor-agent".into()],
            configured_paths: vec![script.to_string_lossy().into_owned()],
            platform: crate::agent::tooling::discovery::bounded_process_probe::node_platform()
                .into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .unwrap();
        let cursor = crate::agent::runtimes::cursor::cursor_discovery::discover_cursor_backend(
            crate::agent::runtimes::cursor::cursor_discovery::CursorDiscoveryOptions {
                resolve_candidate: Some(Rc::new(move || {
                    let candidate = candidate.clone();
                    Box::pin(async move { Ok(Some(candidate)) })
                })),
                env: Some(EnvMap::from([("PATH".into(), "/usr/bin:/bin".into())])),
                ..Default::default()
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(cursor["status"], "ready", "{cursor:#}");
        assert_eq!(cursor["code"], "READY");
        assert_eq!(cursor["selectable"], true);
        assert!(!cursor.to_string().contains("private@example.test"));
    });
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
