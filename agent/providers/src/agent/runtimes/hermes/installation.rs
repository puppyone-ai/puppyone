//! `local-agent-installation/definitions/hermes.mjs`.
use crate::agent::tooling::installation::installation_definition::{
    CandidateSpec, InstallationDefinition, executable_name, join,
};

/// `hermesInstallationDefinition`.
pub fn hermes_installation_definition() -> InstallationDefinition {
    InstallationDefinition::named("hermes", "Hermes Agent", &["hermes"]).with_candidates(
        |context| {
            Ok(vec![CandidateSpec::new(
                join(
                    context.homedir,
                    &[
                        ".hermes",
                        "bin",
                        &executable_name("hermes", context.platform),
                    ],
                ),
                "product-fallback",
            )])
        },
    )
}

/// The local chat inventory's entry (`localAgentCatalog.ts`).
pub const LOCAL_AGENT: crate::agent::connections::legacy_local_agent_inventory::LocalAgent =
    crate::agent::connections::legacy_local_agent_inventory::LocalAgent {
        id: super::spec::CANONICAL_ID,
        label: "Hermes Agent",
        runtime: crate::agent::connections::legacy_runtime_registry::Runtime::from_static(
            super::spec::CANONICAL_ID,
        ),
        locator: crate::agent::connections::legacy_local_agent_inventory::Locator::Path(&[
            "hermes",
        ]),
    };
