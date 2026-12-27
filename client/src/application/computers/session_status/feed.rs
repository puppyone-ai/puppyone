//! Account-scoped receiver for coarse status only. Session titles and file
//! contents never travel through the feed. Only the directory creates routes.
use super::{RemoteStatusStore, StatusNotification};
use crate::{
    application::computers::MachineRegistry,
    cloud_access::{
        account::{Broker, Cancellation, model::Binding},
        devices::status::{
            RemoteDeviceStatuses, ServerStatusStreamEvent, fetch_statuses, is_removed,
            stream_status_events,
        },
    },
    server_access::connections::runtime,
};
use async_channel::{Receiver, Sender};
use std::{sync::Arc, time::Duration};

type Login = (Arc<Broker>, Binding);

struct Connection {
    login: Login,
    cancel: Cancellation,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Opaque so the UI can deliver updates but cannot mint an event for a login.
pub struct FeedMessage {
    epoch: u64,
    frame: Frame,
}

enum Frame {
    Retired,
    Snapshot(Vec<RemoteDeviceStatuses>),
    Foreground {
        revision: u64,
        devices: Option<Vec<RemoteDeviceStatuses>>,
    },
    Event(ServerStatusStreamEvent),
}

#[derive(Debug, PartialEq, Eq)]
pub enum DirectoryRefresh {
    IfStale,
    Force,
}

pub enum FeedEffect {
    SignedOut,
    Retired(Binding),
    Update {
        notifications: Vec<StatusNotification>,
        directory: Option<DirectoryRefresh>,
    },
}

#[derive(Default)]
pub struct SessionFeed {
    sender: Option<Sender<FeedMessage>>,
    connection: Option<Connection>,
    epoch: u64,
    revision: u64,
    reconciling: bool,
    store: RemoteStatusStore,
}

impl SessionFeed {
    /// GUI tasks drain this bounded mailbox on their own event loop. A
    /// detached (default) instance never starts network I/O.
    pub fn subscribe() -> (Self, Receiver<FeedMessage>) {
        let (tx, rx) = async_channel::bounded(128);
        (
            Self {
                sender: Some(tx),
                ..Self::default()
            },
            rx,
        )
    }

    pub fn store(&self) -> &RemoteStatusStore {
        &self.store
    }
    pub fn store_mut(&mut self) -> &mut RemoteStatusStore {
        &mut self.store
    }

    fn authority(&self) -> Option<&Binding> {
        self.connection.as_ref().map(|conn| &conn.login.1)
    }

    fn stop(&mut self) -> bool {
        if self.connection.take().is_none() {
            return false;
        }
        self.reconciling = false;
        self.store.clear();
        true
    }

    /// Re-evaluate on both sign-in and catalog changes. A pending local
    /// identity can become unambiguous without another account notification.
    pub fn align(
        &mut self,
        login: Option<Login>,
        owner: Option<&Binding>,
        registry: &MachineRegistry,
    ) -> bool {
        let active = login.filter(|(broker, binding)| {
            owner == Some(binding) && broker.signed_in_binding().as_ref() == Some(binding)
        });
        self.ensure(active, registry)
    }

    fn ensure(&mut self, login: Option<Login>, registry: &MachineRegistry) -> bool {
        let Some((broker, binding)) = login.filter(|_| registry.can_list_peers()) else {
            return self.stop();
        };
        if self.authority() == Some(&binding) {
            return self.sync_directory(Some(&binding), registry);
        }
        self.stop();
        self.epoch = self.epoch.wrapping_add(1);
        let conn = Connection {
            login: (broker, binding),
            cancel: Cancellation::default(),
        };
        if let Some(tx) = &self.sender {
            runtime().spawn(listen(
                conn.login.clone(),
                self.epoch,
                conn.cancel.clone(),
                tx.clone(),
            ));
        }
        self.connection = Some(conn);
        true
    }

    /// Learn aliases even if the status frame arrived before the directory.
    /// Local, managed and retired entries can never become peer alerts.
    fn sync_directory(&mut self, owner: Option<&Binding>, registry: &MachineRegistry) -> bool {
        if self.authority().is_none() {
            return false;
        }
        if owner != self.authority() || !registry.can_list_peers() {
            return self.stop();
        }
        let hidden: Vec<_> = self
            .store
            .devices()
            .keys()
            .filter(|id| registry.excludes_status(id))
            .cloned()
            .collect();
        let mut changed = false;
        for id in hidden {
            changed |= self.store.remove_device(&id);
        }
        for peer in registry.peers() {
            changed |= self.store.bind_registration(peer.registration(), &peer.id);
        }
        changed
    }

