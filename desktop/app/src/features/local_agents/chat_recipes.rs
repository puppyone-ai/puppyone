//! The Agent Chat recipes of local Agents: derived strictly from registered
//! [`crate::agent::contract::provider_catalog::ProviderSpec`] entries.
use crate::agent::contract::local_installation::Installation;
use crate::agent::contract::provider_catalog::{self, LocalChatRecipeEntry};

/// One entry of the local Agent chat recipes list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalAgentChatRecipe {
    pub id: String,
    pub local_agent_id: String,
    pub label: String,
    pub icon_key: String,
}

impl From<LocalChatRecipeEntry> for LocalAgentChatRecipe {
    fn from(entry: LocalChatRecipeEntry) -> Self {
        Self {
            id: entry.runtime_id,
            local_agent_id: entry.local_agent_id,
            label: entry.label,
            icon_key: entry.icon_key,
        }
    }
}

/// All local Agent chat recipes in canonical alphabetical label order, derived
/// from [`provider_catalog::local_chat_recipes`].
pub fn local_agent_chat_recipes() -> Vec<LocalAgentChatRecipe> {
    po_provider_catalog::install();
    provider_catalog::local_chat_recipes()
        .into_iter()
        .map(LocalAgentChatRecipe::from)
        .collect()
}

/// `localAgentIdForAgentChatRuntime(runtimeId)`.
pub fn local_agent_id_for_agent_chat_runtime(runtime_id: &str) -> String {
    local_agent_chat_recipes()
        .into_iter()
        .find(|recipe| recipe.id == runtime_id)
        .map(|recipe| recipe.local_agent_id)
        .unwrap_or_else(|| runtime_id.to_owned())
}

/// The Chat recipe (runtime id) of a detected installation.
pub fn agent_chat_runtime_id(installation: &Installation) -> String {
    po_provider_catalog::install();
    if installation.bundled() {
        return provider_catalog::all_providers()
            .into_iter()
            .find(|spec| spec.billing.is_billed())
            .map(|spec| spec.id.0)
            .unwrap_or_else(|| installation.id.to_owned());
    }
    local_agent_chat_recipes()
        .into_iter()
        .find(|recipe| recipe.local_agent_id == installation.id)
        .map(|recipe| recipe.id)
        .unwrap_or_else(|| installation.id.to_owned())
}

/// `resolveAgentChatRuntimeVisibility(...).hiddenRuntimeIds`: the Built-in
/// Agent is never hidden.
pub fn hidden_agent_chat_runtime_ids(hidden_local_agent_ids: &[String]) -> Vec<String> {
    local_agent_chat_recipes()
        .into_iter()
        .filter(|recipe| {
            hidden_local_agent_ids
                .iter()
                .any(|hidden| hidden == &recipe.local_agent_id)
        })
        .map(|recipe| recipe.id)
        .collect()
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/unit/po_app/local_agents/chat_recipes.rs"]
mod unit_tests;
