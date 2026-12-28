//! `local-agent-installation/definitions/opencode.mjs`.
use crate::agent::tooling::installation::installation_definition::{
    CandidateSpec, InstallationDefinition, executable_name, join,
};

/// `opencodeInstallationDefinition`.
pub fn opencode_installation_definition() -> InstallationDefinition {
    InstallationDefinition::named("opencode", "OpenCode", &["opencode"]).with_candidates(
        |context| {
            Ok(vec![CandidateSpec::new(
                join(
                    context.homedir,
                    &[
                        ".opencode",
                        "bin",
                        &executable_name("opencode", context.platform),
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
        label: "OpenCode",
        runtime: crate::agent::connections::legacy_runtime_registry::Runtime::from_static(
            super::spec::CANONICAL_ID,
        ),
        locator: crate::agent::connections::legacy_local_agent_inventory::Locator::Path(&[
            "opencode",
        ]),
    };
