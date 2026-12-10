//! Single source of truth for static [`ProviderSpec`] definitions across all
//! built-in Agent products and bundled data-defined ACP entries.
//!
//! `po-providers` re-exports every `spec` module from here so product metadata
//! is never duplicated; clients (`po-mobile`, desktop UI) call [`install`] to
//! register offline catalog metadata without linking `po-agent` or
//! `po-providers`.
pub mod acp_specs;
pub mod claude;
pub mod codex;
pub mod copilot;
pub mod cursor;
pub mod hermes;
pub mod opencode_native;
pub mod pi;
pub mod puppyone_agent;
pub mod workbuddy;

use po_contracts::agent::contract::local_installation::{
    BUILT_IN_AGENT_ID, BUILT_IN_AGENT_LABEL, Installation, local_agents,
};
use po_contracts::agent::contract::provider_catalog::{
    ProviderSpec, install_default_provider_loader,
};
use po_contracts::agent::contract::runtime::Runtime;
use std::path::PathBuf;

/// Every built-in product's pure-data [`ProviderSpec`], in catalog order:
/// first the 9 products with code adapters, then the data-defined ACP entries
/// bundled under `assets/agents/acp/`.
pub fn builtin_specs() -> Vec<ProviderSpec> {
    let mut specs = vec![
        puppyone_agent::provider_spec(),
        codex::provider_spec(),
        claude::provider_spec(),
        opencode_native::provider_spec(),
        pi::provider_spec(),
        copilot::provider_spec(),
        cursor::provider_spec(),
        hermes::provider_spec(),
        workbuddy::provider_spec(),
    ];
    specs.extend(acp_specs::builtin_acp_specs());
    specs
}

/// Registers the pure-data product specs with `po-contracts`'s global catalog
/// (once; later calls are no-ops and `po_providers::install()` remains
/// compatible when running in Host mode).
pub fn install() {
    install_default_provider_loader(builtin_specs);
}

/// Deterministic local installations for the `dev-capture` visual lab: the
/// reference fixture's detected products plus Built-in Agent.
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

#[cfg(test)]
mod unit_tests {
    use super::*;
    use po_contracts::agent::contract::provider_catalog::{
        all_providers, cloud_providers, lookup_provider,
    };

    #[test]
    fn installs_all_builtin_and_acp_specs_without_engine() {
        install();
        let all = all_providers();
        assert!(all.len() >= 9, "expected >= 9 specs, got {}", all.len());
        assert!(lookup_provider("puppyone-agent").is_some());
        assert!(lookup_provider("codex").is_some());
        assert!(lookup_provider("claude").is_some());
        assert!(lookup_provider("copilot").is_some());
        assert!(lookup_provider("github-copilot").is_some());
        let cloud = cloud_providers();
        let cloud_ids: Vec<&str> = cloud.iter().map(|s| s.id.as_str()).collect();
        assert!(cloud_ids.contains(&"codex"));
        assert!(cloud_ids.contains(&"claude"));
        assert!(cloud_ids.contains(&"github-copilot"));
    }
}
