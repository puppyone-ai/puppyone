use super::*;
use core::prelude::v1::test;

#[test]
fn hub_and_spoke_agents_resolve_brand_artwork_and_spoke_bounds() {
    crate::ui::agent_brands::unit_tests::register_ui_test_providers();
    for agent in AGENTS.iter().chain(SPOKE_AGENTS.iter()) {
        assert!(
            agent_brands::get(agent.id).is_some(),
            "unknown brand `{}`",
            agent.id
        );
    }
    assert_eq!(
        agent_brands::get("cursor")
            .and_then(|b| b.dark.map(|d| d.into_owned()))
            .as_deref(),
        Some("cursor-dark.svg")
    );
    for agent in SPOKE_AGENTS {
        let to = agent.radius - agent.size / 2. - SPOKE_GAP;
        assert!(
            SPOKE_FROM < to && to < agent.radius - agent.size / 2.,
            "spoke for `{}` must clear both the pile and the Agent border",
            agent.id
        );
    }
}
