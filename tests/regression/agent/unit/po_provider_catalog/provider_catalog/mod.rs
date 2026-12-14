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
