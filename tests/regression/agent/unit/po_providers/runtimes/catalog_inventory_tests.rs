//! Locks what the built-in Provider registry hands to each product-free
//! layer: which products every list names, and in what order where order
//! is observable. Any change to how the lists are assembled must keep
//! these answers.
use super::super::install as ensure_builtin_providers_registered;
use crate::agent::bootstrap::provider_registry::{
    builtin_activity_adapters, builtin_hook_registrations, builtin_installation_definitions,
    builtin_local_agent_tools, builtin_local_agents, builtin_provider_specs,
    builtin_setup_routes,
};
use core::prelude::v1::test;

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

fn strings(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

// Only a bundled CLI command adds a discovery target. Keep the hand-written
// product snapshots stable as data-only products are added.
pub(super) fn bundled_command_ids() -> Vec<&'static str> {
    po_contracts::acp_agents::builtin_acp_agents()
        .iter()
        .filter_map(|agent| {
            let entry: serde_json::Value = serde_json::from_str(agent.agent_json().unwrap()).unwrap();
            entry["distribution"]["command"]["cmd"].as_str().map(|_| agent.id)
        })
        .collect()
}

fn with_bundled_commands(ids: &[&str]) -> Vec<String> {
    let mut ids = strings(ids);
    ids.extend(strings(&bundled_command_ids()));
    sorted(ids)
}

#[test]
fn the_catalog_lists_every_product_in_its_order() {
    let ids: Vec<String> = builtin_provider_specs()
        .into_iter()
        .map(|spec| spec.id.0)
        .collect();
    // The products with code, then every data-defined ACP product.
    let data: Vec<String> = po_contracts::acp_agents::builtin_acp_agents()
        .iter()
        .map(|agent| agent.id.to_string())
        .collect();
    let (code, rest) = ids.split_at(ACTUAL_SPECS.len());
    assert_eq!(code, strings(&ACTUAL_SPECS).as_slice());
    assert_eq!(rest, data.as_slice());
}

#[test]
fn every_product_layer_names_the_same_products_as_before() {
    ensure_builtin_providers_registered();
    let installations = builtin_installation_definitions()
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(sorted(installations), with_bundled_commands(&ACTUAL_INSTALLATIONS));
    let tools = builtin_local_agent_tools().into_iter().map(|t| t.id).collect();
    assert_eq!(sorted(tools), sorted(strings(&ACTUAL_TOOLS)));
    let adapters = builtin_activity_adapters()
        .into_iter()
        .map(|a| a.provider_id.to_string())
        .collect();
    assert_eq!(sorted(adapters), sorted(strings(&ACTUAL_ADAPTERS)));
    let hooks = builtin_hook_registrations()
        .into_iter()
        .map(|h| h.provider_id.to_string())
        .collect();
    assert_eq!(sorted(hooks), sorted(strings(&ACTUAL_HOOKS)));
    let agents: Vec<String> = builtin_local_agents()
        .into_iter()
        .map(|a| a.id.to_string())
        .collect();
    assert_eq!(sorted(agents), with_bundled_commands(&ACTUAL_LOCAL_AGENTS));
    let routes: Vec<String> = builtin_setup_routes()
        .into_iter()
        .map(|r| r.id.to_string())
        .collect();
    assert_eq!(sorted(routes), sorted(strings(&ACTUAL_ROUTES)));
}

#[test]
fn the_lists_people_see_keep_their_order() {
    ensure_builtin_providers_registered();
    // The chat inventory sorts by label, setup routes by display name.
    let inventory = crate::agent::tooling::connections::legacy_local_agent_inventory::local_agents();
    assert!(inventory.iter().map(|a| a.label.to_lowercase()).is_sorted());
    let data = bundled_command_ids();
    let agents: Vec<&str> = inventory.iter().map(|a| a.id).filter(|id| !data.contains(id)).collect();
    assert_eq!(agents, ACTUAL_LOCAL_AGENTS);
    let routes: Vec<&str> = crate::platform::local_agent_setup::routes()
        .iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(routes, ACTUAL_ROUTES);
}

const ACTUAL_SPECS: [&str; 9] = [
    "puppyone-agent", "codex", "claude", "opencode", "pi", "github-copilot", "cursor", "hermes", "workbuddy",
];
const ACTUAL_INSTALLATIONS: [&str; 8] = [
    "claude", "codex", "cursor", "hermes", "opencode", "pi", "workbuddy-china", "workbuddy-international",
];
const ACTUAL_TOOLS: [&str; 4] = ["claude", "codex", "cursor-agent", "opencode"];
const ACTUAL_ADAPTERS: [&str; 6] = ["claude", "codex", "cursor", "hermes", "opencode", "pi"];
const ACTUAL_HOOKS: [&str; 6] = ["claude", "codex", "cursor", "hermes", "opencode", "pi"];
const ACTUAL_LOCAL_AGENTS: [&str; 8] = [
    "claude", "codex", "cursor", "hermes", "opencode", "pi", "workbuddy-china", "workbuddy-international",
];
const ACTUAL_ROUTES: [&str; 8] = [
    "claude", "codex", "cursor", "hermes", "opencode", "pi", "workbuddy-china", "workbuddy-international",
];
