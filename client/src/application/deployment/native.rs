//! A single discovery loop per native client. Authentication comes from the
//! broker's watch, never from a UI timer or the inbound sharing preference.
use super::{Deployment, DeploymentCapabilities, Source, retry_after_ms};
use crate::cloud_access::account::{Broker, Environment, Snapshot, model::Binding};
use std::time::Duration;
use tokio::{runtime::Handle, sync::watch};

impl Deployment {
    fn offline(env: &Environment) -> Option<Self> {
        env.offline_capabilities()
            .map(|caps| Self::new(Source::Published, caps))
    }

    fn probe(env: &Environment) -> Option<Self> {
        let (status, document) = env.deployment_response().ok()?;
        Self::discover(env.api(), status, &document)
    }

    /// For single-shot clients such as the CLI. Interactive clients subscribe
    /// to DeploymentMonitor so they can recover without another sign-in.
    pub fn probe_once(env: &Environment) -> DeploymentCapabilities {
        let previous = Self::offline(env);
        Self::reconcile(previous, Self::probe(env))
            .or(previous)
            .map_or(DeploymentCapabilities::LOCAL, |s| s.capabilities)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeploymentStatus {
    pub snapshot: Option<Deployment>,
    pub stale: bool,
}

impl DeploymentStatus {
    pub fn capabilities(self) -> DeploymentCapabilities {
        self.snapshot
            .map_or(DeploymentCapabilities::LOCAL, |s| s.capabilities)
    }

    /// Signing in is an entry point, never a grant. Native deployment
    /// discovery starts only after login, so a missing answer cannot gate
    /// the sign-in button. Once signed in, wait for a positive answer.
    pub fn cloud_setup_visible(self, signed_in: bool) -> bool {
        self.snapshot
            .map_or(!signed_in && !self.stale, |s| s.directories.cloud())
    }

    pub fn pending(self) -> bool {
        self.snapshot.is_none() && !self.stale
    }

    /// A definitive Cloud withdrawal evicts persistent directory hints too.
    /// Unknown or loading is not a withdrawal and cannot start a new read.
    pub fn cloud_withdrawn(self) -> bool {
        self.snapshot.is_some_and(|d| !d.directories.cloud())
    }

    pub fn unavailable(self) -> bool {
        self.snapshot
            .map_or(self.stale, |s| s.source == Source::Denied)
    }
}

pub struct DeploymentMonitor {
    account: Option<watch::Receiver<Snapshot>>,
    state: watch::Receiver<(Option<Binding>, DeploymentStatus)>,
    retry: watch::Sender<()>,
    last_focus: std::sync::Mutex<Option<std::time::Instant>>,
    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    fixture: Option<watch::Sender<(Option<Binding>, DeploymentStatus)>>,
}

impl DeploymentMonitor {
    pub fn start(broker: &Broker) -> Self {
        Self::start_on(broker, po_transport::relay::runtime().handle())
    }

    pub fn start_on(broker: &Broker, runtime: &Handle) -> Self {
        let account = broker.subscribe();
        let (publish, state) = watch::channel((None, DeploymentStatus::default()));
        let (retry, wake) = watch::channel(());
        runtime.spawn(follow(account.clone(), wake, publish, |env| async move {
            tokio::task::spawn_blocking(move || Deployment::probe(&env))
                .await
                .ok()
                .flatten()
        }));
        Self {
            account: Some(account),
            state,
            retry,
            last_focus: Default::default(),
            #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
            fixture: None,
        }
    }

    pub fn current(&self) -> DeploymentStatus {
        let (login, status) = &*self.state.borrow();
        if let Some(account) = &self.account
            && account.borrow().signed_in_binding() != login.as_ref()
        {
            return DeploymentStatus::default();
        }
        *status
    }

    pub fn subscribe(&self) -> watch::Receiver<(Option<Binding>, DeploymentStatus)> {
        self.state.clone()
    }

    /// Multiple desktop windows may activate together. Keep foreground
    /// refresh bounded independently of manual retry and the backoff timer.
    pub fn foreground(&self) {
        if self
            .account
            .as_ref()
            .is_none_or(|a| a.borrow().signed_in_binding().is_none())
        {
            return;
        }
        let mut last = self.last_focus.lock().unwrap();
        if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(10)) {
            *last = Some(std::time::Instant::now());
            self.refresh();
        }
    }

    /// A manual retry interrupts the timer. Multiple requests share the probe
    /// already in progress, including its following inventory notification.
    pub fn refresh(&self) -> bool {
        self.retry.send(()).is_ok()
    }

    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    pub fn fixture(flags: DeploymentCapabilities) -> Self {
        let (publish, state) = watch::channel((None, DeploymentStatus::default()));
        let monitor = Self {
            account: None,
            state,
            retry: watch::channel(()).0,
            last_focus: Default::default(),
            fixture: Some(publish),
        };
        monitor.set_fixture(flags);
        monitor
    }

    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    pub fn set_fixture(&self, flags: DeploymentCapabilities) {
        self.set_fixture_status(DeploymentStatus {
            snapshot: Some(Deployment::new(Source::Published, flags)),
            stale: false,
        });
    }

    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    pub fn set_fixture_status(&self, status: DeploymentStatus) {
        self.fixture
            .as_ref()
            .expect("fixture only")
            .send_replace((None, status));
    }
}

pub(super) async fn follow<F, Fut>(
    mut account: watch::Receiver<Snapshot>,
    mut wake: watch::Receiver<()>,
    publish: watch::Sender<(Option<Binding>, DeploymentStatus)>,
    probe: F,
) where
    F: Fn(Environment) -> Fut,
    Fut: std::future::Future<Output = Option<Deployment>>,
{
    // Only the public deployment policy survives login changes. Results are
    // always tagged with the initiating login before clients can consume them.
    let environment = account.borrow().environment.clone();
    let mut last = Deployment::offline(&environment);
    loop {
        let binding = account.borrow_and_update().signed_in_binding().cloned();
        let Some(binding) = binding else {
            publish.send_if_modified(|state| {
                if state.0.is_none() {
                    return false;
                }
                *state = (None, DeploymentStatus::default());
                true
            });
            tokio::select! {
                _ = publish.closed() => return,
                event = wake.changed() => if event.is_err() { return },
                event = account.changed() => if event.is_err() { return },
            }
            continue;
        };
        if binding.environment != environment {
            return;
        }
        let mut failures = 0u32;
        loop {
            let response = tokio::select! {
                biased;
                _ = publish.closed() => return,
                ended = account.wait_for(|s| s.signed_in_binding() != Some(&binding)) => {
                    if ended.is_err() { return; }
                    break;
                }
                response = probe(environment.clone()) => response,
            };
            if account.borrow().signed_in_binding() != Some(&binding) {
                break;
            }
            let update = Deployment::reconcile(last, response);
            let delay = if let Some(snapshot) = update {
                last = Some(snapshot);
                failures = 0;
                snapshot.refresh_after_ms
            } else {
                failures = failures.saturating_add(1);
                retry_after_ms(failures)
            };
            wake.borrow_and_update();
            publish.send_replace((
                Some(binding.clone()),
                DeploymentStatus {
                    snapshot: last,
                    stale: update.is_none(),
                },
            ));
            tokio::select! {
                _ = publish.closed() => return,
                ended = account.wait_for(|s| s.signed_in_binding() != Some(&binding)) => {
                    if ended.is_err() { return; }
                    break;
                }
                event = wake.changed() => if event.is_err() { return },
                _ = tokio::time::sleep(Duration::from_millis(delay.into())) => (),
            }
        }
    }
}
