use super::*;
use po_contracts::agent::contract::session_port::SessionSummary;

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
