//! The Cloud's History (`CloudAgentHistory`): the hosted target's shared
//! session catalog — where the Cloud keeps its conversations — as History rows;
//! never transcripts.
use super::controller::{Hub, LABEL};
use super::port::{HOSTED_ICON_KEY, HOSTED_RUNTIME_ID, map_session};
use crate::agent::contract::dto::RuntimeDescriptor;
use crate::features::chat_session::{
    ConversationHistorySource, ConversationHistoryState, HistoryLoad, history_row, history_state,
};
use crate::wake::Wake;
use crate::workspace::cloud::agent::Session;
use std::sync::Arc;

/// One row of a computer's hosted chat list.
#[derive(Clone, Debug)]
pub enum ComputerChat {
    /// A Puppyone Agent conversation from the Cloud's session catalog.
    Hosted(Session),
}

impl ComputerChat {
    pub fn id(&self) -> &str {
        match self {
            Self::Hosted(session) => &session.id,
        }
    }

    /// RFC 3339; the list sorts on it as written, like the History rows.
    pub fn updated_at(&self) -> &str {
        match self {
            Self::Hosted(session) => &session.updated_at,
        }
    }
}

/// The Hub's hosted history (as [`Hub::refresh_history`] last read it),
/// newest first. Reads no network.
pub fn computer_chats(hub: &Hub) -> Vec<ComputerChat> {
    let mut rows: Vec<ComputerChat> = hub
        .history()
        .sessions
        .into_iter()
        .map(ComputerChat::Hosted)
        .collect();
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
    let rows = computer_chats(hub)
        .into_iter()
        .map(|ComputerChat::Hosted(session)| history_row(&map_session(session), hosted.clone()))
        .collect();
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
