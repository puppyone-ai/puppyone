use super::{
    hidden_agent_chat_runtime_ids, local_agent_chat_recipes, local_agent_id_for_agent_chat_runtime,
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
