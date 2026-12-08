//! The Cloud's History (`CloudAgentHistory`): the hosted target's shared
//! session catalog together with the personal Agents' sessions kept on this
//! computer — where the Cloud keeps its conversations — as History rows;
//! never transcripts.
use super::controller::{Hub, LABEL};
use super::port::{HOSTED_ICON_KEY, HOSTED_RUNTIME_ID, map_session};
use crate::agent::contract::dto::RuntimeDescriptor;
use crate::agent::contract::session_port::SessionSummary;
use crate::features::chat_session::{
    ConversationHistorySource, ConversationHistoryState, HistoryLoad, history_row, history_state,
};
use crate::features::session_ports::cloud_byo::{cli_icon_key, cli_label};
use crate::wake::Wake;
use std::sync::Arc;

/// The hosted target's History.
pub struct HostedHistory(pub Arc<Hub>);

impl ConversationHistorySource for HostedHistory {
    fn snapshot(&self) -> ConversationHistoryState {
        hosted_history(&self.0)
    }
    /// `useEffect(() => void workbench.refreshHistory())`.
    fn activate(&self) {
        self.0.refresh_history();
    }
    fn refresh(&self) {
        self.0.refresh_history();
    }
    fn watch(&self, wake: Wake) -> Box<dyn FnOnce()> {
        let id = self.0.watch_history(wake);
        let hub = self.0.clone();
        Box::new(move || hub.unwatch(id))
    }
}

fn hosted_history(hub: &Hub) -> ConversationHistoryState {
    let history = hub.history();
    let hosted = RuntimeDescriptor {
        id: HOSTED_RUNTIME_ID.into(),
        display_name: LABEL.into(),
        icon_key: Some(HOSTED_ICON_KEY.into()),
        ..RuntimeDescriptor::default()
    };
    let mut rows: Vec<_> = history
        .sessions
        .iter()
        .cloned()
        .map(|session| history_row(&map_session(session), hosted.clone()))
        .collect();
    for byo in crate::features::session_ports::list_byo_sessions(hub.dir(), hub.storage()) {
        if rows.iter().any(|row| row.id == byo.session_id) {
            continue;
        }
        let summary = SessionSummary {
            id: byo.session_id.clone(),
            title: Some(byo.title),
            provider_id: Some(byo.runtime_id.clone()),
            updated_at: byo.updated_at,
            ..SessionSummary::default()
        };
        let runtime = RuntimeDescriptor {
            id: byo.runtime_id,
            display_name: cli_label(byo.cli).into(),
            icon_key: Some(cli_icon_key(byo.cli).into()),
            ..RuntimeDescriptor::default()
        };
        let mut row = history_row(&summary, runtime);
        row.provider_session_id = byo.provider_session_id.or(Some(byo.session_id));
        row.created_at = byo.created_at;
        row.terminal_state = Some(byo.terminal_state);
        rows.push(row);
    }
    history_state(
        HOSTED_RUNTIME_ID,
        rows,
        history.sessions.len(),
        HistoryLoad {
            loading: history.loading,
            loaded: history.loaded,
            error: history.error,
        },
    )
}
