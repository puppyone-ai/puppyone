//! Native Agent status reporter. The Application owns publisher election,
//! catalog reconciliation and the lifetime of one authenticated publication.
mod sessions;
mod transport;

use super::{PublicationState, SharedAgentScope, scope::Grants};
use crate::{
    cloud_access::account::{Broker, Cancellation, LoginScope, model::Binding},
    server_access::{connections::runtime, local::LocalServerStatuses},
};
use po_contracts::agent::contract::session_status::SessionStatusObservation;
use po_transport::profile::{ReporterLease, claim_reporter, state_dir};
pub use sessions::LocalRemoteSessionInfo;
use sessions::{RemoteSessions, to_local_observation};
use std::{
    future::Future,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{broadcast, mpsc, watch},
    task::JoinHandle,
    time::{Instant, MissedTickBehavior, interval, interval_at},
};
use transport::{Login, Publication};

/// The UI only observes the latest projection. It never holds the right to
/// publish. Validate again when a queued UI update is finally displayed.
#[derive(Default)]
pub struct SessionList {
    owner: Option<Publication>,
    sessions: Vec<LocalRemoteSessionInfo>,
}

impl SessionList {
    pub fn current(&self) -> Vec<LocalRemoteSessionInfo> {
        if self
            .owner
            .as_ref()
            .is_some_and(|owner| owner.current() && !owner.cancel.is_cancelled())
        {
            self.sessions.clone()
        } else {
            Vec::new()
        }
    }
}

type Account = (Arc<Broker>, Binding);

pub struct StatusReporter {
    account: watch::Sender<Option<Login>>,
    refresh: mpsc::Sender<()>,
    stop: Cancellation,
    task: Mutex<Option<JoinHandle<()>>>,
}

fn pinned((broker, binding): Account) -> Login {
    Login {
        auth: LoginScope::pinned(&broker, &binding),
        broker,
    }
}

impl StatusReporter {
    pub fn start(
        source: Arc<LocalServerStatuses>,
        scope: &SharedAgentScope,
        account: Option<Account>,
    ) -> (Self, watch::Receiver<SessionList>) {
        Self::start_at(
            source,
            scope,
            account,
            state_dir(&crate::platform::paths::server_data_dir()),
        )
    }

    pub(crate) fn start_at(
        source: Arc<LocalServerStatuses>,
        scope: &SharedAgentScope,
        account: Option<Account>,
        dir: PathBuf,
    ) -> (Self, watch::Receiver<SessionList>) {
        let (account, accounts) = watch::channel(account.map(pinned));
        let (refresh, requests) = mpsc::channel(1);
        let (views, rx) = watch::channel(SessionList::default());
        let stop = Cancellation::default();
        let worker = Worker {
            source,
            requests,
            views,
            dir,
        };
        let task = runtime().spawn(worker.run(accounts, scope.subscribe(), stop.clone()));
        (
            Self {
                account,
                refresh,
                stop,
                task: Mutex::new(Some(task)),
            },
            rx,
        )
    }

    pub fn sync_account(&self, next: Option<Account>) {
        self.account.send_if_modified(|current| {
            if current.as_ref().map(|l| l.auth.binding()) == next.as_ref().map(|(_, b)| b) {
                return false;
            }
            *current = next.map(pinned);
            true
        });
    }

    pub fn request_snapshot(&self) {
        let _ = self.refresh.try_send(());
    }

    pub fn shutdown(&self) -> impl Future<Output = ()> + Send + 'static + use<> {
        self.stop.cancel();
        let task = self.task.lock().unwrap().take();
        async move {
            if let Some(task) = task {
                let _ = task.await;
            }
        }
    }
}

impl Drop for StatusReporter {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

struct Worker {
    source: Arc<LocalServerStatuses>,
    requests: mpsc::Receiver<()>,
    views: watch::Sender<SessionList>,
    dir: PathBuf,
}

impl Worker {
    async fn run(
        mut self,
        mut accounts: watch::Receiver<Option<Login>>,
        mut scopes: watch::Receiver<Arc<Grants>>,
        stop: Cancellation,
    ) {
        while !stop.is_cancelled() && accounts.has_changed().is_ok() && scopes.has_changed().is_ok()
        {
            accounts.borrow_and_update();
            scopes.borrow_and_update();
            let Some(owner) = Publication::capture(&accounts, &scopes) else {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    result = accounts.changed() => if result.is_err() { return; },
                    result = scopes.changed() => if result.is_err() { return; },
                }
                continue;
            };
            let mut publisher = Publisher::default();
            tokio::select! {
                biased;
                _ = stop.cancelled() => {},
                _ = owner.invalidated() => {},
                _ = self.serve(&owner, &mut publisher) => {},
            }
            owner.cancel.cancel();
            self.views.send_replace(SessionList::default());
            // Dropping a blocking job doesn't stop its HTTP call. Wait for it
            // before releasing the election lock or closing this window.
            publisher.finish(&owner, stop.is_cancelled()).await;
            if stop.is_cancelled() || self.requests.is_closed() {
                return;
            }
        }
    }

