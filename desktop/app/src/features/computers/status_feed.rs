//! Machine B status feed: SSE stream + `GET /hosts/statuses` reconciliation +
//! per-computer OS notification dispatch (P5). Sidebar reads ONLY the Cloud
//! status table (zero SSH tunnels on expand).
use gpui::*;
use po_client::cloud_access::account::{Broker, Cancellation, model::Binding};
use po_client::{
    application::computers::session_status::{
        RemoteDeviceEntry, RemoteStatusStore, StatusNotification,
    },
    cloud_access::devices::status::{
        RemoteDeviceStatuses, RemoteSessionState, ServerStatusStreamEvent, fetch_statuses,
        stream_status_events,
    },
    server_access::connections::runtime,
};
use std::{sync::Arc, time::Duration};

enum FeedMessage {
    Retired {
        epoch: u64,
    },
    Reconciled {
        epoch: u64,
        devices: Vec<RemoteDeviceStatuses>,
    },
    StreamEvent {
        epoch: u64,
        event: ServerStatusStreamEvent,
    },
}

/// Process-wide GPUI entity maintaining real-time coarse session statuses across
/// all other physical computers owned by the signed-in account.
pub struct ServerStatusFeed {
    authority: Option<Binding>,
    local: super::LocalMachine,
    account: Option<(Arc<Broker>, Binding)>,
    epoch: u64,
    stream_cancel: Option<Cancellation>,
    store: RemoteStatusStore,
    reconciling: bool,
}

struct FeedService(Entity<ServerStatusFeed>);
impl Global for FeedService {}

pub fn global(cx: &mut App) -> Entity<ServerStatusFeed> {
    if let Some(service) = cx.try_global::<FeedService>() {
        return service.0.clone();
    }
    let entity = cx.new(|_| ServerStatusFeed {
        authority: None,
        local: Default::default(),
        account: None,
        epoch: 0,
        stream_cancel: None,
        store: RemoteStatusStore::new(),
        reconciling: false,
    });
    cx.set_global(FeedService(entity.clone()));
    let catalog = super::global(cx);
    entity.update(cx, |_, cx| {
        cx.observe(&catalog, |feed, catalog, cx| {
            let catalog = catalog.read(cx);
            if feed.authority.is_none() {
                return;
            }
            if catalog.reauth || feed.authority != catalog.authority {
                feed.ensure(false, cx);
                return;
            }
            let hidden: Vec<_> = feed
                .store
                .devices()
                .keys()
                .filter(|id| catalog.registry().excludes_status(id))
                .cloned()
                .collect();
            let mut changed = false;
            for id in hidden {
                changed |= feed.store.remove_device(&id);
            }
            for peer in catalog.others() {
                changed |= feed.store.bind_registration(peer.registration(), &peer.id);
            }
            if changed {
                cx.notify();
            }
        })
        .detach();
    });
    entity
}

pub fn read(cx: &App) -> Option<&ServerStatusFeed> {
    cx.try_global::<FeedService>().map(|s| s.0.read(cx))
}

impl ServerStatusFeed {
    pub fn store(&self) -> &RemoteStatusStore {
        &self.store
    }

    pub fn device(&self, device_id: &str) -> Option<&RemoteDeviceEntry> {
        self.store.device(device_id)
    }

    pub fn is_device_muted(&self, device_id: &str) -> bool {
        self.store.is_device_muted(device_id)
    }

    pub fn toggle_device_muted(&mut self, device_id: &str, cx: &mut Context<Self>) -> bool {
        let muted = self.store.toggle_device_muted(device_id);
        cx.notify();
        muted
    }

    pub fn set_active_session(&mut self, active: Option<(String, String)>, cx: &mut Context<Self>) {
        self.store.set_active_session(active);
        cx.notify();
    }

    pub fn mark_seen(&mut self, device_id: &str, session_id: &str, cx: &mut Context<Self>) {
        self.store.mark_seen(device_id, session_id);
        cx.notify();
    }

