//! The App's coarse session status reporter (P4 + P6).
//!
//! Hears the engine's session statuses from this computer's Host (over its
//! control channel, [`StatusSource`]) and reports ONLY coarse opaque status
//! transitions
//! (`running | needs_approval | needs_answer | finished | failed | closed`) for
//! sessions whose `workspace_root` lies inside an active, writable,
//! `folder.agent`-enabled shared folder (including verified personal Home).
//!
//! Also sends a full `complete: true` snapshot on startup, sharing-scope
//! changes, Cloud sign-in/account refresh, and after any transient upload
//! failure.
use super::agent_scope::SharedAgentScope;
use crate::agent::contract::session_status::{
    HOST_VIRTUAL_WINDOW_ID, HostSessionState, SessionStatusObservation,
};
use crate::cloud::auth::{Broker, Cancellation, model::Binding};
use crate::workspace::hosts::{
    process::{HostLease, claim_reporter, state_dir},
    remote::runtime,
    status_client::{
        LocalSessionObservation, RemoteSessionState, SessionStatusPayload, StatusReporterCore,
        StatusTransport, close_window_heartbeat, next_status_generation, renew_window_heartbeat,
        report_session_snapshot, report_session_status,
    },
};
use gpui::{App, AppContext, Context, Entity, Global};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::sync::{mpsc, watch};

type SharedAccount = Arc<Mutex<Option<(Arc<Broker>, Binding)>>>;

/// Where the reporter hears the engine's session statuses: this computer's
/// Host, which tells them over its control channel.
pub trait StatusSource: Send + Sync + 'static {
    /// Each status as it is observed.
    fn subscribe(&self) -> mpsc::UnboundedReceiver<SessionStatusObservation>;
    /// None means the Host was unavailable. Only Some can replace a full inventory.
    fn snapshot(
        &self,
    ) -> futures_util::future::BoxFuture<'static, Option<Vec<SessionStatusObservation>>>;
}

#[derive(Clone, Copy, Debug)]
enum ReporterTrigger {
    AccountChanged,
    ForceSnapshot,
}

/// Summary of a local session initiated by another computer via Channel 1
/// (`owner_window_id == HOST_VIRTUAL_WINDOW_ID`), surfaced in Machine A's
/// sidebar without stealing focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalRemoteSessionInfo {
    pub session_id: String,
    pub workspace_root: PathBuf,
    pub state: RemoteSessionState,
    pub occurred_at: String,
}

/// Thread-safe record of local sessions initiated by another computer via the
/// Window Channel 1 bridge (`owner_window_id == HOST_VIRTUAL_WINDOW_ID`).
#[derive(Clone, Default)]
pub struct RemoteSessionTracker {
    sessions: Arc<RwLock<HashMap<String, LocalRemoteSessionInfo>>>,
}

impl RemoteSessionTracker {
    pub fn record_observation(&self, obs: &SessionStatusObservation) {
        if let Ok(mut map) = self.sessions.write() {
            map.insert(
                obs.session_id.clone(),
                LocalRemoteSessionInfo {
                    session_id: obs.session_id.clone(),
                    workspace_root: PathBuf::from(&obs.workspace_root),
                    state: to_remote_state(obs.state),
                    occurred_at: obs.occurred_at.clone(),
                },
            );
        }
    }

    pub fn contains(&self, session_id: &str) -> bool {
        self.sessions
            .read()
            .map(|map| map.contains_key(session_id))
            .unwrap_or(false)
    }

    pub fn snapshot(&self) -> HashSet<String> {
        self.sessions
            .read()
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn list(&self) -> Vec<LocalRemoteSessionInfo> {
        self.sessions
            .read()
            .map(|map| map.values().cloned().collect())
            .unwrap_or_default()
    }
}

/// Observable GPUI entity notifying Machine A's sidebar whenever another
/// computer initiates or updates a local session on this machine.
pub struct LocalRemoteSessions {
    sessions: Vec<LocalRemoteSessionInfo>,
}

impl LocalRemoteSessions {
    pub fn sessions(&self) -> &[LocalRemoteSessionInfo] {
        &self.sessions
    }

