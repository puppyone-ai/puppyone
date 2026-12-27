//! `local-agent-installation/definitions/claude.mjs`.
use crate::agent::tooling::installation::installation_definition::{
    CandidateSpec, InstallationDefinition, executable_name, join,
};

/// `claudeInstallationDefinition`.
pub fn claude_installation_definition() -> InstallationDefinition {
    InstallationDefinition::named(
        "claude",
        crate::agent::runtimes::claude::spec::DISPLAY_NAME,
        &["claude"],
    )
    .with_candidates(|context| {
        let executable = executable_name("claude", context.platform);
        let mut candidates = Vec::new();
        if let Some(path) = context.var("CLAUDE_CODE_PATH") {
            candidates.push(CandidateSpec::new(path, "environment-override"));
        }
        candidates.push(CandidateSpec::new(
            join(context.homedir, &[".local", "bin", &executable]),
            "product-fallback",
        ));
        candidates.push(CandidateSpec::new(
            join(context.homedir, &[".claude", "local", &executable]),
            "product-fallback",
        ));
        // Homebrew, which a launch from the Dock does not have on PATH.
        if context.platform == "darwin" {
            for prefix in ["/opt/homebrew", "/usr/local"] {
                candidates.push(CandidateSpec::new(
                    join(prefix, &["bin", &executable]),
                    "product-fallback",
                ));
            }
        }
        Ok(candidates)
    })
}

/// The local chat inventory's entry (`localAgentCatalog.ts`).
pub const LOCAL_AGENT: crate::agent::connections::legacy_local_agent_inventory::LocalAgent =
    crate::agent::connections::legacy_local_agent_inventory::LocalAgent {
        id: super::spec::CANONICAL_ID,
        label: super::spec::DISPLAY_NAME,
        runtime: crate::agent::connections::legacy_runtime_registry::Runtime::from_static(
            super::spec::CANONICAL_ID,
        ),
        locator: crate::agent::connections::legacy_local_agent_inventory::Locator::Path(&[
            "claude",
        ]),
    };

#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/unit/po_providers/runtimes/claude/installation.rs"]
mod unit_tests;
