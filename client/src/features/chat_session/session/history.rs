//! History through the interface.
//!
//! Every machine lists its conversations itself
//! ([`AgentSessionPort::list_sessions`]) and keeps them where it likes: this
//! computer in its runtimes' own session stores (the local port's history
//! controller), the Cloud in its hosted catalog and the personal Agents'
//! session files (the hosted port's history). What every History shares is
//! here: a listed session as one row of the History browser, the browser's
//! state over those rows, and [`PortHistory`] — the History of a machine
//! that keeps no catalog on this computer (another computer), read from its
//! port alone.
use crate::agent::contract::dto::{RuntimeDescriptor, SessionDiscovery, SessionMetadata};
use crate::agent::contract::session_port::{AgentSessionPort, ProviderCapability, SessionSummary};
use crate::features::chat_session::{ConversationHistorySource, ConversationHistoryState};
use crate::localization::t as tr;
use crate::wake::Wake;
use std::sync::{Arc, Mutex};

/// How many conversations a History asks a machine for; a list this long
/// may not be all of them.
pub const HISTORY_LIMIT: usize = 200;

/// Where a History's list stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryLoad {
    pub loading: bool,
    /// The list was read at least once.
    pub loaded: bool,
    /// Why the last read failed.
    pub error: Option<String>,
}

/// `summary` as a row of the History browser, run by `runtime`.
pub fn history_row(summary: &SessionSummary, runtime: RuntimeDescriptor) -> SessionMetadata {
    let title = summary
        .title
        .clone()
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| tr("agent.header.newChat").to_string());
    SessionMetadata {
        id: summary.id.clone(),
        provider: runtime.id.clone(),
        runtime_id: Some(runtime.id.clone()),
        provider_session_id: Some(summary.id.clone()),
        title,
        created_at: summary.updated_at.clone(),
        updated_at: summary.updated_at.clone(),
        terminal_state: Some("idle".into()),
        runtime: Some(runtime),
        ..SessionMetadata::default()
    }
}

/// The History browser's state: `rows` newest first, all from one source
/// (`source`), which listed `listed` conversations.
pub fn history_state(
    source: &str,
    mut rows: Vec<SessionMetadata>,
    listed: usize,
    load: HistoryLoad,
) -> ConversationHistoryState {
    rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    let status = if load.error.is_some() {
        "failed"
    } else if load.loaded {
        "complete"
    } else {
        "not-requested"
    };
    let coverage = if listed < HISTORY_LIMIT {
        "complete"
    } else {
        "unknown"
    };
    ConversationHistoryState {
        sources: vec![(
            source.to_owned(),
            SessionDiscovery {
                runtime_id: Some(source.to_owned()),
                status: status.into(),
                coverage: Some(coverage.into()),
                indexed: rows.len() as i64,
                ..SessionDiscovery::default()
            },
        )],
        sessions: rows,
        loading: !load.loaded && load.loading,
        loaded: load.loaded || load.error.is_some(),
        refreshing: load.loaded && load.loading,
        error: load.error,
        ..Default::default()
    }
}

/// A machine's conversations as its port lists them, read again on each
/// refresh.
pub struct PortHistory {
    port: Arc<dyn AgentSessionPort>,
    /// The History's one source, as the browser names it (the machine).
    source: String,
    shared: Arc<Mutex<Listed>>,
}

#[derive(Default)]
struct Listed {
    sessions: Vec<SessionSummary>,
    providers: Vec<ProviderCapability>,
    load: HistoryLoad,
    watchers: Vec<(u64, Wake)>,
    next_watcher: u64,
}

impl Listed {
    fn changed(&self) {
        for (_, wake) in &self.watchers {
            wake.notify();
        }
    }
}

/// The runtime of a conversation started with provider `id`.
fn runtime_of(id: Option<&str>, providers: &[ProviderCapability]) -> RuntimeDescriptor {
    // Installed products can change. History does not change with them.
    let provider = id.and_then(|id| providers.iter().find(|p| p.id == id));
    match provider {
        Some(provider) => RuntimeDescriptor {
            id: provider.id.clone(),
            display_name: provider.display_name.clone(),
            icon_key: provider.icon_key.clone(),
            ..RuntimeDescriptor::default()
        },
        None => RuntimeDescriptor {
            id: id.unwrap_or_default().to_owned(),
            display_name: id.unwrap_or_default().to_owned(),
            icon_key: id.map(str::to_owned),
            ..RuntimeDescriptor::default()
        },
    }
}

impl PortHistory {
    /// The History of the machine behind `port`, named `source`.
    pub fn new(port: Arc<dyn AgentSessionPort>, source: impl Into<String>) -> Self {
        Self {
            port,
            source: source.into(),
            shared: Arc::default(),
        }
    }

    /// Reads the list again, unless a read is under way.
    fn list(&self) {
        {
            let mut listed = self.shared.lock().unwrap();
            if listed.load.loading {
                return;
            }
            listed.load.loading = true;
            listed.changed();
        }
        let port = self.port.clone();
        let shared = self.shared.clone();
        let read = move || {
            let providers = port.capabilities().providers;
            let sessions = port.list_sessions(HISTORY_LIMIT);
            let mut listed = shared.lock().unwrap();
            listed.load.loading = false;
            listed.providers = providers;
            match sessions {
                Ok(sessions) => {
                    listed.sessions = sessions;
                    listed.load.loaded = true;
                    listed.load.error = None;
                }
                Err(error) => listed.load.error = Some(error.message),
            }
            listed.changed();
        };
        if self.port.calls_return_at_once() {
            read();
        } else {
            std::thread::spawn(read);
        }
    }
}

impl ConversationHistorySource for PortHistory {
    fn snapshot(&self) -> ConversationHistoryState {
        let listed = self.shared.lock().unwrap();
        let rows = listed
            .sessions
            .iter()
            .map(|s| history_row(s, runtime_of(s.provider_id.as_deref(), &listed.providers)))
            .collect();
        history_state(
            &self.source,
            rows,
            listed.sessions.len(),
            listed.load.clone(),
        )
    }

    fn activate(&self) {
        self.list();
    }

    fn refresh(&self) {
        self.list();
    }

    fn watch(&self, wake: Wake) -> Box<dyn FnOnce()> {
        let id = {
            let mut listed = self.shared.lock().unwrap();
            listed.next_watcher += 1;
            let id = listed.next_watcher;
            listed.watchers.push((id, wake));
            id
        };
        let shared = self.shared.clone();
        Box::new(move || shared.lock().unwrap().watchers.retain(|(w, _)| *w != id))
    }
}
