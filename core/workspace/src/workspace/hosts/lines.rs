//! Request and watch multiplexing for an authorized files channel.
use super::protocol::{CLIENT_READ_TIMEOUT, CLIENT_WRITE_TIMEOUT, Request};
pub use po_transport::lines::Allow;
use po_transport::lines::{next_line, writer};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tokio::{
    io::{AsyncRead, AsyncWrite, BufReader},
    sync::{mpsc, oneshot},
};

pub use po_transport::lines::ServerError;
/// A watch's event: changed paths, or a reset (rescan); `None` when the
/// watch or the connection ended.
pub type WatchEvent = Option<(Vec<String>, bool)>;

struct Pending {
    reply: oneshot::Sender<Result<Value, ServerError>>,
    mutating: bool,
}
#[derive(Default)]
struct Shared {
    pending: HashMap<u64, Pending>,
    watches: HashMap<u64, mpsc::UnboundedSender<WatchEvent>>,
}

/// The access side of one `puppyone-files` channel.
#[derive(Clone)]
pub struct FilesClient {
    send: mpsc::UnboundedSender<Value>,
    shared: Arc<Mutex<Shared>>,
    next: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
}
impl FilesClient {
    pub fn new<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (read, write) = tokio::io::split(stream);
        let client = Self {
            send: writer(write),
            shared: Arc::default(),
            next: Arc::new(AtomicU64::new(1)),
            closed: Arc::default(),
        };
        let (shared, closed) = (client.shared.clone(), client.closed.clone());
        tokio::spawn(async move {
            let mut reader = BufReader::new(read);
            while let Some(line) = next_line(&mut reader).await {
                let Ok(message) = serde_json::from_slice::<Value>(&line) else {
                    break;
                };
                let mut shared = shared.lock().unwrap();
                if let Some(watch) = message["watch"].as_u64() {
                    if message["ended"] == true {
                        if let Some(refused) = shared.pending.remove(&watch) {
                            let _ = refused
                                .reply
                                .send(Err(ServerError::new("folder_unavailable")));
                        }
                        if let Some(events) = shared.watches.remove(&watch) {
                            let _ = events.send(None);
                        }
                    } else if let Some(events) = shared.watches.get(&watch) {
                        let paths = message["paths"]
                            .as_array()
                            .map(|paths| {
                                paths
                                    .iter()
                                    .filter_map(|p| p.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let _ = events.send(Some((paths, message["reset"] == true)));
                    }
                    continue;
                }
                let Some(id) = message["id"].as_u64() else {
                    continue;
                };
                if let Some(waiter) = shared.pending.remove(&id) {
                    let outcome = match message["error"].as_str() {
                        Some(code) => Err(ServerError::new(code)),
                        None => Ok(message["result"].clone()),
                    };
                    let _ = waiter.reply.send(outcome);
                }
            }
            closed.store(true, Ordering::SeqCst);
            let mut shared = shared.lock().unwrap();
            for (_, waiter) in shared.pending.drain() {
                // The host may or may not have applied a mutation in flight.
                let _ = waiter.reply.send(Err(ServerError::lost(waiter.mutating)));
            }
            for (_, events) in shared.watches.drain() {
                let _ = events.send(None);
            }
        });
        client
    }
    pub fn is_open(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }
    /// One request; a read gives up after 20 s, a write after 45 s, and a
    /// write whose reply never came is `outcome_unknown`.
    pub async fn request(&self, request: &Request) -> Result<Value, ServerError> {
        let mutating = request.mutating();
        if !self.is_open() {
            return Err(ServerError::lost(false));
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (reply, answer) = oneshot::channel();
        self.shared
            .lock()
            .unwrap()
            .pending
            .insert(id, Pending { reply, mutating });
        if self
            .send
            .send(json!({"id": id, "op": "request", "request": request}))
            .is_err()
        {
            self.shared.lock().unwrap().pending.remove(&id);
            return Err(ServerError::lost(false));
        }
        let limit = if mutating {
            CLIENT_WRITE_TIMEOUT
        } else {
            CLIENT_READ_TIMEOUT
        };
        match tokio::time::timeout(limit, answer).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => Err(ServerError::lost(mutating)),
            Err(_) => {
                self.shared.lock().unwrap().pending.remove(&id);
                Err(ServerError {
                    outcome_unknown: mutating,
                    ..ServerError::new("device_timeout")
                })
            }
        }
    }
    /// Starts a watch; its events arrive on the receiver until it or the
    /// connection ends (`None`). Dropping the guard unwatches.
    pub async fn watch(
        &self,
    ) -> Result<(WatchGuard, mpsc::UnboundedReceiver<WatchEvent>), ServerError> {
        if !self.is_open() {
            return Err(ServerError::lost(false));
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (events, receiver) = mpsc::unbounded_channel();
        let (reply, answer) = oneshot::channel();
        {
            let mut shared = self.shared.lock().unwrap();
            shared.watches.insert(id, events);
            shared.pending.insert(
                id,
                Pending {
                    reply,
                    mutating: false,
                },
            );
        }
        let _ = self.send.send(json!({"id": id, "op": "watch"}));
        match tokio::time::timeout(CLIENT_READ_TIMEOUT, answer).await {
            Ok(Ok(Ok(_))) => Ok((
                WatchGuard {
                    id,
                    send: self.send.clone(),
                    shared: self.shared.clone(),
                },
                receiver,
            )),
            Ok(Ok(Err(error))) => {
                self.shared.lock().unwrap().watches.remove(&id);
                Err(error)
            }
            _ => {
                let mut shared = self.shared.lock().unwrap();
                shared.watches.remove(&id);
                shared.pending.remove(&id);
                Err(ServerError::new("device_timeout"))
            }
        }
    }
}
/// A running watch on the access side; dropping it unwatches.
pub struct WatchGuard {
    id: u64,
    send: mpsc::UnboundedSender<Value>,
    shared: Arc<Mutex<Shared>>,
}
impl Drop for WatchGuard {
    fn drop(&mut self) {
        if self
            .shared
            .lock()
            .unwrap()
            .watches
            .remove(&self.id)
            .is_some()
        {
            let _ = self.send.send(json!({"id": self.id, "op": "unwatch"}));
        }
    }
}
