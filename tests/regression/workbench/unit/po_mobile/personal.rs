use super::*;
use po_contracts::agent::contract::session_port::SessionSummary;

#[test]
fn project_order_and_membership_cross_the_bridge_without_rewriting_the_agent() {
    use po_contracts::agent::contract::chat_directory::{
        ChatProject, ProjectDirectory, ProjectKind,
    };
    let projects = ["notes", "source"]
        .map(|id| ChatProject {
            id: id.into(),
            name: "Work".into(),
            kind: ProjectKind::Workspace,
        })
        .to_vec();
    let sessions = ["source", "notes", "source"]
        .into_iter()
        .enumerate()
        .map(|(i, id)| SessionSummary {
            id: format!("c{i}"),
            project_id: Some(id.into()),
            provider_id: Some("claude".into()),
            ..Default::default()
        })
        .collect();
    let page = project_page(
        "device:one",
        ProjectDirectory {
            projects,
            sessions,
            ..Default::default()
        },
    );
    assert_eq!(page.projects[0].sessions, ["c1"]);
    assert_eq!(page.projects[1].sessions, ["c0", "c2"]);
    assert!(page.rows.iter().all(|row| row.agent_id == "claude"));
}

#[test]
fn directory_partitions_history_without_mistaking_incomplete_results_for_removals() {
    let mut rows: Vec<_> = (0..26)
        .map(|i| SessionSummary {
            id: format!("chat-{i}"),
            provider_id: Some("codex".into()),
            archived: i == 25,
            history_only: i >= 20,
            ..Default::default()
        })
        .collect();
    let page = directory_page("device:one", &rows, true);
    assert_eq!(page.rows.len(), 20);
    assert_eq!(page.history_only.len(), 5);
    assert!(page.complete);
    assert!(page.rows.iter().all(|row| row.computer_id == "device:one"));
    assert!(!directory_page("device:one", &rows, false).complete);
    rows[17].provider_id = None;
    assert!(!directory_page("device:one", &rows, true).complete);
}