    /// Ensures the SSE stream + reconciliation loop is running for the signed-in
    /// account while `enabled` is true. Stops and clears state on sign-out or
    /// when `personal_computers_available` is turned off.
    pub fn ensure(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let catalog = super::read(cx);
        let local = catalog
            .map(|c| c.registry().local().clone())
            .unwrap_or_default();
        let enabled = enabled && catalog.is_none_or(|c| !c.reauth && c.registry().can_list_peers());
        if local != self.local {
            for id in local.current.iter().chain(&local.previous) {
                if self.store.remove_device(id) {
                    cx.notify();
                }
            }
            self.local = local;
        }
        let Some((broker, binding)) =
            crate::features::cloud::account::broker_and_binding(cx).filter(|_| enabled)
        else {
            if self.authority.take().is_some() || self.stream_cancel.is_some() {
                self.stop_stream();
                self.epoch = self.epoch.wrapping_add(1);
                self.account = None;
                self.store.clear();
                cx.notify();
            }
            return;
        };
        let authority = binding.clone();
        if self.authority.as_ref() == Some(&authority) && self.stream_cancel.is_some() {
            return;
        }
        self.stop_stream();
        self.store.clear();
        self.authority = Some(authority);
        self.account = Some((broker.clone(), binding.clone()));
        self.epoch = self.epoch.wrapping_add(1).max(1);
        let epoch = self.epoch;
        let cancel = Cancellation::default();
        self.stream_cancel = Some(cancel.clone());

        if cfg!(test) {
            return;
        }

        let (tx, rx) = async_channel::unbounded::<FeedMessage>();
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                if this.update(cx, |s, cx| s.handle_message(msg, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        // Spawn long-lived SSE loop with exponential reconnect backoff and full
        // `GET /hosts/statuses` reconciliation on every connect/reconnect.
        runtime().spawn(async move {
            let mut backoff = Duration::from_secs(1);
            loop {
                if cancel.is_cancelled() {
                    break;
                }
                let broker_c = broker.clone();
                let binding_c = binding.clone();
                let cancel_c = cancel.clone();
                let tx_c = tx.clone();

                let result = tokio::task::spawn_blocking(move || {
                    let tx_conn = tx_c.clone();
                    let broker_rec = broker_c.clone();
                    let binding_rec = binding_c.clone();
                    let cancel_rec = cancel_c.clone();
                    stream_status_events(
                        &broker_c,
                        &binding_c,
                        &cancel_c,
                        move || {
                            if let Ok(devices) =
                                fetch_statuses(&broker_rec, &binding_rec, &cancel_rec)
                            {
                                let _ =
                                    tx_conn.try_send(FeedMessage::Reconciled { epoch, devices });
                            }
                        },
                        move |event| {
                            tx_c.try_send(FeedMessage::StreamEvent { epoch, event })
                                .is_ok()
                        },
                    )
                })
                .await;

                if cancel.is_cancelled() {
                    break;
                }
                // Even if SSE stream isn't supported yet or dropped, reconcile once
                // before sleeping so state stays fresh.
                if matches!(result, Ok(Err(_)) | Err(_)) {
                    let broker_r = broker.clone();
                    let binding_r = binding.clone();
                    let cancel_r = cancel.clone();
                    let tx_r = tx.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Ok(devices) = fetch_statuses(&broker_r, &binding_r, &cancel_r) {
                            let _ = tx_r.try_send(FeedMessage::Reconciled { epoch, devices });
                        }
                    })
                    .await;
                    backoff = (backoff * 2).min(Duration::from_secs(10));
                } else {
                    backoff = Duration::from_secs(1);
                }

                if super::is_removed(&binding) {
                    let _ = tx.try_send(FeedMessage::Retired { epoch });
                    break;
                }
                tokio::time::sleep(backoff).await;
            }
        });
    }

