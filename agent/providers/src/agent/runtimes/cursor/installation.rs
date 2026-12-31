//! `local-agent-installation/definitions/cursor.mjs`.
use crate::agent::tooling::installation::candidate_identity::{direct_executable, executable_basename};
use crate::agent::tooling::installation::executable_resolver::ResolvedCandidate;
use crate::agent::tooling::installation::installation_definition::{
    CandidateSpec, IdentityPolicy, InstallationDefinition, join,
};
use crate::agent::tooling::installation::managed_installation_layout::managed_installation_candidate;

// The editor shim can forward arbitrary arguments to the GUI. In particular
// a successful "cursor agent --version" proves nothing about the Agent CLI.
const CLI_NAMES: &[&str] = &["cursor-agent", "agent"];

pub(super) fn is_cli_path(path: &str) -> bool {
    CLI_NAMES.contains(&executable_basename(path).as_str())
}

pub(super) fn is_cli_invocation(candidate: &ResolvedCandidate) -> bool {
    direct_executable(candidate, CLI_NAMES).is_some()
}

/// `cursorInstallationDefinition`.
pub fn cursor_installation_definition() -> InstallationDefinition {
    let mut definition = InstallationDefinition::named("cursor", "Cursor Agent", CLI_NAMES)
        .with_candidates(|context| {
            if context.platform == "win32" {
                return Ok(Vec::new());
            }
            let mut candidates: Vec<CandidateSpec> = CLI_NAMES
                .iter()
                .map(|name| {
                    CandidateSpec::new(
                        join(context.homedir, &[".local", "bin", name]),
                        "product-fallback",
                    )
                })
                .collect();
            candidates.extend(managed_installation_candidate(
                context.homedir,
                context.platform,
                "cursor",
            ));
            Ok(candidates)
        });
    let mut policy = IdentityPolicy::new(
        &["agent"],
        &[],
        &["/cursor-agent/versions/"],
        &["cursor-agent", "cursor_invoked_as"],
    );
    policy.direct_executables = CLI_NAMES.iter().map(|name| name.to_string()).collect();
    definition.identity_policy = Some(policy);
    definition
}

/// The local chat inventory's entry (`localAgentCatalog.ts`).
pub const LOCAL_AGENT: crate::agent::connections::legacy_local_agent_inventory::LocalAgent =
    crate::agent::connections::legacy_local_agent_inventory::LocalAgent {
        id: super::spec::CANONICAL_ID,
        label: "Cursor",
        runtime: crate::agent::connections::legacy_runtime_registry::Runtime::from_static(
            super::spec::CANONICAL_ID,
        ),
        locator: crate::agent::connections::legacy_local_agent_inventory::Locator::Path(CLI_NAMES),
    };
