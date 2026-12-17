#![allow(dead_code, unused_imports)]
//! `tests/integration/agent/runtimes/discovery/electron.agent-local-inventory.test.mjs`
//! (the executable-candidate and process-budget cases live with
//! `platform/local_agent_installation`) and
//! `tests/unit/agent/runtimes/discovery/localAgentConnectionPolicy.test.mjs`.
use crate::agent::tooling::connections::local_agent_connection_policy::derive_local_connection;
use crate::agent::tooling::connections::local_agent_inventory::{
    LocalAgentInventoryOptions, ResolveCandidate, create_local_agent_inventory,
};
use crate::agent::tooling::connections::probes::bounded_probe_command::create_probe_environment;
use crate::agent::tooling::connections::probes::versioned_local_agent_probe::{
    parse_versioned_local_agent_version, probe_versioned_local_agent,
};
use crate::agent::tooling::connections::tools::local_agent_tool_registry::{
    LocalAgentToolDescriptor, LocalToolProbe, local_agent_tool_registry_defaults,
};
use crate::agent::application::tests_support::{
    installed_shell_fixture, run_local,
};
use crate::agent::domain::agent_error::AgentError;
use crate::agent::tooling::discovery::command_environment::{EnvMap, EnvironmentSnapshot};
use crate::agent::tooling::discovery::executable_discovery_port::ReadEnvironment;
use crate::agent::tooling::installation::executable_resolver::{
    ObservationRequest, ResolvedCandidate, resolve_first_executable,
};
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
fn registers_every_terminal_launched_agent_and_verifies_generic_local_versions() {
    crate::install();
    run_local(async {
        let ids: Vec<String> = local_agent_tool_registry_defaults()
            .into_iter()
            .map(|tool| tool.id)
            .collect();
        // Catalog order: the Provider registry's bundle order.
        assert_eq!(ids, ["codex", "claude", "opencode", "cursor-agent"]);
        assert_eq!(
            parse_versioned_local_agent_version("claude 2.1.159").as_deref(),
            Some("2.1.159")
        );
        let home = tempfile::tempdir().unwrap();
        let claude = home.path().join("claude");
        executable(&claude, "#!/bin/sh\necho '2.1.159 (Claude Code)'\n");
        let candidate = resolve_first_executable(ObservationRequest {
            names: vec!["claude".into()],
            configured_paths: vec![claude.to_string_lossy().into_owned()],
            platform: crate::agent::tooling::discovery::bounded_process_probe::node_platform()
                .into(),
            ..Default::default()
        })
        .await
        .unwrap()
        .unwrap();
        let result = probe_versioned_local_agent(
            Some(&candidate),
            "claude",
            "Claude Code",
            &std::env::vars().collect(),
            None,
        )
        .await;
        assert_eq!(result["id"], "claude");
        assert_eq!(result["installation"], "detected", "{result:#}");
        assert_eq!(result["version"], "2.1.159");
        assert_eq!(result["protocolCompatible"], false);
    });
}

#[test]
fn deduplicates_concurrent_scans_caches_for_five_minutes_and_isolates_per_tool_failure() {
    crate::install();
    run_local(async {
        let times = Rc::new(RefCell::new(vec![1_000i64, 1_000, 1_001, 301_001]));
        let now = {
            let times = times.clone();
            Rc::new(move || {
                let mut times = times.borrow_mut();
                if times.len() > 1 {
                    times.remove(0)
                } else {
                    times[0]
                }
            }) as Rc<dyn Fn() -> i64>
        };
        let calls = Rc::new(Cell::new(0));
        let release: Rc<RefCell<Option<tokio::sync::oneshot::Sender<()>>>> = Rc::default();
        let codex_probe: LocalToolProbe = {
            let (calls, release) = (calls.clone(), release.clone());
            Rc::new(move |_request| {
                calls.set(calls.get() + 1);
                let gate = (calls.get() == 1).then(|| {
                    let (sender, receiver) = tokio::sync::oneshot::channel();
                    *release.borrow_mut() = Some(sender);
                    receiver
                });
                Box::pin(async move {
                    if let Some(gate) = gate {
                        let _ = gate.await;
                    }
                    Ok(ready_codex())
                })
            })
        };
        let cursor_probe: LocalToolProbe = Rc::new(|_request| {
            Box::pin(async { Err(AgentError::new("private cursor output /Users/example")) })
        });
        let inventory = create_local_agent_inventory(LocalAgentInventoryOptions {
            read_environment: Some(provided_environment()),
            now: Some(now),
            resolve_candidate: Some(resolve_fixed("")),
            probes: HashMap::from([
                ("codex".to_string(), codex_probe),
                ("cursor-agent".to_string(), cursor_probe),
            ]),
            ..Default::default()
        })
        .unwrap();
        let first = inventory.discover(false, None);
        let concurrent = inventory.discover(false, None);
        wait_until(|| calls.get() == 1).await;
        assert_eq!(calls.get(), 1);
        let _ = release.borrow_mut().take().unwrap().send(());
        let (snapshot, same) = futures_util::join!(first, concurrent);
        let (snapshot, same) = (snapshot.unwrap(), same.unwrap());
        assert_eq!(snapshot, same);
        let connections = snapshot["connections"].as_array().unwrap();
        let by_id = |id: &str| connections.iter().find(|c| c["id"] == id).unwrap().clone();
        assert_eq!(by_id("codex")["selectable"], true);
        assert_eq!(by_id("cursor-agent")["installation"], "broken");
        assert_eq!(by_id("cursor-agent")["selectable"], false);
        let text = snapshot.to_string();
        assert!(
            !regex::Regex::new(r"/Users/example|/tools/|private cursor output")
                .unwrap()
                .is_match(&text)
        );

        inventory.discover(false, None).await.unwrap();
        assert_eq!(calls.get(), 1);
        inventory.discover(true, None).await.unwrap();
        assert_eq!(calls.get(), 2);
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
