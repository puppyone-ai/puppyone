use super::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn absolute_paths_become_workspace_relative() {
    assert_eq!(
        normalize_agent_workspace_event_path("/w", "/w/a/b.md").as_deref(),
        Some("a/b.md")
    );
    assert_eq!(
        normalize_agent_workspace_event_path("/w", "a/../b.md").as_deref(),
        Some("b.md")
    );
    assert_eq!(
        normalize_agent_workspace_event_path("/w", "/other/b.md"),
        None
    );
    assert_eq!(normalize_agent_workspace_event_path("/w", "/w"), None);
    let event = json!({"type": "tool.completed", "payload": {
        "path": "/w/a.md", "label": "Edit /w/a.md and /etc/passwd", "input": {"file_path": "/etc/passwd"},
    }});
    let normalized = normalize_agent_event_workspace_paths(&event, "/w");
    assert_eq!(normalized["payload"]["path"], "a.md");
    assert_eq!(normalized["payload"]["label"], "Edit a.md and passwd");
    assert!(normalized["payload"]["input"].get("file_path").is_none());
}