    /// Coalesce foreground refreshes. A full read may race the live stream.
    /// An older response must never delete a session just added by that stream.
    pub fn reconcile_now(&mut self) {
        if self.reconciling {
            return;
        }
        let (Some(conn), Some(tx)) = (&self.connection, self.sender.clone()) else {
            return;
        };
        self.reconciling = true;
        let (broker, binding) = conn.login.clone();
        let cancel = conn.cancel.clone();
        let epoch = self.epoch;
        let revision = self.revision;
        runtime().spawn(async move {
            let jobs = cancel.clone();
            let devices =
                tokio::task::spawn_blocking(move || fetch_statuses(&broker, &binding, &jobs))
                    .await
                    .ok()
                    .and_then(Result::ok);
            let message = FeedMessage {
                epoch,
                frame: Frame::Foreground { revision, devices },
            };
            tokio::select! {
                _ = cancel.cancelled() => {},
                _ = tx.send(message) => {},
            }
        });
    }

    pub fn apply(
        &mut self,
        message: FeedMessage,
        registry: &MachineRegistry,
    ) -> Option<FeedEffect> {
        let (broker, owner) = &self.connection.as_ref()?.login;
        if self.epoch != message.epoch {
            return None;
        }
        if broker.signed_in_binding().as_ref() != Some(owner) {
            self.stop();
            return Some(FeedEffect::SignedOut);
        }
        let frame = if is_removed(owner) {
            Frame::Retired
        } else {
            message.frame
        };
        let normalize = |id: &mut String| {
            if registry.excludes_status(id) {
                return false;
            }
            if let Some(peer) = registry.relay(id) {
                id.clone_from(&peer.id);
            }
            true
        };
        let snapshot = |store: &mut RemoteStatusStore, mut devices: Vec<RemoteDeviceStatuses>| {
            devices.retain_mut(|device| normalize(&mut device.id));
            (
                store.apply_reconcile(None, devices),
                Some(DirectoryRefresh::IfStale),
            )
        };
        let (notifications, directory) = match frame {
            Frame::Retired => {
                let owner = owner.clone();
                self.stop();
                return Some(FeedEffect::Retired(owner));
            }
            Frame::Event(mut event) => {
                let (ServerStatusStreamEvent::Device { device_id, .. }
                | ServerStatusStreamEvent::Status { device_id, .. }) = &mut event;
                if !normalize(device_id) {
                    return None;
                }
                let changed = matches!(event, ServerStatusStreamEvent::Device { .. });
                (
                    self.store.apply_stream_event(None, event),
                    changed.then_some(DirectoryRefresh::Force),
                )
            }
            Frame::Snapshot(devices) => snapshot(&mut self.store, devices),
            Frame::Foreground { revision, devices } => {
                self.reconciling = false;
                if self.revision != revision {
                    return None;
                }
                snapshot(&mut self.store, devices?)
            }
        };
        self.revision = self.revision.wrapping_add(1);
        Some(FeedEffect::Update {
            notifications,
            directory,
        })
    }
}

/// Reconcile after connecting (before any streamed events). A slow consumer
/// causes reconnect + a fresh snapshot instead of growing a queue indefinitely.
async fn listen(login: Login, epoch: u64, cancel: Cancellation, tx: Sender<FeedMessage>) {
    let mut backoff = Duration::from_secs(1);
    while !cancel.is_cancelled() && !tx.is_closed() {
        let (broker, binding) = login.clone();
        let events = tx.clone();
        let job = cancel.child();
        let result = tokio::task::spawn_blocking(move || {
            let snapshot = || {
                if let Ok(devices) = fetch_statuses(&broker, &binding, &job)
                    && events
                        .try_send(FeedMessage {
                            epoch,
                            frame: Frame::Snapshot(devices),
                        })
                        .is_err()
                {
                    // Interrupt this attempt only. Reconnect after the consumer catches up.
                    job.cancel();
                }
            };
            let result = stream_status_events(&broker, &binding, &job, snapshot, |event| {
                events
                    .try_send(FeedMessage {
                        epoch,
                        frame: Frame::Event(event),
                    })
                    .is_ok()
            });
            if result.is_err() && !job.is_cancelled() && !is_removed(&binding) {
                snapshot();
            }
            result
        })
        .await;
        if cancel.is_cancelled() {
            break;
        }
        if is_removed(&login.1) {
            tokio::select! {
                _ = cancel.cancelled() => {},
                _ = tx.send(FeedMessage { epoch, frame: Frame::Retired }) => {},
            }
            break;
        }
        backoff = if matches!(result, Ok(Ok(()))) {
            Duration::from_secs(1)
        } else {
            (backoff * 2).min(Duration::from_secs(10))
        };
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = tokio::time::sleep(backoff) => {},
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/unit/po_client/application/computers/session_status/feed.rs"]
mod unit_tests;