    /// Triggers an immediate `GET /hosts/statuses` reconcile (e.g. when the
    /// window returns to the foreground after sleep or network recovery).
    pub fn reconcile_now(&mut self, cx: &mut Context<Self>) {
        if self.reconciling || cfg!(test) {
            return;
        }
        let Some((broker, binding)) = self.account.clone() else {
            return;
        };
        let Some(cancel) = self.stream_cancel.clone() else {
            return;
        };
        self.reconciling = true;
        let epoch = self.epoch;
        let task = cx
            .background_executor()
            .spawn(async move { fetch_statuses(&broker, &binding, &cancel) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.epoch != epoch {
                    return;
                }
                s.reconciling = false;
                if s.account
                    .as_ref()
                    .is_some_and(|(_, b)| super::is_removed(b))
                {
                    s.handle_message(FeedMessage::Retired { epoch }, cx);
                } else if let Ok(devices) = result {
                    s.apply_reconcile(devices, cx);
                }
            });
        })
        .detach();
    }

    /// Records a real session title learned over Channel 1 after the user clicks
    /// into a specific session (never opens tunnels for unopened folders).
    #[allow(dead_code)]
    pub fn record_session_title(
        &mut self,
        device_id: &str,
        session_id: &str,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        if self
            .store
            .merge_titles(device_id, &[(session_id.to_owned(), title.to_owned())])
        {
            cx.notify();
        }
    }

    fn handle_message(&mut self, msg: FeedMessage, cx: &mut Context<Self>) {
        match msg {
            FeedMessage::Retired { epoch } if epoch == self.epoch => {
                // Stop this stream. Only a matching refused login may clear the
                // account catalog. A newer login has a different authority.
                let authority = self.authority.clone();
                self.ensure(false, cx);
                super::global(cx).update(cx, |catalog, cx| {
                    if authority.is_some() && catalog.authority == authority && !catalog.reauth {
                        catalog.end_access(cx);
                    }
                });
            }
            FeedMessage::Reconciled { epoch, devices } if epoch == self.epoch => {
                self.apply_reconcile(devices, cx);
            }
            FeedMessage::StreamEvent { epoch, mut event } if epoch == self.epoch => {
                let (ServerStatusStreamEvent::Device { device_id, .. }
                | ServerStatusStreamEvent::Status { device_id, .. }) = &mut event;
                if self.local.contains(device_id)
                    || super::read(cx).is_some_and(|c| c.registry().excludes_status(device_id))
                {
                    return;
                }
                if let Some(peer) = super::read(cx).and_then(|c| c.other_device(device_id)) {
                    device_id.clone_from(&peer.id);
                }
                let device_changed = matches!(&event, ServerStatusStreamEvent::Device { .. });
                let notes = self.store.apply_stream_event(None, event);
                Self::dispatch_notifications(&notes);
                if device_changed {
                    self.refresh_computers(true, cx);
                }
                cx.notify();
            }
            _ => {}
        }
    }

    fn apply_reconcile(&mut self, devices: Vec<RemoteDeviceStatuses>, cx: &mut Context<Self>) {
        let mut devices = devices;
        let catalog = super::read(cx);
        devices.retain(|d| {
            !self.local.contains(&d.id)
                && !catalog.is_some_and(|c| c.registry().excludes_status(&d.id))
        });
        for d in &mut devices {
            if let Some(peer) = catalog.and_then(|c| c.other_device(&d.id)) {
                d.id.clone_from(&peer.id);
            }
        }
        let notes = self.store.apply_reconcile(None, devices);
        Self::dispatch_notifications(&notes);
        self.refresh_computers(false, cx);
        cx.notify();
    }

    // Status events don't carry folder grants. Refresh the authorized catalog
    // on device changes and check for stale grants after reconnecting.
    fn refresh_computers(&self, force: bool, cx: &mut Context<Self>) {
        if self.account.is_some() && !cfg!(test) {
            super::global(cx).update(cx, |catalog, cx| catalog.ensure(true, true, force, cx));
        }
    }

    fn dispatch_notifications(notes: &[StatusNotification]) {
        for note in notes {
            let computer = if note.device_name.trim().is_empty() {
                crate::localization::t("hosts.settings.others").to_owned()
            } else {
                note.device_name.clone()
            };
            let title = match note.state {
                RemoteSessionState::NeedsApproval => crate::localization::tf(
                    "hosts.agent.notify.approvalTitle",
                    &[("computer", computer.into())],
                ),
                RemoteSessionState::NeedsAnswer => crate::localization::tf(
                    "hosts.agent.notify.answerTitle",
                    &[("computer", computer.into())],
                ),
                _ => continue,
            };
            let body = note
                .title
                .clone()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| {
                    crate::localization::t("hosts.agent.notify.bodyFallback").to_owned()
                });
            crate::platform::desktop::send_notification(&title, &body);
        }
    }

    fn stop_stream(&mut self) {
        self.reconciling = false;
        if let Some(cancel) = self.stream_cancel.take() {
            cancel.cancel();
        }
    }
}

impl Drop for ServerStatusFeed {
    fn drop(&mut self) {
        self.stop_stream();
    }
}
