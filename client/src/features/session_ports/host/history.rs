//! Channel 1 conversation history source implementing
//! [`ConversationHistorySource`] directly over [`AgentClient`].
use super::client::AgentClient;
use crate::agent::contract::dto::{
    RuntimeCatalogEntry, RuntimeDescriptor, RuntimeReadiness, SessionMetadata,
};
use crate::agent::contract::session_port::AgentSessionPort;
use crate::features::chat_session::{ConversationHistorySource, ConversationHistoryState};
use crate::wake::Wake;
use crate::workspace::hosts::remote::runtime;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const DEFAULT_HISTORY_LIMIT: usize = 50;

struct Inner {
    client: AgentClient,
    workspace_root: String,
    state: Mutex<ConversationHistoryState>,
    active: AtomicBool,
    watchers: Mutex<Vec<(u64, Wake)>>,
    next_watcher: AtomicU64,
}

impl Inner {
    fn notify(&self) {
        let watchers: Vec<Wake> = self
            .watchers
            .lock()
            .unwrap()
            .iter()
            .map(|(_, w)| w.clone())
            .collect();
        for wake in watchers {
            wake.notify();
        }
    }
}

/// Project-scoped conversation history backed directly by Channel 1
/// (`list_sessions` + `capabilities`), replacing the legacy
/// `ConversationHistoryController`.
#[derive(Clone)]
pub struct ServerHistorySource {
    inner: Arc<Inner>,
}

impl ServerHistorySource {
    pub fn new(client: AgentClient, workspace_root: String) -> Self {
        Self {
            inner: Arc::new(Inner {
                client,
                workspace_root,
                state: Mutex::default(),
                active: AtomicBool::new(false),
                watchers: Mutex::default(),
                next_watcher: AtomicU64::new(1),
            }),
        }
    }

    fn fetch_async(&self, is_refresh: bool) {
        {
            let mut state = self.inner.state.lock().unwrap();
            if is_refresh {
                state.refreshing = true;
            } else if !state.loaded {
                state.loading = true;
            }
            state.error = None;
        }
        self.inner.notify();
        let inner = self.inner.clone();
        runtime().spawn(async move {
            let client = inner.client.clone();
            let root = inner.workspace_root.clone();
            let result = tokio::task::spawn_blocking(move || {
                let caps = client.capabilities();
                let sessions = client.list_sessions(DEFAULT_HISTORY_LIMIT)?;
                Ok::<_, crate::agent::contract::session_port::SessionPortError>((caps, sessions))
            })
            .await;
            match result {
                Ok(Ok((caps, summaries))) => {
                    let runtimes: Vec<RuntimeCatalogEntry> = caps
                        .providers
                        .iter()
                        .map(|p| RuntimeCatalogEntry {
                            descriptor: RuntimeDescriptor {
                                id: p.id.clone(),
                                display_name: p.display_name.clone(),
                                icon_key: p.icon_key.clone(),
                                ..RuntimeDescriptor::default()
                            },
                            readiness: RuntimeReadiness {
                                runtime_id: Some(p.id.clone()),
                                provider: p.id.clone(),
                                status: "ready".into(),
                                code: "READY".into(),
                                selectable: Some(true),
                                ..RuntimeReadiness::default()
                            },
                        })
                        .collect();
                    let sessions: Vec<SessionMetadata> = summaries
                        .into_iter()
                        .filter(|s| !s.archived)
                        .map(|s| SessionMetadata {
                            id: s.id,
                            runtime_id: s.provider_id.clone(),
                            provider: s.provider_id.unwrap_or_default(),
                            workspace_root: root.clone(),
                            title: s.title.unwrap_or_default(),
                            updated_at: s.updated_at,
                            ..SessionMetadata::default()
                        })
                        .collect();
                    let mut state = inner.state.lock().unwrap();
                    state.sessions = sessions;
                    state.runtimes = runtimes;
                    state.loading = false;
                    state.refreshing = false;
                    state.loaded = true;
                    state.error = None;
                }
                Ok(Err(err)) => {
                    let mut state = inner.state.lock().unwrap();
                    state.loading = false;
                    state.refreshing = false;
                    state.error = Some(err.message);
                }
                Err(err) => {
                    let mut state = inner.state.lock().unwrap();
                    state.loading = false;
                    state.refreshing = false;
                    state.error = Some(err.to_string());
                }
            }
            inner.notify();
        });
    }
}

impl ConversationHistorySource for ServerHistorySource {
    fn snapshot(&self) -> ConversationHistoryState {
        self.inner.state.lock().unwrap().clone()
    }

    fn activate(&self) {
        if !self.inner.active.swap(true, Ordering::SeqCst) {
            self.fetch_async(false);
        }
    }

    fn refresh(&self) {
        self.inner.active.store(true, Ordering::SeqCst);
        self.fetch_async(true);
    }

    fn watch(&self, wake: Wake) -> Box<dyn FnOnce()> {
        let id = self.inner.next_watcher.fetch_add(1, Ordering::SeqCst);
        self.inner.watchers.lock().unwrap().push((id, wake));
        let inner = Arc::downgrade(&self.inner);
        Box::new(move || {
            if let Some(inner) = inner.upgrade() {
                inner
                    .watchers
                    .lock()
                    .unwrap()
                    .retain(|(wid, _)| *wid != id);
            }
        })
    }
}
