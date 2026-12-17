//! The installation registry lists every discoverable product in catalog order.
use core::prelude::v1::test;

#[test]
fn registry_order_is_canonical_and_includes_every_discoverable_product() {
    crate::install();
    let ids: Vec<_> = crate::agent::tooling::installation::installation_registry::DEFAULT_LOCAL_AGENT_INSTALLATION_REGISTRY
        .iter()
        .map(|d| d.id.as_str())
        .collect();
    // Code bundles come first, followed by data-defined local commands.
    let mut expected = vec![
        "codex",
        "claude",
        "opencode",
        "pi",
        "cursor",
        "hermes",
        "workbuddy-china",
        "workbuddy-international",
    ];
    expected.extend(
        po_provider_catalog::acp_specs::builtin_acp_products()
            .filter_map(|product| product.local_agent.map(|agent| agent.id)),
    );
    assert_eq!(ids, expected);
    for entry in crate::agent::tooling::connections::legacy_local_agent_inventory::local_agents() {
        assert!(ids.contains(&entry.id));
    }
}
