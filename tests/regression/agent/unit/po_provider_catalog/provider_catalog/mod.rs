use super::*;
use po_contracts::agent::contract::provider_catalog::{
    all_providers, cloud_providers, lookup_provider,
};

#[test]
fn installs_all_builtin_and_acp_specs_without_engine() {
    install();
    let all = all_providers();
    assert!(all.len() >= 9, "expected >= 9 specs, got {}", all.len());
    assert!(lookup_provider("puppyone-agent").is_some());
    assert!(lookup_provider("codex").is_some());
    assert!(lookup_provider("claude").is_some());
    assert!(lookup_provider("copilot").is_some());
    assert!(lookup_provider("github-copilot").is_some());
    let cloud = cloud_providers();
    let cloud_ids: Vec<&str> = cloud.iter().map(|s| s.id.as_str()).collect();
    assert!(cloud_ids.contains(&"codex"));
    assert!(cloud_ids.contains(&"claude"));
    assert!(cloud_ids.contains(&"github-copilot"));
}

#[test]
fn presentation_aliases_are_unambiguous_and_do_not_register_agents() {
    install();
    for spec in mark_specs() {
        for key in spec.icon_keys() {
            assert_eq!(lookup_mark(key).unwrap().id, spec.id, "{key}");
        }
        assert!(!spec.brand.artwork(false).is_empty());
        assert!(!spec.brand.artwork(true).is_empty());
        assert!(spec.brand.navigation_scale() > 0.);
    }
    assert_eq!(
        lookup_mark(" HOSTED ").unwrap().id.as_str(),
        "puppyone-agent"
    );
    assert_eq!(
        lookup_mark("google-antigravity").unwrap().id.as_str(),
        "antigravity"
    );
    for key in ["hosted", "google-antigravity", "gemini-cli", "gemini"] {
        assert!(
            lookup_provider(key).is_none(),
            "{key} must remain presentation-only"
        );
    }
}

#[test]
fn codex_keeps_its_identity_and_uses_the_chatgpt_knot_on_every_surface() {
    let spec = codex::provider_spec();
    assert_eq!(spec.id.as_str(), "codex");
    assert_eq!(spec.display_name, "Codex");
    assert_eq!(spec.icon_key, "codex");
    let template = Some("agents/chatgpt-mark.svg");
    for dark in [false, true] {
        assert_eq!(spec.brand.navigation_svg(dark), template);
    }
    assert_eq!(spec.brand.launcher_svg.as_deref(), template);
    assert_eq!(spec.brand.brand_monochrome_svg.as_deref(), template);
    assert_eq!(spec.brand.artwork(false), "chatgpt-light.png");
    assert_eq!(spec.brand.artwork(true), "chatgpt-dark.png");
    assert_eq!(spec.brand_light_asset(), spec.brand.artwork(false));
    assert_eq!(spec.brand_dark_asset(), Some(spec.brand.artwork(true)));
}
