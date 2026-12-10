//! The Agent CLIs every cloud computer keeps, and how the apps name them.
//!
//! They are the catalog's cloud products (Codex, Claude Code, GitHub
//! Copilot): the computer's Host installs the versions the Cloud pins, and
//! each one signs in on the computer with its own terminal sign-in. Names
//! come from the provider catalog, which the program fills before it reads
//! any (the products' `install`).
use crate::agent::contract::provider_catalog::{self, ProviderSpec};

/// Every cloud computer's Agent CLIs, in picker order.
pub fn cloud_agents() -> Vec<String> {
    provider_catalog::cloud_providers()
        .into_iter()
        .map(|spec| spec.id.as_str().to_owned())
        .collect()
}

/// The cloud computer's Agent `id_or_alias` names (its canonical id), or
/// `None` for anything else (the hosted PuppyOne Agent, a local-only CLI).
pub fn cloud_agent(id_or_alias: &str) -> Option<String> {
    let id = provider_catalog::resolve_provider_id(id_or_alias)?;
    provider_catalog::cloud_providers()
        .into_iter()
        .any(|spec| spec.id == id)
        .then(|| id.as_str().to_owned())
}

fn spec(agent: &str) -> Option<ProviderSpec> {
    provider_catalog::lookup_provider(agent)
}

/// The product's name (`Codex`).
pub fn agent_label(agent: &str) -> String {
    spec(agent).map_or_else(|| agent.to_owned(), |s| s.display_name.into_owned())
}

/// The product's brand mark (the desktop's `ui::agent_brand_mark`).
pub fn agent_icon_key(agent: &str) -> String {
    spec(agent).map_or_else(|| agent.to_owned(), |s| s.icon_key.into_owned())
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
