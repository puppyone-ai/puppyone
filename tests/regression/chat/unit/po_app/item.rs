use super::present_agent_chat_workbench_item;
use crate::features::agent_bench::ItemStatus;
use crate::features::chat_session::AgentChatTabPresentation;

fn presentation(status: &str, running: bool, runtime: Option<&str>) -> AgentChatTabPresentation {
    AgentChatTabPresentation {
        title: "Review".into(),
        runtime_label: runtime.map(str::to_string),
        runtime_icon_key: Some("codex".into()),
        session_id: Some("session-1".into()),
        status_code: status.into(),
        running,
        waiting: false,
    }
}

#[test]
fn the_item_snapshot_maps_status_and_labels_like_the_product() {
    let snapshot =
        present_agent_chat_workbench_item(&presentation("ready", false, Some("Codex")), "Agent");
    assert_eq!(snapshot.status, ItemStatus::Idle);
    assert_eq!(snapshot.detail.as_deref(), Some("Codex — ready"));
    assert_eq!(snapshot.accessible_label, "Review — Codex — ready");
    assert_eq!(snapshot.resource_id.as_deref(), Some("session-1"));
    let running =
        present_agent_chat_workbench_item(&presentation("needs-repair", true, None), "Agent");
    assert_eq!(running.status, ItemStatus::Running);
    assert_eq!(running.detail.as_deref(), Some("needs-repair"));
    assert_eq!(running.accessible_label, "Review — Agent — needs-repair");
    let checking =
        present_agent_chat_workbench_item(&presentation("checking", false, None), "Agent");
    assert_eq!(checking.status, ItemStatus::Starting);
    let repair =
        present_agent_chat_workbench_item(&presentation("needs-repair", false, None), "Agent");
    assert_eq!(repair.status, ItemStatus::Error);
}
