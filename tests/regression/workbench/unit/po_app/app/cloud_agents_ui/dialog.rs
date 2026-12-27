use super::*;
use core::prelude::v1::test;

#[test]
fn seats_wrap_in_equal_columns() {
    assert_eq!(columns(ROSTER_WIDTH).0, 4);
    let (count, tile) = columns(ROSTER_WIDTH);
    assert!((tile * count as f32 + TILE_GAP * (count - 1) as f32 - ROSTER_WIDTH).abs() < 0.01);
    assert_eq!(columns(100.).0, 1);
}

/// `agentRecency`: under a tile's name, "Working now" for the one at
/// work, else only how long ago it last worked, or that it has not.
#[test]
fn a_tile_says_only_when_its_agent_last_worked() {
    let now = 1_793_361_600; // 2026-10-30T12:00:00Z
    let tile = |active: bool, last: Option<&str>, known: bool| WorkspaceAgent {
        agent: po_client::cloud_access::workspace_agents::ConnectedAgent {
            id: "c1".into(),
            name: "Codex".into(),
            avatar: None,
            admission: Admission::SignIn,
            grant_id: "g1".into(),
            connected_at: String::new(),
            expires_at: None,
        },
        active,
        busy: active,
        last_active_at: last.map(str::to_owned),
        activity_known: known,
    };
    assert_eq!(
        recency(&tile(true, Some("2026-10-30T11:59:00Z"), true), now).as_deref(),
        Some("Working now")
    );
    assert_eq!(
        recency(&tile(false, Some("2026-10-30T10:00:00Z"), true), now).as_deref(),
        Some("2 hours ago")
    );
    assert_eq!(
        recency(&tile(false, None, true), now).as_deref(),
        Some("No recent work")
    );
    assert_eq!(recency(&tile(false, None, false), now), None);
}
