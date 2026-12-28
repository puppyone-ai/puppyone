use super::*;
use core::prelude::v1::test;

/// WorkBuddy as the app registers it: a product reached only through its
/// two channels. Core has no provider registry of its own, so its tests
/// bring the one entry these rules read without replacing unrelated
/// providers registered by parallel tests.
fn registered() {
    use crate::agent::contract::provider_catalog::{
        ChatRecipeVariant, ProviderId, ProviderSpec, register_provider,
    };
    use std::borrow::Cow;
    let channel = |id: &'static str| ChatRecipeVariant {
        runtime_id: Cow::Borrowed(id),
        local_agent_id: Cow::Borrowed(id),
        label: Cow::Borrowed(id),
    };
    register_provider(ProviderSpec {
        id: ProviderId::new("workbuddy"),
        chat_variants: Cow::Owned(vec![
            channel("workbuddy-china"),
            channel("workbuddy-international"),
        ]),
        ..ProviderSpec::default()
    });
}

#[test]
fn parses_versions_and_migrates_only_the_legacy_route() {
    registered();
    let v2 = r#"{"version":2,"selectedRuntimeId":"codex","routes":{"codex":{"modelId":" gpt-5 ","effort":"high"},"BAD":{"modelId":"x"},"pi":{}}}"#;
    let parsed = AgentRoutingPreferences::parse(Some(v2), None, None);
    assert_eq!(parsed.selected_runtime_id.as_deref(), Some("codex"));
    assert_eq!(parsed.routes.len(), 1);
    assert_eq!(parsed.routes["codex"].model_id.as_deref(), Some("gpt-5"));
    let v1 =
        r#"{"version":1,"selectedRuntimeId":"codex","routes":{"claude":{"modelId":"sonnet"}}}"#;
    let parsed = AgentRoutingPreferences::parse(Some(v1), None, None);
    assert_eq!(parsed.selected_runtime_id, None);
    assert_eq!(parsed.routes["claude"].model_id.as_deref(), Some("sonnet"));
    let legacy = AgentRoutingPreferences::parse(None, Some("codex"), Some("gpt-5"));
    assert_eq!(legacy.selected_runtime_id, None);
    assert_eq!(legacy.routes["codex"].model_id.as_deref(), Some("gpt-5"));
    assert_eq!(
        AgentRoutingPreferences::parse(None, Some("workbuddy"), Some("m"))
            .routes
            .len(),
        0
    );
}

/// `restores only a validated last-selected Agent id`.
#[test]
fn only_a_valid_runtime_id_is_restored_as_the_selection() {
    registered();
    let stored = |id: &str| {
        let v2 = serde_json::json!({ "version": 2, "selectedRuntimeId": id, "routes": {} });
        AgentRoutingPreferences::parse(Some(&v2.to_string()), None, None).selected_runtime_id
    };
    assert_eq!(stored("codex").as_deref(), Some("codex"));
    for invalid in ["../../not-a-runtime", "Codex", "x", "workbuddy", ""] {
        assert_eq!(stored(invalid), None, "{invalid}");
    }
    assert_eq!(AgentRoutingPreferences::default().selected_runtime_id, None);
}

/// `keeps Provider, Model, Variant, Effort and Mode scoped to one Agent
/// runtime`.
#[test]
fn a_route_change_stays_with_its_own_runtime() {
    registered();
    let stored = serde_json::json!({ "version": 2, "selectedRuntimeId": "puppyone-agent", "routes": {
        "puppyone-agent": { "providerId": "openai", "modelId": "openai/gpt-5", "variant": "fast", "mode": "build" },
        "codex": { "modelId": "gpt-5.6", "effort": "high" },
    }});
    let initial = AgentRoutingPreferences::parse(Some(&stored.to_string()), None, None);
    let updated = initial.update_route(
        "codex",
        &AgentRoutePatch {
            model_id: Some(Some("gpt-5.6-terra".into())),
            effort: Some(Some("xhigh".into())),
            ..Default::default()
        },
    );
    assert_eq!(
        updated.routes["puppyone-agent"],
        initial.routes["puppyone-agent"]
    );
    assert_eq!(
        updated.routes["codex"].model_id.as_deref(),
        Some("gpt-5.6-terra")
    );
    assert_eq!(updated.routes["codex"].effort.as_deref(), Some("xhigh"));
    assert_eq!(
        updated.selected_runtime_id.as_deref(),
        Some("puppyone-agent")
    );
}

/// `clears the channel-ambiguous legacy WorkBuddy route`.
#[test]
fn the_ambiguous_legacy_workbuddy_route_is_cleared() {
    registered();
    let stored = r#"{"version":2,"selectedRuntimeId":"workbuddy","routes":{"workbuddy":{"modelId":"auto"}}}"#;
    let parsed = AgentRoutingPreferences::parse(Some(stored), None, None);
    assert_eq!(parsed.selected_runtime_id, None);
    assert!(parsed.routes.is_empty());
}

#[test]
fn routes_follow_the_selected_runtime_and_empty_routes_are_dropped() {
    registered();
    let preferences = AgentRoutingPreferences::default().select_runtime(Some("codex"));
    let next = preferences.set_preferred_route(&AgentRoutePatch {
        model_id: Some(Some("gpt-5".into())),
        effort: Some(Some("high".into())),
        ..Default::default()
    });
    assert_eq!(next.preferred_route().effort.as_deref(), Some("high"));
    let cleared =
        next.set_preferred_route(&AgentRoutePatch::replacing(&AgentRoutePreference::default()));
    assert!(cleared.routes.is_empty());
    assert_eq!(
        AgentRoutingPreferences::default().set_preferred_route(&AgentRoutePatch::default()),
        AgentRoutingPreferences::default()
    );
    assert_eq!(
        preferences
            .select_runtime(Some("workbuddy"))
            .selected_runtime_id,
        None
    );
}
