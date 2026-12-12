//! Local CLI inventory; availability is not a claim of Chat adapter support.
//! Identities and labels mirror `local-agents/setup/localAgentCatalog.ts`
//! and `electron/main/local-agent-installation/definitions/*`.
pub use crate::agent::contract::local_installation::{
    BUILT_IN_AGENT_ID, BUILT_IN_AGENT_LABEL, Installation, LocalAgent, Locator,
    install_default_local_agent_loader, local_agents, runtime_for,
};
use crate::platform::local_agent_setup::{Observation, ObservationFailure, ObservationStatus};
use crate::{
    agent::connections::legacy_runtime_registry::Runtime, platform::environment::search_dirs,
};
use std::path::{Path, PathBuf};
fn locate(agent: &LocalAgent, dirs: &[PathBuf]) -> std::io::Result<Option<PathBuf>> {
    let mut failed = None;
    let mut probe = |path: &Path| match executable(path) {
        Ok(found) => found,
        Err(error) => {
            failed = Some(error);
            false
        }
    };
    let found = locate_with(agent, dirs, &mut probe);
    if found.is_some() {
        Ok(found)
    } else if let Some(error) = failed {
        Err(error)
    } else {
        Ok(None)
    }
}
fn locate_with(
    agent: &LocalAgent,
    dirs: &[PathBuf],
    probe: &mut dyn FnMut(&Path) -> bool,
) -> Option<PathBuf> {
    match &agent.locator {
        // The PATH and known directories, then the product's own managed
        // installation (`managedInstallationCandidate`, macOS only).
        Locator::Path(names) => names
            .iter()
            .find_map(|name| {
                dirs.iter()
                    .flat_map(|dir| crate::platform::process::executable_candidates(dir, name))
                    .find(|p| probe(p))
            })
            .or_else(|| {
                let home = crate::platform::paths::home_dir();
                if home.as_os_str().is_empty() {
                    return None;
                }
                crate::platform::local_agent_setup::installer::managed_entry(&home, agent.id)
                    .filter(|p| {
                        crate::platform::conventions::Conventions::current()
                            .supports_managed_agent_installs
                            && probe(p)
                    })
            }),
        Locator::AppBundle {
            app,
            cli,
            override_env,
        } => {
            if let Some(path) = std::env::var_os(override_env).map(PathBuf::from)
                && probe(&path)
            {
                return Some(path);
            }
            let home = crate::platform::paths::home_dir();
            let home = (!home.as_os_str().is_empty()).then_some(home);
            [
                Some(PathBuf::from("/Applications")),
                home.map(|h| h.join("Applications")),
            ]
            .into_iter()
            .flatten()
            .map(|root| cli.iter().fold(root.join(app), |p, part| p.join(part)))
            .find(|p| probe(p))
        }
    }
}

/// Detected local agents in catalog order, followed by the bundled Built-in Agent
/// (`compareAgentChatCreationRecipesForDisplay`).
pub fn discover() -> Vec<Installation> {
    discover_with_evidence().installations
}
#[derive(Clone, Debug)]
pub struct Inventory {
    pub installations: Vec<Installation>,
    pub observations: Vec<Observation>,
}
pub fn discover_with_evidence() -> Inventory {
    let dirs = search_dirs();
    discover_from(|agent| locate(agent, &dirs))
}
/// The inventory over the installed products, with `locate` probing each
/// one (the products' tests probe fixtures instead of the real disk).
pub fn discover_from(
    mut locate: impl FnMut(&LocalAgent) -> std::io::Result<Option<PathBuf>>,
) -> Inventory {
    let mut installations = Vec::new();
    let observations = local_agents()
        .iter()
        .map(|agent| match locate(agent) {
            Ok(Some(executable)) => {
                installations.push(Installation {
                    runtime: agent.runtime,
                    id: agent.id,
                    label: agent.label.into(),
                    executable,
                    chat: true,
                });
                Observation::new(agent.id, ObservationStatus::Found)
            }
            Ok(None) => Observation::new(agent.id, ObservationStatus::NotFound),
            Err(_) => Observation {
                id: agent.id.into(),
                status: ObservationStatus::Failed,
                failure: Some(ObservationFailure::Product),
            },
        })
        .collect();
    installations.push(Installation {
        runtime: Runtime::PUPPYONE,
        id: BUILT_IN_AGENT_ID,
        label: BUILT_IN_AGENT_LABEL.into(),
        executable: PathBuf::new(),
        chat: true,
    });
    Inventory {
        installations,
        observations,
    }
}
/// Deterministic installations for the dev-capture lab: the reference fixture's
/// detected agents (`tools/reference-workbench-entry.tsx`) plus Built-in Agent.
#[cfg(feature = "dev-capture")]
pub fn lab_installations() -> Vec<Installation> {
    const DETECTED: [&str; 6] = [
        "claude",
        "codex",
        "cursor",
        "opencode",
        "pi",
        "workbuddy-china",
    ];
    let mut result: Vec<Installation> = local_agents()
        .iter()
        .filter(|agent| DETECTED.contains(&agent.id))
        .map(|agent| Installation {
            runtime: agent.runtime,
            id: agent.id,
            label: agent.label.into(),
            executable: PathBuf::new(),
            chat: true,
        })
        .collect();
    result.push(Installation {
        runtime: Runtime::PUPPYONE,
        id: BUILT_IN_AGENT_ID,
        label: BUILT_IN_AGENT_LABEL.into(),
        executable: PathBuf::new(),
        chat: true,
    });
    result
}
fn executable(path: &Path) -> std::io::Result<bool> {
    crate::platform::fs::is_executable_file(path)
}
#[cfg(test)]
mod integration_tests {
    use super::*;
    #[test]
    fn catalog_is_alphabetical_and_built_in_comes_last() {
        let labels: Vec<_> = local_agents().iter().map(|a| a.label).collect();
        let mut sorted = labels.clone();
        sorted.sort_by_key(|l| l.to_lowercase());
        assert_eq!(labels, sorted);
        let found = discover_from(|_| Ok(None)).installations;
        assert_eq!(found.last().unwrap().id, BUILT_IN_AGENT_ID);
        assert_eq!(found.last().unwrap().label, "Built-in Agent");
    }
    #[cfg(unix)]
    #[test]
    fn executable_probe_distinguishes_absence_permissions_and_metadata_errors() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("agent");
        assert!(!executable(&file).unwrap());
        assert!(!executable(dir.path()).unwrap());
        std::fs::write(&file, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(!executable(&file).unwrap());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(executable(&file).unwrap());
        let cycle = dir.path().join("cycle");
        symlink(&cycle, &cycle).unwrap();
        assert!(
            executable(&cycle).is_err(),
            "a metadata error is not proof of absence"
        );
    }
}
