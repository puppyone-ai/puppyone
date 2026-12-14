//! The built-in data-defined ACP products shipped in `assets/agents/acp/`.
use super::*;
use core::prelude::v1::test;

#[test]
fn every_built_in_entry_has_an_agent_json_and_is_reachable_as_an_asset() {
    for agent in builtin_acp_agents() {
        let json = agent.agent_json().expect("agent.json");
        let value: serde_json::Value = serde_json::from_str(json).expect("valid JSON");
        assert!(value["name"].is_string(), "{}", agent.id);
        for (name, bytes) in agent.files {
            let path = format!("{}/{name}", agent.asset_dir());
            assert_eq!(asset(&path), Some(*bytes), "{path}");
        }
    }
    let mut ids: Vec<_> = builtin_acp_agents().iter().map(|a| a.id).collect();
    let sorted = {
        let mut s = ids.clone();
        s.sort_unstable();
        s
    };
    assert_eq!(ids, sorted, "entries load in directory-name order");
    ids.dedup();
    assert_eq!(ids.len(), builtin_acp_agents().len());
    assert_eq!(asset("agents/acp/nobody/agent.json"), None);
    assert_eq!(asset("agents/codex.svg"), None);
}
