//! Machine B status feed: SSE stream + `GET /hosts/statuses` reconciliation +
//! lazy Channel 1 title hydration + per-computer OS notification dispatch (P5).
use crate::agent::contract::session_port::AgentSessionPort;
use crate::cloud::auth::{Broker, Cancellation, model::Binding};
use crate::workspace::hosts::{
    remote::{Hosts, runtime},
    status_client::{
        HostStatusStreamEvent, RemoteDeviceEntry, RemoteDeviceStatuses, RemoteSessionState,
        RemoteStatusStore, StatusNotification, fetch_statuses, stream_status_events,
    },
};
use gpui::*;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

const TITLE_SYNC_COOLDOWN: Duration = Duration::from_secs(15);

enum FeedMessage {
    Reconciled {
        epoch: u64,
        devices: Vec<RemoteDeviceStatuses>,
    },
    StreamEvent {
        epoch: u64,
        event: HostStatusStreamEvent,
    },
}

/// Process-wide GPUI entity maintaining real-time coarse session statuses across
/// all other physical computers owned by the signed-in account.
pub struct HostStatusFeed {
    authority: Option<String>,
    own_device: Option<String>,
    account: Option<(Arc<Broker>, Binding)>,
    epoch: u64,
    stream_cancel: Option<Cancellation>,
    store: RemoteStatusStore,
    title_synced_at: HashMap<(String, String), Instant>,
    reconciling: bool,
}

struct FeedService(Entity<HostStatusFeed>);
impl Global for FeedService {}

pub fn global(cx: &mut App) -> Entity<HostStatusFeed> {
    if let Some(service) = cx.try_global::<FeedService>() {
        return service.0.clone();
    }
    let entity = cx.new(|_| HostStatusFeed {
        authority: None,
        own_device: None,
        account: None,
        epoch: 0,
        stream_cancel: None,
        store: RemoteStatusStore::new(),
        title_synced_at: HashMap::new(),
        reconciling: false,
    });
    cx.set_global(FeedService(entity.clone()));
    entity
}

pub fn read(cx: &App) -> Option<&HostStatusFeed> {
    cx.try_global::<FeedService>().map(|s| s.0.read(cx))
}

impl HostStatusFeed {
    pub fn store(&self) -> &RemoteStatusStore {
        &self.store
    }

    pub fn devices(&self) -> &HashMap<String, RemoteDeviceEntry> {
        self.store.devices()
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

    pub fn set_active_session(
        &mut self,
        active: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        self.store.set_active_session(active);
        cx.notify();
    }

    pub fn mark_seen(&mut self, device_id: &str, session_id: &str, cx: &mut Context<Self>) {
        self.store.mark_seen(device_id, session_id);
        cx.notify();
    }

    /// Ensures the SSE stream + reconciliation loop is running for the signed-in
    /// account while `enabled` is true. Stops and clears state on sign-out or
    /// when `host_devices_enabled` is turned off.
    pub fn ensure(
        &mut self,
        enabled: bool,
        own_device: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.own_device = own_device;
        let Some((broker, binding)) =
            crate::features::cloud::account::broker_and_binding(cx).filter(|_| enabled)
        else {
            if self.authority.take().is_some() || self.stream_cancel.is_some() {
                self.stop_stream();
                self.account = None;
                self.store.clear();
                self.title_synced_at.clear();
                cx.notify();
            }
            return;
        };
        let authority = format!(
            "{}|{}|{}",
            binding.environment.api(),
            binding.user,
            binding.epoch
        );
        if self.authority.as_deref() == Some(authority.as_str()) && self.stream_cancel.is_some() {
            return;
        }
        self.stop_stream();
        self.store.clear();
        self.title_synced_at.clear();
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
                if this
                    .update(cx, |s, cx| s.handle_message(msg, cx))
                    .is_err()
                {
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
                                let _ = tx_conn.try_send(FeedMessage::Reconciled {
                                    epoch,
                                    devices,
                                });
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
                s.reconciling = false;
                if s.epoch == epoch
                    && let Ok(devices) = result
                {
                    s.apply_reconcile(devices, cx);
                }
            });
        })
        .detach();
    }

    /// Lazily fetches real session titles over Channel 1 (`list_sessions`) when
    /// the user expands a remote computer in the sidebar. Never touches the
    /// Cloud backend with titles.
    pub fn sync_device_titles(
        &mut self,
        device_id: String,
        folder_ids: Vec<String>,
        hosts: Arc<Hosts>,
        cx: &mut Context<Self>,
    ) {
        if cfg!(test) || folder_ids.is_empty() {
            return;
        }
        let now = Instant::now();
        let dev_key = device_id.to_lowercase();
        let pending: Vec<String> = folder_ids
            .into_iter()
            .filter(|fid| {
                let key = (dev_key.clone(), fid.to_lowercase());
                self.title_synced_at
                    .get(&key)
                    .is_none_or(|at| now.saturating_duration_since(*at) >= TITLE_SYNC_COOLDOWN)
            })
            .collect();
        if pending.is_empty() {
            return;
        }
        for fid in &pending {
            self.title_synced_at
                .insert((dev_key.clone(), fid.to_lowercase()), now);
        }
        let epoch = self.epoch;
        let task = cx.background_executor().spawn(async move {
            runtime().block_on(async move {
                let mut pairs: Vec<(String, String)> = Vec::new();
                for fid in pending {
                    let Ok(port) = hosts.agent_session_port(&fid).await else {
                        continue;
                    };
                    let listed = tokio::task::spawn_blocking(move || port.list_sessions(50))
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or_default();
                    for item in listed {
                        if let Some(title) = item.title
                            && !title.trim().is_empty()
                        {
                            pairs.push((item.id, title));
                        }
                    }
                }
                pairs
            })
        });
        cx.spawn(async move |this, cx| {
            let pairs = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.epoch == epoch && s.store.merge_titles(&device_id, &pairs) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn handle_message(&mut self, msg: FeedMessage, cx: &mut Context<Self>) {
        match msg {
            FeedMessage::Reconciled { epoch, devices } if epoch == self.epoch => {
                self.apply_reconcile(devices, cx);
            }
            FeedMessage::StreamEvent { epoch, event } if epoch == self.epoch => {
                let own = self.own_device.clone();
                let notes = self.store.apply_stream_event(own.as_deref(), event);
                Self::dispatch_notifications(&notes);
                cx.notify();
            }
            _ => {}
        }
    }

    fn apply_reconcile(&mut self, devices: Vec<RemoteDeviceStatuses>, cx: &mut Context<Self>) {
        let own = self.own_device.clone();
        let notes = self.store.apply_reconcile(own.as_deref(), devices);
        Self::dispatch_notifications(&notes);
        cx.notify();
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
        if let Some(cancel) = self.stream_cancel.take() {
            cancel.cancel();
        }
    }
}

impl Drop for HostStatusFeed {
    fn drop(&mut self) {
        self.stop_stream();
    }
}
