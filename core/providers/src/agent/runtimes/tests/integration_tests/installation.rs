#![allow(dead_code, unused_imports)]
//! The resolver half of
//! `tests/integration/agent/runtimes/discovery/electron.agent-local-inventory.test.mjs`,
//! plus the installation-registry and probe boundaries, on a real file
//! system.
use crate::agent::tooling::installation::executable_resolver::{
    LocalAgentExecutableResolver, Observation, ObservationRequest, ResolvedCandidate,
    assert_executable_identity, resolve_first_executable,
};
use crate::agent::tooling::installation::installation_definition::NameSpec;
use crate::agent::application::tests_support::run_local;
use crate::agent::runtime::tasks::Canceller;
use crate::agent::tooling::discovery::bounded_process_probe::{
    ProbeOptions, ProbeResult, run_bounded_process_probe,
};
use crate::agent::tooling::discovery::command_environment::{
    EnvMap, EnvironmentSnapshot, ReadEnvironmentOptions, read_user_command_environment,
};
use crate::agent::tooling::discovery::executable_discovery_port::{
    DiscoveryPortOptions, ExecutableDiscoveryPort, ReadEnvironment,
};
use core::prelude::v1::test;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn temporary_directory() -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::Builder::new()
        .prefix("puppyone-inventory-")
        .tempdir()
        .unwrap();
    let path = directory.path().to_path_buf();
    (directory, path)
}

fn executable(path: &Path, body: &str) -> String {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

fn names(values: &[&str]) -> Vec<NameSpec> {
    values.iter().map(|value| NameSpec::from(*value)).collect()
}

fn env(pairs: &[(&str, &str)]) -> EnvMap {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn platform() -> String {
    crate::agent::tooling::discovery::bounded_process_probe::node_platform().into()
}

fn provided_environment(complete: bool) -> ReadEnvironment {
    Rc::new(move |env, _, _, _| {
        Box::pin(async move {
            Ok(EnvironmentSnapshot {
                environment: env,
                complete,
                source: "provided".into(),
                reason_code: (!complete).then(|| "environment-unavailable".into()),
            })
        })
    })
}

fn resolver(home: &Path, path: &str, complete: bool) -> LocalAgentExecutableResolver {
    LocalAgentExecutableResolver::new(
        None,
        ExecutableDiscoveryPort::new(DiscoveryPortOptions {
            node_platform: Some(platform()),
            env: Some(env(&[("PATH", path), ("HOME", &home.to_string_lossy())])),
            homedir: Some(home.to_path_buf()),
            read_environment: Some(provided_environment(complete)),
            find_registered_applications: None,
        }),
    )
}

#[test]
fn resolves_product_fallbacks_and_reports_an_incomplete_environment() {
    crate::install();
    run_local(async {
        let (_guard, home) = temporary_directory();
        let codex = executable(
            &home.join(".local").join("bin").join("codex"),
            "echo codex-cli 0.144.1",
        );
        let observation = resolver(&home, "", true)
            .resolve("codex", None, Vec::new())
            .await
            .unwrap();
        let Observation::Found {
            candidate,
            reason_code,
        } = observation
        else {
            panic!("codex was not found");
        };
        assert_eq!(candidate.executable_path, codex);
        assert_eq!(candidate.source, "product-fallback");
        assert_eq!(candidate.environment_source.as_deref(), Some("provided"));
        assert_eq!(reason_code, None);
        let Observation::Found { reason_code, .. } = resolver(&home, "", false)
            .resolve("codex", None, Vec::new())
            .await
            .unwrap()
        else {
            panic!("codex was not found");
        };
        assert_eq!(reason_code.as_deref(), Some("environment-unavailable"));
        assert_eq!(
            resolver(&home, "", false)
                .resolve("hermes", None, Vec::new())
                .await
                .unwrap(),
            Observation::Failed {
                reason_code: "environment-unavailable".into()
            }
        );
        assert_eq!(
            resolver(&home, "", true)
                .resolve("unknown", None, Vec::new())
                .await
                .unwrap(),
            Observation::Failed {
                reason_code: "unknown-agent".into()
            }
        );
    });
}

#[test]
fn verifies_ambiguous_invocations_and_never_searches_path_for_workbuddy() {
    crate::install();
    run_local(async {
        let (_guard, home) = temporary_directory();
        let bin = home.join("bin");
        executable(&bin.join("agent"), "echo some other agent");
        let path = bin.to_string_lossy().into_owned();
        assert_eq!(
            resolver(&home, &path, true)
                .resolve("cursor", None, Vec::new())
                .await
                .unwrap(),
            Observation::Failed {
                reason_code: "identity-mismatch".into()
            }
        );
        executable(&bin.join("agent"), "# CURSOR_INVOKED_AS=agent");
        let Observation::Found { candidate, .. } = resolver(&home, &path, true)
            .resolve("cursor", None, Vec::new())
            .await
            .unwrap()
        else {
            panic!("cursor was not found");
        };
        assert_eq!(candidate.invoked_as, "agent");
        executable(&bin.join("codebuddy"), "# codebuddy code");
        // Only the desktop app's own CLI (or a routed override) can be chosen,
        // even when this machine has WorkBuddy installed.
        let observation = resolver(&home, &path, true)
            .resolve("workbuddy-china", None, Vec::new())
            .await
            .unwrap();
        match observation {
            Observation::NotFound { .. } => {}
            Observation::Found { candidate, .. } => {
                assert_eq!(candidate.source, "product-fallback");
                assert!(candidate.executable_path.contains("/WorkBuddy.app/"));
            }
            other => panic!("unexpected {other:?}"),
        }
    });
}
