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
mod unit_tests {
    use super::{
        hidden_agent_chat_runtime_ids, local_agent_chat_recipes,
        local_agent_id_for_agent_chat_runtime,
    };

    /// `keeps local recipes alphabetized while Built-in Agent stays last and
    /// independent of discovery`: the recipes are the local Agents in label
    /// order, each naming the local Agent it starts.
    #[test]
    fn recipes_are_alphabetical_and_name_their_local_agent() {
        let recipes = local_agent_chat_recipes();
        // The products with code, in label order; every data-defined ACP
        // product (`assets/agents/acp/<id>/`) is a local Agent too, wherever
        // its label sorts, and adding one needs no change here.
        let data_defined: Vec<&str> = po_contracts::acp_agents::builtin_acp_agents()
            .iter()
            .map(|agent| agent.id)
            .collect();
        for id in &data_defined {
            assert!(
                recipes.iter().any(|recipe| recipe.id == *id),
                "{id} has no chat recipe"
            );
        }
        let ids: Vec<&str> = recipes
            .iter()
            .map(|r| r.id.as_str())
            .filter(|id| !data_defined.contains(id))
            .collect();
        assert_eq!(
            ids,
            [
                "claude",
                "codex",
                "cursor",
                "hermes",
                "opencode-native",
                "pi",
                "workbuddy-china",
                "workbuddy-international",
            ]
        );
        let labels: Vec<String> = recipes.iter().map(|r| r.label.to_lowercase()).collect();
        let mut sorted = labels.clone();
        sorted.sort();
        assert_eq!(labels, sorted);
        assert_eq!(
            local_agent_id_for_agent_chat_runtime("opencode-native"),
            "opencode"
        );
        assert_eq!(local_agent_id_for_agent_chat_runtime("codex"), "codex");
    }

    #[test]
    fn hidden_local_agents_hide_their_chat_runtimes_but_never_the_built_in() {
        assert_eq!(
            hidden_agent_chat_runtime_ids(&[
                "opencode".into(),
                "codex".into(),
                "puppyone-agent".into(),
            ]),
            ["codex", "opencode-native"]
        );
        assert!(hidden_agent_chat_runtime_ids(&[]).is_empty());
        assert_eq!(
            local_agent_id_for_agent_chat_runtime("workbuddy-china"),
            "workbuddy-china"
        );
    }
}