    fn replace(&mut self, next: Vec<LocalRemoteSessionInfo>, cx: &mut Context<Self>) {
        if self.sessions != next {
            self.sessions = next;
            cx.notify();
        }
    }
}

struct LocalRemoteSessionsGlobal(Entity<LocalRemoteSessions>);
impl Global for LocalRemoteSessionsGlobal {}

pub fn local_remote_sessions(cx: &mut App) -> Entity<LocalRemoteSessions> {
    if let Some(existing) = cx.try_global::<LocalRemoteSessionsGlobal>() {
        return existing.0.clone();
    }
    let entity = cx.new(|_| LocalRemoteSessions {
        sessions: Vec::new(),
    });
    cx.set_global(LocalRemoteSessionsGlobal(entity.clone()));
    entity
}

struct BrokerStatusTransport {
    account: SharedAccount,
    scope: SharedAgentScope,
    cancel: Cancellation,
}

impl BrokerStatusTransport {
    fn publisher(&self, device: &str) -> Result<(Arc<Broker>, Binding), String> {
        self.account
            .lock()
            .unwrap()
            .clone()
            .filter(|(_, binding)| {
                self.scope
                    .matches_publisher(device, binding.environment.api(), &binding.user)
            })
            .ok_or_else(|| "signed_out".into())
    }
}

impl StatusTransport for BrokerStatusTransport {
    fn send_status(&self, device_id: &str, payload: &SessionStatusPayload) -> Result<(), String> {
        let (broker, binding) = self.publisher(device_id)?;
        report_session_status(&broker, &binding, device_id, payload, &self.cancel)
            .map(|_| ())
            .map_err(|e| format!("{e:?}"))
    }

