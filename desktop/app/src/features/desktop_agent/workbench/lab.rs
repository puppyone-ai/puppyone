//! The pixel lab's History (`FixtureHistory` in
//! `tools/reference-workbench-entry.tsx`): four runtimes, five sessions;
//! Codex has another page, so "Load more" shows.
use crate::agent::contract::dto::{
    CatalogCoverage, RuntimeCatalogEntry, SessionDiscovery, SessionMetadata,
};
use crate::features::chat_session::{
    ConversationHistorySource, ConversationHistoryState, HistoryBrowser,
};
use po_client::features::chat_session::NativeScanContinuation;
use crate::wake::Wake;
use gpui::{App, AppContext as _, Entity, Window};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

/// The History browser over the reference sessions (none unless
/// `populated`).
pub fn lab_history_browser(
    populated: bool,
    enabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> Entity<HistoryBrowser> {
    let source: Rc<dyn ConversationHistorySource> = Rc::new(LabHistorySource::new(populated));
    cx.new(|cx| HistoryBrowser::new(source, enabled, window, cx))
}

struct LabHistorySource {
    state: RefCell<ConversationHistoryState>,
    watchers: RefCell<Vec<Wake>>,
}

impl LabHistorySource {
    fn new(populated: bool) -> Self {
        const NOW: i64 = 1_800_000_000_000;
        let runtime_defs = [
            ("codex", "Codex", "codex"),
            ("claude", "Claude Code", "claude"),
            ("pi", "Pi", "pi"),
            ("opencode-native", "OpenCode", "opencode"),
        ];
        let descriptor = |id: &str, label: &str, icon: &str| {
            json!({
                "id": id,
                "displayName": label,
                "iconKey": icon,
                "ownership": { "session": "runtime" },
            })
        };
        let runtimes: Vec<RuntimeCatalogEntry> = runtime_defs
            .iter()
            .map(|(id, label, icon)| {
                serde_json::from_value(json!({
                    "descriptor": descriptor(id, label, icon),
                    "readiness": { "runtimeId": id, "status": "ready", "code": "READY", "selectable": true },
                }))
                .expect("lab runtime")
            })
            .collect();
        let make_session = |idx: usize, rid: &str, title: &str, age: i64| -> SessionMetadata {
            let (_, label, icon) = runtime_defs
                .iter()
                .find(|(id, _, _)| *id == rid)
                .copied()
                .unwrap_or((rid, rid, rid));
            serde_json::from_value(json!({
                "id": format!("history-{idx}"),
                "title": title,
                "runtimeId": rid,
                "runtime": descriptor(rid, label, icon),
                "workspaceRoot": "/reference/project",
                "updatedAt": crate::clock::iso_string(NOW - age),
            }))
            .expect("lab session")
        };
        let sessions = if populated {
            vec![
                make_session(
                    0,
                    "codex",
                    "Make the terminal colours follow the theme",
                    5 * 60_000,
                ),
                make_session(
                    1,
                    "claude",
                    "Refactor the workbench split constraints",
                    2 * 3_600_000,
                ),
                make_session(2, "codex", "Port the approval dock to GPUI", 26 * 3_600_000),
                make_session(
                    3,
                    "pi",
                    "Investigate the flaky terminal resize test after the PTY host moved",
                    3 * 86_400_000,
                ),
                make_session(
                    4,
                    "opencode-native",
                    "Audit markdown table rendering",
                    9 * 86_400_000,
                ),
            ]
        } else {
            Vec::new()
        };
        let sources: Vec<(String, SessionDiscovery)> = runtime_defs
            .iter()
            .map(|(id, _, _)| {
                let more = *id == "codex";
                let disc: SessionDiscovery = serde_json::from_value(json!({
                    "runtimeId": id,
                    "status": if more { "partial" } else { "complete" },
                    "coverage": if more { "partial" } else { "complete" },
                    "nextCursor": more.then_some("page-2"),
                    "scanId": more.then_some("scan-1"),
                }))
                .expect("lab discovery");
                ((*id).to_owned(), disc)
            })
            .collect();
        let next_cursors = vec![(
            "codex".to_owned(),
            NativeScanContinuation {
                cursor: "page-2".into(),
                scan_id: "scan-1".into(),
            },
        )];
        let catalog_coverage: CatalogCoverage =
            serde_json::from_value(json!({ "truncated": false })).expect("coverage");
        Self {
            state: RefCell::new(ConversationHistoryState {
                sessions,
                runtimes,
                loading: false,
                loaded: true,
                refreshing: false,
                loading_more: false,
                next_cursors,
                catalog_next_cursor: None,
                sources,
                catalog_coverage: Some(catalog_coverage),
                error: None,
            }),
            watchers: RefCell::default(),
        }
    }
}

impl ConversationHistorySource for LabHistorySource {
    fn snapshot(&self) -> ConversationHistoryState {
        self.state.borrow().clone()
    }

    fn activate(&self) {
        for w in self.watchers.borrow().iter() {
            w.notify();
        }
    }

    fn refresh(&self) {
        for w in self.watchers.borrow().iter() {
            w.notify();
        }
    }

    fn watch(&self, wake: Wake) -> Box<dyn FnOnce()> {
        self.watchers.borrow_mut().push(wake);
        Box::new(|| {})
    }
}
