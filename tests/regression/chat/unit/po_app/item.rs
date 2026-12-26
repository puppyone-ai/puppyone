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
fn remote_restore_never_presents_a_new_chat_during_loading_or_failure() {
    use crate::agent::contract::session_port::{
        MachineCapabilities, SessionBindingMode, SessionDiagnostic,
    };
    use crate::features::chat_session::{
        AgentRouting, ChatPolicy, UnifiedSessionState, agent_state, chat_view,
        presentation::{show_chat_dock, tab_presentation},
    };
    let mut snapshot = UnifiedSessionState {
        capabilities: MachineCapabilities::remote_computer(vec![]),
        session_id: Some("saved".into()),
        binding_mode: SessionBindingMode::Restoring {
            session_id: "saved".into(),
            expected_runtime_id: None,
        },
        runs_empty: true,
        loading: true,
        ..Default::default()
    };
    let policy = ChatPolicy {
        hidden_runtime_ids: &[],
        presented: true,
        pending_connection_model: None,
        compute: None,
        payments: false,
        compute_access_prompt: false,
        routing: &AgentRouting::default(),
    };
    let read = |snapshot: &UnifiedSessionState| {
        let view = chat_view(
            snapshot,
            &agent_state(snapshot, Default::default),
            &policy,
            true,
        );
        let tab = present_agent_chat_workbench_item(&tab_presentation(snapshot, &view), "Agent");
        (view, tab)
    };
    let (loading, tab) = read(&snapshot);
    assert!(!show_chat_dock(&snapshot, &loading));
    assert!(loading.startup_loading && !loading.show_ready_empty_state);
    assert_eq!(tab.status, ItemStatus::Starting);
    assert!(!tab.own_title && tab.icon_key.is_none());
    snapshot.loading = false;
    snapshot.diagnostic = Some(SessionDiagnostic {
        blocking: true,
        retryable: true,
        ..Default::default()
    });
    let (failed, tab) = read(&snapshot);
    assert!(!show_chat_dock(&snapshot, &failed));
    assert!(!failed.startup_loading && failed.show_status && !failed.show_ready_empty_state);
    assert_eq!(tab.status, ItemStatus::Error);
    snapshot.diagnostic = None;
    snapshot.binding_mode = SessionBindingMode::BoundSaved {
        session_id: "saved".into(),
        runtime_id: "codex".into(),
    };
    snapshot.selected_provider_id = Some("codex".into());
    snapshot.record_title = Some("Saved conversation".into());
    snapshot.runs_empty = false;
    let (ready, tab) = read(&snapshot);
    assert!(show_chat_dock(&snapshot, &ready));
    assert!(!ready.startup_loading && !ready.show_ready_empty_state);
    assert_eq!(tab.title, "Saved conversation");
    assert_eq!(tab.icon_key.as_deref(), Some("codex"));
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