    fn send_snapshot(
        &self,
        device_id: &str,
        complete: bool,
        sessions: &[SessionStatusPayload],
    ) -> Result<(), String> {
        let (broker, binding) = self.publisher(device_id)?;
        report_session_snapshot(
            &broker,
            &binding,
            device_id,
            complete,
            sessions,
            &self.cancel,
        )
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
    }
}

struct ReporterGlobal {
    account: SharedAccount,
    last_authority: Mutex<Option<Binding>>,
    triggers: mpsc::UnboundedSender<ReporterTrigger>,
    _shutdown: watch::Sender<bool>,
    remote_sessions: RemoteSessionTracker,
    _account_sub: Option<gpui::Subscription>,
}

impl Global for ReporterGlobal {}

fn to_remote_state(state: HostSessionState) -> RemoteSessionState {
    match state {
        HostSessionState::Running => RemoteSessionState::Running,
        HostSessionState::NeedsApproval => RemoteSessionState::NeedsApproval,
        HostSessionState::NeedsAnswer => RemoteSessionState::NeedsAnswer,
        HostSessionState::Finished => RemoteSessionState::Finished,
        HostSessionState::Failed => RemoteSessionState::Failed,
        HostSessionState::Closed => RemoteSessionState::Closed,
    }
}

fn to_local_observation(obs: &SessionStatusObservation) -> LocalSessionObservation {
    LocalSessionObservation {
        session_id: obs.session_id.clone(),
        workspace_root: PathBuf::from(&obs.workspace_root),
        state: to_remote_state(obs.state),
        revision: obs.revision,
        occurred_at: obs.occurred_at.clone(),
    }
}

/// Starts the App's background coarse session status reporter (P4), once.
pub fn start_status_reporter(cx: &mut App, source: Arc<dyn StatusSource>, scope: SharedAgentScope) {
    if !crate::workspace::hosts::AVAILABLE || cfg!(test) {
        return;
    }
    if cx.try_global::<ReporterGlobal>().is_some() {
        return;
    }

    let initial_account = crate::features::cloud::account::broker_and_binding(cx);
    let initial_authority = initial_account.as_ref().map(|(_, binding)| binding.clone());
    let account: SharedAccount = Arc::new(Mutex::new(initial_account));
    let cancel = Cancellation::default();
    let remote_sessions = RemoteSessionTracker::default();
    let (trigger_tx, mut trigger_rx) = mpsc::unbounded_channel::<ReporterTrigger>();
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let (remote_ui_tx, remote_ui_rx) = async_channel::unbounded::<Vec<LocalRemoteSessionInfo>>();
    let remote_ui_entity = local_remote_sessions(cx);
    cx.spawn(async move |cx| {
        while let Ok(list) = remote_ui_rx.recv().await {
            remote_ui_entity.update(cx, |s, cx| s.replace(list, cx));
        }
    })
    .detach();

    let mut obs_rx = source.subscribe();
    let mut scope_rx = scope.subscribe();

    let worker_account = account.clone();
    let worker_cancel = cancel.clone();
    let worker_remote = remote_sessions.clone();
    let worker_handle = source.clone();
    let worker_scope = scope.clone();

    let dir = state_dir(&crate::platform::paths::host_data_dir());
    let publisher = Arc::new(Mutex::new(None::<HostLease>));
    let quit_publisher = publisher.clone();
    runtime().spawn(async move {
        let transport = Arc::new(BrokerStatusTransport {
            account: worker_account.clone(),
            scope: worker_scope.clone(),
            cancel: worker_cancel.clone(),
        });
        let core = Arc::new(Mutex::new(StatusReporterCore::with_generation(1)));
        let elected = || {
            let mut guard = publisher.lock().unwrap();
            if !worker_scope
                .device_id()
                .is_some_and(|device| transport.publisher(&device).is_ok())
            {
                *guard = None;
                return false;
            }
            if guard.is_none() {
                let Ok(Some(lease)) = claim_reporter(&dir) else {
                    return false;
                };
                *guard = Some(lease);
                *core.lock().unwrap() =
                    StatusReporterCore::with_generation(next_status_generation(&dir));
                core.lock().unwrap().mark_needs_snapshot();
            }
            true
        };
        let mut retry_tick = tokio::time::interval(Duration::from_secs(5));
        retry_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut heartbeat_tick = tokio::time::interval(Duration::from_secs(10));
        heartbeat_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        let run_full_snapshot = {
            let remote_ui_tx_snap = remote_ui_tx.clone();
            move |handle: Arc<dyn StatusSource>,
                  scope: SharedAgentScope,
                  core: Arc<Mutex<StatusReporterCore>>,
                  transport: Arc<BrokerStatusTransport>,
                  remote: RemoteSessionTracker| {
                let remote_ui_tx_snap = remote_ui_tx_snap.clone();
                async move {
                    let Some(device_id) = scope.device_id() else {
                        return;
                    };
                    if transport.account.lock().unwrap().is_none() {
                        return;
                    }
                    let Some(raw) = handle.snapshot().await else {
                        core.lock().unwrap().mark_needs_snapshot();
                        return;
                    };
                    let mut remote_changed = false;
                    for obs in &raw {
                        if obs.owner_window_id == HOST_VIRTUAL_WINDOW_ID {
                            remote.record_observation(obs);
                            remote_changed = true;
                        }
                    }
                    if remote_changed {
                        let _ = remote_ui_tx_snap.try_send(remote.list());
                    }
                    let local_obs: Vec<LocalSessionObservation> =
                        raw.iter().map(to_local_observation).collect();
                    let _ = tokio::task::spawn_blocking(move || {
                        let mut guard = core.lock().unwrap();
                        guard.send_full_snapshot(
                            &device_id,
                            &local_obs,
                            |root| scope.resolve_shared_folder(root),
                            transport.as_ref(),
                        );
                    })
                    .await;
                }
            }
        };

        // A new publisher takes a fresh snapshot before sending deltas.
        if elected() {
            run_full_snapshot(
                worker_handle.clone(),
                worker_scope.clone(),
                core.clone(),
                transport.clone(),
                worker_remote.clone(),
            )
            .await;
        }

        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                maybe_obs = obs_rx.recv() => {
                    let Some(obs) = maybe_obs else {
                        break;
                    };
                    if obs.owner_window_id == HOST_VIRTUAL_WINDOW_ID {
                        worker_remote.record_observation(&obs);
                        let _ = remote_ui_tx.try_send(worker_remote.list());
                    }
                    if !elected() { continue; }
                    let needs_snap = core.lock().unwrap().needs_snapshot();
                    if needs_snap && worker_scope.device_id().is_some()
                        && worker_account.lock().unwrap().is_some()
                    {
                        run_full_snapshot(
                            worker_handle.clone(),
                            worker_scope.clone(),
                            core.clone(),
                            transport.clone(),
                            worker_remote.clone(),
                        )
                        .await;
                        continue;
                    }
                    let local_obs = to_local_observation(&obs);
                    let core_ref = core.clone();
                    let scope_ref = worker_scope.clone();
                    let transport_ref = transport.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        let mut guard = core_ref.lock().unwrap();
                        guard.handle_observation(
                            &local_obs,
                            |root| scope_ref.resolve_shared_folder(root),
                            transport_ref.as_ref(),
                        );
                    })
                    .await;
                }
                maybe_scope = scope_rx.recv() => {
                    if maybe_scope.is_none() {
                        break;
                    }
                    // Drain coalesced scope notifications before issuing one clean snapshot.
                    while scope_rx.try_recv().is_ok() {}
                    if !elected() { continue; }
                    core.lock().unwrap().mark_needs_snapshot();
                    run_full_snapshot(
                        worker_handle.clone(),
                        worker_scope.clone(),
                        core.clone(),
                        transport.clone(),
                        worker_remote.clone(),
                    )
                    .await;
                }
                maybe_trigger = trigger_rx.recv() => {
                    let Some(trigger) = maybe_trigger else {
                        break;
                    };
                    match trigger {
                        ReporterTrigger::AccountChanged | ReporterTrigger::ForceSnapshot => {
                            if !elected() { continue; }
                            core.lock().unwrap().mark_needs_snapshot();
                            run_full_snapshot(
                                worker_handle.clone(),
                                worker_scope.clone(),
                                core.clone(),
                                transport.clone(),
                                worker_remote.clone(),
                            )
                            .await;
                        }
                    }
                }
                _ = retry_tick.tick() => {
                    if elected() && core.lock().unwrap().needs_snapshot() {
                        run_full_snapshot(
                            worker_handle.clone(),
                            worker_scope.clone(),
                            core.clone(),
                            transport.clone(),
                            worker_remote.clone(),
                        )
                        .await;
                    }
                }
                _ = heartbeat_tick.tick() => {
                    if !elected() { continue; }
                    let maybe_device = worker_scope.device_id();
                    let maybe_account = worker_account.lock().unwrap().clone();
                    if let (Some(device_id), Some((broker, binding))) = (maybe_device, maybe_account) {
                        let cancel = worker_cancel.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            let _ = renew_window_heartbeat(&broker, &binding, &device_id, 30, &cancel);
                        })
                        .await;
                    }
                }
            }
        }
    });

    let quit_tx = shutdown_tx.clone();
    let quit_cancel = cancel.clone();
    let quit_account = account.clone();
    let quit_scope = scope.clone();
    cx.on_app_quit(move |_| {
        quit_cancel.cancel();
        let _ = quit_tx.send(true);
        let maybe_account = quit_account.lock().unwrap().clone();
        let maybe_device = quit_scope.device_id();
        let publisher = quit_publisher.lock().unwrap().take();
        async move {
            let Some(_lease) = publisher else { return };
            if let (Some((broker, binding)), Some(device_id)) = (maybe_account, maybe_device) {
                let exit_cancel = Cancellation::default();
                // Awaited so the app's quit waits for it (GPUI allows quit
                // handlers up to SHUTDOWN_TIMEOUT); the 30 s window lease is
                // the fallback when the request does not finish in time.
                let closing = runtime().spawn_blocking(move || {
                    let _ = close_window_heartbeat(&broker, &binding, &device_id, &exit_cancel);
                });
                let _ = closing.await;
            }
        }
    })
    .detach();

    let account_sub = crate::features::cloud::account::account(cx).map(|entity| {
        cx.observe(&entity, |_, cx| {
            sync_status_reporter_account(cx);
        })
    });

    cx.set_global(ReporterGlobal {
        account,
        last_authority: Mutex::new(initial_authority),
        triggers: trigger_tx,
        _shutdown: shutdown_tx,
        remote_sessions,
        _account_sub: account_sub,
    });
}