    fn update(&self, owner: &Publication, sessions: &RemoteSessions) {
        self.views.send_replace(SessionList {
            owner: Some(owner.clone()),
            sessions: sessions.list(),
        });
    }

    async fn serve(&mut self, owner: &Publication, publisher: &mut Publisher) {
        let mut events = self.source.subscribe();
        let mut sessions = RemoteSessions::default();
        let mut retry = interval(Duration::from_secs(5));
        let period = Duration::from_secs(10);
        let mut heartbeat = interval_at(Instant::now() + period, period);
        retry.set_missed_tick_behavior(MissedTickBehavior::Delay);
        heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut first = true;
        loop {
            let mut snapshot = first;
            let mut delta = None;
            let mut pulse = false;
            tokio::select! {
                _ = retry.tick() => {
                    if publisher.lease.is_none() {
                        let dir = self.dir.clone();
                        let elected = tokio::task::spawn_blocking(move || claim_reporter(&dir)).await;
                        if let Ok(Ok(Some(lease))) = elected {
                            publisher.state = PublicationState::with_generation(lease.generation());
                            publisher.lease = Some(lease);
                            pulse = true;
                        }
                    }
                    snapshot |= publisher.lease.is_some() && publisher.state.needs_snapshot();
                }
                _ = heartbeat.tick() => pulse = true,
                request = self.requests.recv() => {
                    if request.is_none() { return; }
                    snapshot = true;
                }
                event = events.recv() => match event {
                    Ok(event) if self.source.current(&event) => {
                        if sessions.observe(&event.observation) { self.update(owner, &sessions); }
                        delta = Some(event.observation);
                    }
                    Ok(_) => continue,
                    Err(broadcast::error::RecvError::Lagged(_)) => snapshot = true,
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
            if !owner.current() {
                return;
            }
            first = false;
            let mut job = None;
            if snapshot {
                // Discard only events already queued before requesting a complete
                // inventory. Subsequent transitions still reach the subscriber.
                events = self.source.subscribe();
                if let Some(raw) = self.source.snapshot().await {
                    sessions.reconcile(&raw);
                    self.update(owner, &sessions);
                    job = Some(Job::Snapshot(raw));
                } else {
                    publisher.state.mark_needs_snapshot();
                }
            } else if let Some(event) = delta
                && !publisher.state.needs_snapshot()
            {
                job = Some(Job::Event(event));
            }
            if publisher.lease.is_some() && (pulse || job.is_some()) {
                publisher.publish(owner, pulse, job).await;
            }
        }
    }
}

enum Job {
    Snapshot(Vec<SessionStatusObservation>),
    Event(SessionStatusObservation),
}

#[derive(Default)]
struct Publisher {
    lease: Option<ReporterLease>,
    state: PublicationState,
    pending: Option<JoinHandle<PublicationState>>,
}

impl Publisher {
    async fn publish(&mut self, owner: &Publication, pulse: bool, job: Option<Job>) {
        let mut state = std::mem::take(&mut self.state);
        let owner = owner.clone();
        let task = self.pending.insert(tokio::task::spawn_blocking(move || {
            if pulse {
                owner.heartbeat();
            }
            let resolve = |path: &std::path::Path| owner.permissions.resolve_shared_folder(path);
            match job {
                Some(Job::Snapshot(raw)) => {
                    let observations = raw.iter().map(to_local_observation).collect::<Vec<_>>();
                    state.send_full_snapshot(&owner.device, &observations, resolve, &owner);
                }
                Some(Job::Event(event)) => {
                    state.handle_observation(&to_local_observation(&event), resolve, &owner);
                }
                None => {}
            }
            state
        }));
        match task.await {
            Ok(state) => self.state = state,
            Err(_) => self.lease = None,
        }
        self.pending = None;
    }

    async fn finish(self, owner: &Publication, shutdown: bool) {
        if let Some(task) = self.pending {
            let _ = task.await;
        }
        if shutdown && let Some(lease) = self.lease {
            let owner = owner.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _lease = lease;
                owner.close();
            })
            .await;
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/computers/unit/po_client/application/computers/session_status/reporter/mod.rs"]
mod unit_tests;
