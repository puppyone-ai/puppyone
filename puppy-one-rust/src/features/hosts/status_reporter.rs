//! Window-process coarse session status reporter (P4 + P6).
//!
//! Subscribes to the Window's single `AgentHostHandle::subscribe_session_statuses()`
//! stream and reports ONLY coarse opaque status transitions
//! (`running | needs_approval | needs_answer | finished | failed | closed`) for
//! sessions whose `workspace_root` lies inside an active, writable,
//! `folder.agent`-enabled shared folder (never `$HOME`, never unshared).
//!
//! Also sends a full `complete: true` snapshot on startup, sharing-scope
//! changes, Cloud sign-in/account refresh, and after any transient upload
//! failure.
use super::{agent_executor::HOST_VIRTUAL_WINDOW_ID, window_bridge::SharedAgentScope};
use crate::agent::host::{
    HostSessionState, SessionStatusObservation, agent_host::AgentHostHandle,
};
use crate::cloud::auth::{Broker, Cancellation, model::Binding};
use crate::workspace::hosts::{
    remote::runtime,
    status_client::{
        LocalSessionObservation, RemoteSessionState, SessionStatusPayload, StatusReporterCore,
        StatusTransport, report_session_snapshot, report_session_status,
    },
};
use gpui::{App, Global};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::sync::{mpsc, watch};

type SharedAccount = Arc<Mutex<Option<(Arc<Broker>, Binding)>>>;

#[derive(Clone, Copy, Debug)]
enum ReporterTrigger {
    AccountChanged,
    ForceSnapshot,
}

/// Thread-safe record of local session IDs initiated by another computer via
/// the Window Channel 1 bridge (`owner_window_id == HOST_VIRTUAL_WINDOW_ID`).
#[derive(Clone, Default)]
pub struct RemoteSessionTracker {
    ids: Arc<RwLock<HashSet<String>>>,
}

impl RemoteSessionTracker {
    pub fn record(&self, session_id: &str) {
        if let Ok(mut set) = self.ids.write() {
            set.insert(session_id.to_owned());
        }
    }

    pub fn contains(&self, session_id: &str) -> bool {
        self.ids
            .read()
            .map(|set| set.contains(session_id))
            .unwrap_or(false)
    }

    pub fn snapshot(&self) -> HashSet<String> {
        self.ids
            .read()
            .map(|set| set.clone())
            .unwrap_or_default()
    }
}

struct BrokerStatusTransport {
    account: SharedAccount,
    cancel: Cancellation,
}

impl StatusTransport for BrokerStatusTransport {
    fn send_status(&self, device_id: &str, payload: &SessionStatusPayload) -> Result<(), String> {
        let Some((broker, binding)) = self.account.lock().unwrap().clone() else {
            return Err("signed_out".into());
        };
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
        let Some((broker, binding)) = self.account.lock().unwrap().clone() else {
            return Err("signed_out".into());
        };
        report_session_snapshot(&broker, &binding, device_id, complete, sessions, &self.cancel)
            .map(|_| ())
            .map_err(|e| format!("{e:?}"))
    }
}

struct ReporterGlobal {
    account: SharedAccount,
    last_authority: Mutex<Option<(String, String, u64)>>,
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

/// Starts the Window's background coarse session status reporter (P4).
pub fn start_window_status_reporter(
    cx: &mut App,
    handle: AgentHostHandle,
    scope: SharedAgentScope,
) {
    if !crate::workspace::hosts::AVAILABLE || cfg!(test) {
        return;
    }
    if cx.try_global::<ReporterGlobal>().is_some() {
        return;
    }

    let initial_account = crate::features::cloud::account::broker_and_binding(cx);
    let initial_authority = initial_account
        .as_ref()
        .map(|(_, b)| (b.environment.api().to_owned(), b.user.clone(), b.epoch));
    let account: SharedAccount = Arc::new(Mutex::new(initial_account));
    let cancel = Cancellation::default();
    let remote_sessions = RemoteSessionTracker::default();
    let (trigger_tx, mut trigger_rx) = mpsc::unbounded_channel::<ReporterTrigger>();
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    let mut obs_rx = handle.subscribe_session_statuses();
    let mut scope_rx = scope.subscribe();

    let worker_account = account.clone();
    let worker_cancel = cancel.clone();
    let worker_remote = remote_sessions.clone();
    let worker_handle = handle.clone();
    let worker_scope = scope.clone();

    runtime().spawn(async move {
        let transport = Arc::new(BrokerStatusTransport {
            account: worker_account.clone(),
            cancel: worker_cancel,
        });
        let core = Arc::new(Mutex::new(StatusReporterCore::new()));
        let mut retry_tick = tokio::time::interval(Duration::from_secs(5));
        retry_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        let run_full_snapshot = |handle: AgentHostHandle,
                                 scope: SharedAgentScope,
                                 core: Arc<Mutex<StatusReporterCore>>,
                                 transport: Arc<BrokerStatusTransport>,
                                 remote: RemoteSessionTracker| async move {
            let Some(device_id) = scope.device_id() else {
                return;
            };
            if transport.account.lock().unwrap().is_none() {
                return;
            }
            let raw = handle.snapshot_session_statuses().await;
            for obs in &raw {
                if obs.owner_window_id == HOST_VIRTUAL_WINDOW_ID {
                    remote.record(&obs.session_id);
                }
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
        };

        // Initial startup snapshot (succeeds once HostLink hydrates scope & account is ready).
        run_full_snapshot(
            worker_handle.clone(),
            worker_scope.clone(),
            core.clone(),
            transport.clone(),
            worker_remote.clone(),
        )
        .await;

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
                        worker_remote.record(&obs.session_id);
                    }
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
                    if core.lock().unwrap().needs_snapshot() {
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
        }
    });

    let quit_tx = shutdown_tx.clone();
    let quit_cancel = cancel.clone();
    cx.on_app_quit(move |_| {
        quit_cancel.cancel();
        let _ = quit_tx.send(true);
        async {}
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
    let authority = next
        .as_ref()
        .map(|(_, b)| (b.environment.api().to_owned(), b.user.clone(), b.epoch));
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
