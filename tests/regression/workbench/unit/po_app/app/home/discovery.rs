use super::*;
use crate::agent::contract::runtime::Runtime;
use core::prelude::v1::test;

fn inst(runtime: Runtime, id: &'static str, label: &str) -> Installation {
    Installation {
        runtime,
        id,
        label: label.into(),
        executable: PathBuf::from(format!("/usr/bin/{id}")),
        chat: true,
    }
}

#[test]
fn local_agents_follow_recipe_order_hide_bundled_and_mark_connected() {
    let installations = vec![
        Installation {
            runtime: Runtime::PUPPYONE,
            id: crate::agent::contract::local_installation::BUILT_IN_AGENT_ID,
            label: crate::agent::contract::local_installation::BUILT_IN_AGENT_LABEL.into(),
            executable: PathBuf::new(),
            chat: true,
        },
        inst(Runtime::from_static("cursor"), "cursor", "Cursor"),
        inst(Runtime::from_static("opencode"), "opencode", "OpenCode"),
        inst(Runtime::from_static("claude"), "claude", "Claude Code"),
    ];
    let enrolled = HashSet::from(["claude".to_owned(), "opencode".to_owned()]);
    let hidden = vec!["cursor".to_owned()];
    let resolved = resolve_local_agents(&installations, &enrolled, &hidden);
    assert_eq!(
        resolved,
        vec![
            HomepageLocalAgent {
                runtime_id: "claude".into(),
                label: "Claude Code".into(),
                icon_key: "claude".into(),
                connected: true,
            },
            HomepageLocalAgent {
                runtime_id: "opencode-native".into(),
                label: "OpenCode".into(),
                icon_key: "opencode".into(),
                connected: true,
            },
        ]
    );
}

#[test]
fn newer_iso_timestamp_keeps_latest_valid_activity() {
    assert_eq!(
        newer_iso_timestamp(Some("2026-11-15T08:00:00Z"), Some("2026-11-15T09:30:00Z")).as_deref(),
        Some("2026-11-15T09:30:00Z")
    );
    assert_eq!(
        newer_iso_timestamp(Some("2026-11-15T09:30:00Z"), Some("not-a-date")).as_deref(),
        Some("2026-11-15T09:30:00Z")
    );
}
