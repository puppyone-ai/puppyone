//! `CloudAgentHistory` as a History browser's source: the hosted target's
//! shared locators, adapted to the browser's state; never transcripts.
use crate::agent::contract::dto::{RuntimeDescriptor, SessionDiscovery, SessionMetadata};
use crate::features::chat_session::{ConversationHistorySource, ConversationHistoryState};
use crate::features::cloud::agent_compute::{cli_icon_key, cli_label};
use crate::features::session_ports::{HOSTED_AGENT_LABEL as LABEL, Hub};
use crate::localization::t as tr;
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

/// `CloudAgentHistory`: server locators + locally catalogued Personal BYO
/// sessions, adapted to the shared History browser; never reads transcripts.
fn hosted_history(hub: &Hub) -> ConversationHistoryState {
    let history = hub.history();
    let mut sessions: Vec<SessionMetadata> = history
        .sessions
        .iter()
        .map(|session| {
            let title = session
                .title
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| tr("agent.header.newChat").to_string());
            SessionMetadata {
                id: session.id.clone(),
                provider: "cloud-pi".into(),
                runtime_id: Some("cloud-pi".into()),
                runtime: Some(RuntimeDescriptor {
                    id: "cloud-pi".into(),
                    display_name: LABEL.into(),
                    icon_key: Some("puppyone-agent".into()),
                    ..RuntimeDescriptor::default()
                }),
                provider_session_id: Some(session.id.clone()),
                title,
                created_at: session.updated_at.clone(),
                updated_at: session.updated_at.clone(),
                terminal_state: Some("idle".into()),
                ..SessionMetadata::default()
            }
        })
        .collect();
    for byo in crate::features::session_ports::list_byo_sessions(hub.dir(), hub.storage()) {
        if sessions
            .iter()
            .any(|existing| existing.id == byo.session_id)
        {
            continue;
        }
        let title = if byo.title.trim().is_empty() {
            tr("agent.header.newChat").to_string()
        } else {
            byo.title
        };
        sessions.push(SessionMetadata {
            id: byo.session_id.clone(),
            provider: byo.runtime_id.clone(),
            runtime_id: Some(byo.runtime_id.clone()),
            runtime: Some(RuntimeDescriptor {
                id: byo.runtime_id,
                display_name: cli_label(byo.cli).into(),
                icon_key: Some(cli_icon_key(byo.cli).into()),
                ..RuntimeDescriptor::default()
            }),
            provider_session_id: byo.provider_session_id.or(Some(byo.session_id)),
            title,
            created_at: byo.created_at,
            updated_at: byo.updated_at,
            terminal_state: Some(byo.terminal_state),
            ..SessionMetadata::default()
        });
    }
    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    let status = if history.error.is_some() {
        "failed"
    } else if history.loaded {
        "complete"
    } else {
        "not-requested"
    };
    ConversationHistoryState {
        sources: vec![(
            "cloud-pi".into(),
            SessionDiscovery {
                runtime_id: Some("cloud-pi".into()),
                status: status.into(),
                coverage: Some(
                    if history.sessions.len() < 200 {
                        "complete"
                    } else {
                        "unknown"
                    }
                    .into(),
                ),
                indexed: sessions.len() as i64,
                ..SessionDiscovery::default()
            },
        )],
        sessions,
        loading: !history.loaded && history.loading,
        loaded: history.loaded || history.error.is_some(),
        refreshing: history.loaded && history.loading,
        error: history.error,
        ..Default::default()
    }
}
