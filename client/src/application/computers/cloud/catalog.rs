//! The Agents every cloud computer keeps (the built-in PuppyOne Agent plus
//! the catalog's third-party CLIs), and how the apps name them.
//!
//! Every new cloud computer runs a PuppyOne Server: the built-in Agent runs
//! directly on that Server with managed billing (no CLI sign-in needed), while
//! the catalog's cloud CLIs (Codex, Claude Code, GitHub Copilot) are installed
//! by the Server at pinned versions and each signs in on the computer with its
//! own terminal sign-in. Names come from the provider catalog, which the
//! program fills before it reads any (the products' `install`).
use crate::agent::contract::provider_catalog::{self, ProviderSpec};

/// The built-in managed-billed Agent's canonical provider id on every cloud
/// computer, read from the registered provider catalog (no hardcoded product
/// names in `po-client`).
pub fn built_in_agent() -> String {
    provider_catalog::managed_billed_provider_id()
        .map(|id| id.0)
        .unwrap_or_default()
}

/// Whether `id_or_alias` resolves to the registered managed-billed Agent
/// (including any aliases declared by its `ProviderSpec`).
pub fn is_built_in_agent(id_or_alias: &str) -> bool {
    if id_or_alias.is_empty() {
        return false;
    }
    if provider_catalog::is_billed_provider(id_or_alias) {
        return true;
    }
    provider_catalog::managed_billed_provider_id().is_some_and(|id| id.as_str() == id_or_alias)
}

/// Every cloud computer's third-party Agent CLIs, in picker order.
pub fn cloud_agents() -> Vec<String> {
    provider_catalog::cloud_providers()
        .into_iter()
        .map(|spec| spec.id.as_str().to_owned())
        .collect()
}

/// The cloud computer's third-party CLI `id_or_alias` names (its canonical id),
/// or `None` for anything else (the built-in Agent, a local-only CLI).
pub fn cloud_agent(id_or_alias: &str) -> Option<String> {
    let id = provider_catalog::resolve_provider_id(id_or_alias)?;
    provider_catalog::cloud_providers()
        .into_iter()
        .any(|spec| spec.id == id)
        .then(|| id.as_str().to_owned())
}

/// Any Agent runnable on a cloud computer's Server: the built-in Agent or one of
/// the computer's third-party CLIs.
pub fn cloud_computer_agent(id_or_alias: &str) -> Option<String> {
    if is_built_in_agent(id_or_alias) {
        let id = built_in_agent();
        return (!id.is_empty()).then_some(id);
    }
    cloud_agent(id_or_alias)
}

fn spec(agent: &str) -> Option<ProviderSpec> {
    provider_catalog::lookup_provider(agent)
}

/// The product's display name from the provider catalog, falling back to `agent`.
pub fn agent_label(agent: &str) -> String {
    if let Some(s) = spec(agent) {
        return s.display_name.into_owned();
    }
    agent.to_owned()
}

/// The product's brand mark key from the provider catalog, falling back to `agent`.
pub fn agent_icon_key(agent: &str) -> String {
    if let Some(s) = spec(agent) {
        return s.icon_key.into_owned();
    }
    agent.to_owned()
}

/// The account the product signs in with (`ChatGPT`).
pub fn account_name(agent: &str) -> String {
    spec(agent)
        .and_then(|s| s.cloud.map(|c| c.account_name.into_owned()))
        .unwrap_or_else(|| agent_label(agent))
}

/// The plan its use is billed to (`ChatGPT`).
pub fn plan_name(agent: &str) -> String {
    spec(agent)
        .and_then(|s| s.cloud.map(|c| c.plan_name.into_owned()))
        .unwrap_or_else(|| account_name(agent))
}
