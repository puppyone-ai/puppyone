//! Session observations from the verified local control socket. A socket
//! change invalidates its queued events and in-flight snapshot together.
use super::{Events, LocalCommand, LocalServer};
use po_contracts::agent::contract::session_status::{STATUS_EVENT, SessionStatusObservation};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

#[derive(Default)]
struct Socket {
    epoch: u64,
    peer: Option<LocalServer>,
}

#[derive(Clone)]
pub(crate) struct SessionEvent {
    epoch: u64,
    pub observation: SessionStatusObservation,
}

pub struct LocalServerStatuses {
    socket: Mutex<Socket>,
    changes: broadcast::Sender<SessionEvent>,
}

impl Default for LocalServerStatuses {
    fn default() -> Self {
        Self {
            socket: Mutex::default(),
            changes: broadcast::channel(256).0,
        }
    }
}

impl LocalServerStatuses {
    /// Keep application events on their usual channel. Agent states never
    /// visit the GUI thread. Only a verified, attached peer can report them.
    pub fn events(self: &Arc<Self>, other: Events) -> Events {
        let epoch = self.socket.lock().unwrap().epoch;
        let weak = Arc::downgrade(self);
        Arc::new(move |event, data| {
            let Some(source) = weak.upgrade() else {
                return;
            };
            let socket = source.socket.lock().unwrap();
            if socket.epoch != epoch {
                return;
            }
            if event != STATUS_EVENT {
                drop(socket);
                other(event, data);
            } else if socket.peer.as_ref().is_some_and(|p| !p.is_closed())
                && let Ok(observation) = serde_json::from_value(data)
            {
                let _ = source.changes.send(SessionEvent { epoch, observation });
            }
        })
    }

    pub fn attach(&self, peer: LocalServer) {
        self.socket.lock().unwrap().peer = Some(peer);
    }

    pub fn disconnect(&self) -> bool {
        let mut socket = self.socket.lock().unwrap();
        socket.epoch = socket.epoch.wrapping_add(1);
        socket.peer.take().is_some()
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<SessionEvent> {
        self.changes.subscribe()
    }

    pub(crate) fn current(&self, event: &SessionEvent) -> bool {
        self.is_current(event.epoch)
    }

    fn is_current(&self, epoch: u64) -> bool {
        let socket = self.socket.lock().unwrap();
        socket.epoch == epoch && socket.peer.as_ref().is_some_and(|p| !p.is_closed())
    }

    /// None means unavailable. Only a complete result may remove missing rows.
    pub(crate) async fn snapshot(&self) -> Option<Vec<SessionStatusObservation>> {
        let (epoch, peer) = {
            let socket = self.socket.lock().unwrap();
            (socket.epoch, socket.peer.clone()?)
        };
        let value = peer.send(LocalCommand::SessionStatuses).await.ok()?;
        if !self.is_current(epoch) {
            return None;
        }
        serde_json::from_value(value).ok()
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/server_access/local/session_status.rs"]
mod unit_tests;
