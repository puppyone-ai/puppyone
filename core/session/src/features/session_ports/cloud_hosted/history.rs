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
use crate::features::session_ports::cloud_byo::{ByoSessionSummary, cli_icon_key, cli_label};
use crate::wake::Wake;
use crate::workspace::cloud::agent::Session;
use std::collections::HashSet;
use std::sync::Arc;

/// One row of a computer's chat list.
#[derive(Clone, Debug)]
pub enum ComputerChat {
    /// A Puppyone Agent conversation from the Cloud's session catalog.
    Hosted(Session),
    /// A conversation with one of the user's own CLIs, kept on this device
    /// (and synced to the account's other devices).
    Byo(ByoSessionSummary),
}

impl ComputerChat {
    pub fn id(&self) -> &str {
        match self {
            Self::Hosted(session) => &session.id,
            Self::Byo(summary) => &summary.session_id,
        }
    }

    /// RFC 3339; the list sorts on it as written, like the History rows.
    pub fn updated_at(&self) -> &str {
        match self {
            Self::Hosted(session) => &session.updated_at,
            Self::Byo(summary) => &summary.updated_at,
        }
    }
}

/// Everything one computer's chat list shows: the Hub's hosted history (as
/// [`Hub::refresh_history`] last read it, with the own CLIs' chats synced in)
/// and the own CLIs' chats kept on this device. One row per id — a hosted
/// row wins — newest first. Reads no network.
pub fn computer_chats(hub: &Hub) -> Vec<ComputerChat> {
    let mut rows: Vec<ComputerChat> = hub
        .history()
        .sessions
        .into_iter()
        .map(ComputerChat::Hosted)
        .collect();
    let hosted: HashSet<String> = rows.iter().map(|row| row.id().to_owned()).collect();
    rows.extend(
        crate::features::session_ports::list_byo_sessions(hub.dir(), hub.storage())
            .into_iter()
            .filter(|byo| !hosted.contains(&byo.session_id))
            .map(ComputerChat::Byo),
    );
    rows.sort_by(|a, b| b.updated_at().cmp(a.updated_at()));
    rows
}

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
    let mut rows = Vec::new();
    for chat in computer_chats(hub) {
        let byo = match chat {
            ComputerChat::Hosted(session) => {
                rows.push(history_row(&map_session(session), hosted.clone()));
                continue;
            }
            ComputerChat::Byo(byo) => byo,
        };
        let summary = SessionSummary {
            id: byo.session_id.clone(),
            title: Some(byo.title),
            provider_id: Some(byo.runtime_id.clone()),
            updated_at: byo.updated_at,
            ..SessionSummary::default()
        };
        let runtime = RuntimeDescriptor {
            id: byo.runtime_id,
            display_name: cli_label(byo.cli),
            icon_key: Some(cli_icon_key(byo.cli)),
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
