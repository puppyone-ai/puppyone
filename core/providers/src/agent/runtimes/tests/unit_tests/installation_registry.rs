//! The installation registry lists every terminal product in catalog order.
use core::prelude::v1::test;

#[test]
fn registry_order_is_canonical_and_includes_every_terminal_product() {
    crate::install();
    let ids: Vec<_> = crate::agent::tooling::installation::installation_registry::DEFAULT_LOCAL_AGENT_INSTALLATION_REGISTRY
        .iter()
        .map(|d| d.id.as_str())
        .collect();
    assert_eq!(
        ids,
        // Catalog order: the Provider registry's bundle order.
        [
            "codex",
            "claude",
            "opencode",
            "pi",
            "cursor",
            "hermes",
            "workbuddy-china",
            "workbuddy-international",
        ]
    );
    for entry in crate::agent::tooling::connections::legacy_local_agent_inventory::local_agents() {
        assert!(ids.contains(&entry.id));
    }
}