/// Syncs the latest signed-in Cloud account into the Window status reporter and
/// triggers a full snapshot whenever the user signs in, switches account, or
/// rotates auth epoch.
pub fn sync_status_reporter_account(cx: &App) {
    let Some(reporter) = cx.try_global::<ReporterGlobal>() else {
        return;
    };
    let next = crate::features::cloud::account::broker_and_binding(cx);
    let authority = next.as_ref().map(|(_, binding)| binding.clone());
    *reporter.account.lock().unwrap() = next;
    let mut last = reporter.last_authority.lock().unwrap();
    if *last != authority {
        *last = authority;
        let _ = reporter.triggers.send(ReporterTrigger::AccountChanged);
    }
}

/// Requests an immediate `complete: true` status snapshot (e.g. after window
/// foreground reconnect).
#[allow(dead_code)]
pub fn request_status_snapshot(cx: &App) {
    if let Some(reporter) = cx.try_global::<ReporterGlobal>() {
        let _ = reporter.triggers.send(ReporterTrigger::ForceSnapshot);
    }
}

/// Returns `true` if `session_id` on this computer was initiated by another
/// computer via the Window Channel 1 bridge.
#[allow(dead_code)]
pub fn is_remote_initiated_session(session_id: &str, cx: &App) -> bool {
    cx.try_global::<ReporterGlobal>()
        .is_some_and(|reporter| reporter.remote_sessions.contains(session_id))
}

/// Snapshot of all session IDs on this computer initiated by another computer.
#[allow(dead_code)]
pub fn remote_initiated_sessions(cx: &App) -> HashSet<String> {
    cx.try_global::<ReporterGlobal>()
        .map(|reporter| reporter.remote_sessions.snapshot())
        .unwrap_or_default()
}
