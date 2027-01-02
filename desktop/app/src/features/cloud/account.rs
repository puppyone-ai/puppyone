//! App-owned public authentication projection. Views never receive credentials.
//!
//! The account is one app global, reached only through this module's
//! entries: [`account`] (the entity, to observe or read its public
//! snapshot), [`snapshot`], [`observe`], [`broker_and_binding`] (for Cloud
//! requests made on the account's behalf) and the sign-in commands. No
//! other module names the global.
use gpui::*;
pub use po_client::cloud_access::account::Status;
use po_client::application::deployment::{DeploymentCapabilities, DeploymentMonitor, DeploymentStatus};
use po_client::cloud_access::account::{Broker, Environment, Error, Snapshot};
use std::sync::Arc;

struct CloudAccountService(Entity<CloudAccount>);
impl Global for CloudAccountService {}
pub struct CloudAccount {
    pub snapshot: Option<Snapshot>,
    deployment: Option<DeploymentMonitor>,
    pub unavailable: Option<Error>,
    broker: Option<Arc<Broker>>,
    pub closing: bool,
    close_ready: bool,
    close_error: Option<Error>,
}
impl CloudAccount {
    fn new(enabled: bool, cx: &mut Context<Self>) -> Self {
        let configured = if enabled {
            Environment::configured().and_then(Broker::desktop)
        } else {
            Err(Error::Unsupported)
        };
        let (broker, browser) = match configured {
            Ok(value) => value,
            Err(error) => {
                return Self {
                    snapshot: None,
                    unavailable: Some(error),
                    deployment: None,
                    broker: None,
                    closing: false,
                    close_ready: true,
                    close_error: None,
                };
            }
        };
        let monitor = DeploymentMonitor::start(&broker);
        let mut capabilities = monitor.subscribe();
        cx.spawn(async move |this, cx| {
            let mut previous = (None, DeploymentStatus::default());
            while capabilities.changed().await.is_ok() {
                let next = capabilities.borrow_and_update().clone();
                if next != previous && this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
                previous = next;
            }
        })
        .detach();
        Self::attach(broker, browser, monitor, cx)
    }

    fn attach(
        broker: Arc<Broker>,
        browser: async_channel::Receiver<po_client::cloud_access::account::BrowserEvent>,
        monitor: DeploymentMonitor,
        cx: &mut Context<Self>,
    ) -> Self {
        let updates = broker.subscribe();
        // Only a fresh broker needs to load the saved login. Reattaching
        // to a signed-in broker must not momentarily withdraw its binding.
        if updates.borrow().status == Status::SignedOut {
            broker.restore();
        }
        Self::observe_broker(broker, browser, updates, monitor, cx)
    }

    fn observe_broker(
        broker: Arc<Broker>,
        browser: async_channel::Receiver<po_client::cloud_access::account::BrowserEvent>,
        mut updates: tokio::sync::watch::Receiver<Snapshot>,
        monitor: DeploymentMonitor,
        cx: &mut Context<Self>,
    ) -> Self {
        let snapshot = Some(updates.borrow_and_update().clone());
        cx.spawn(async move |this, cx| {
            while updates.changed().await.is_ok() {
                let snapshot = updates.borrow_and_update().clone();
                if this
                    .update(cx, |s, cx| {
                        if s.broker.as_ref().is_some_and(|b| b.current(snapshot.epoch)) {
                            s.snapshot = Some(snapshot);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(event) = browser.recv().await {
                if this
                    .update(cx, |s, cx| {
                        if s.broker.as_ref().is_some_and(|b| b.browser_current(&event)) {
                            cx.open_url(&event.url);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        // "Return to PuppyOne Desktop": the app and its key window come
        // forward.
        let reveal = po_client::cloud_access::account::reveal_requests();
        cx.spawn(async move |_, cx| {
            while reveal.recv().await.is_ok() {
                cx.update(|cx| {
                    cx.activate(true);
                    if let Some(window) =
                        cx.active_window().or_else(|| cx.windows().first().copied())
                    {
                        let _ = window.update(cx, |_, window, _| window.activate_window());
                    }
                });
            }
        })
        .detach();
        let weak = Arc::downgrade(&broker);
        cx.on_app_quit(move |_, _| {
            let completion = weak.upgrade().map(|b| b.shutdown_and_drain());
            async move {
                if let Some(completion) = completion {
                    let _ = completion.recv().await;
                }
            }
        })
        .detach();
        Self {
            snapshot,
            unavailable: None,
            deployment: Some(monitor),
            broker: Some(broker),
            closing: false,
            close_ready: false,
            close_error: None,
        }
    }
    fn prepare_close(&mut self, cx: &mut Context<Self>) -> Result<bool, Error> {
        if let Some(error) = self.close_error.take() {
            return Err(error);
        }
        if self.close_ready {
            return Ok(true);
        }
        if !self.closing {
            let Some(broker) = &self.broker else {
                self.close_ready = true;
                return Ok(true);
            };
            self.closing = true;
            let completion = broker.prepare_close();
            cx.spawn(async move |this, cx| {
                let result = completion.recv().await.unwrap_or(Err(Error::SecureStorage));
                let _ = this.update(cx, |s, cx| {
                    s.closing = result.is_ok();
                    s.close_ready = result.is_ok();
                    s.close_error = result.err();
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
        }
        Ok(false)
    }
    fn admitted(&self) -> Option<&Arc<Broker>> {
        self.broker
            .as_ref()
            .filter(|_| !self.closing && !self.close_ready)
    }
    pub fn sign_out(&self) {
        if let Some(broker) = self.admitted() {
            broker.sign_out();
        }
    }
    pub fn retry(&self) {
        if let Some(broker) = self.admitted() {
            broker.restore();
        }
    }
}
impl Drop for CloudAccount {
    fn drop(&mut self) {
        if let Some(broker) = &self.broker {
            broker.shutdown();
        }
    }
}
/// Runs `on_change` whenever the account changes: its snapshot, or the
/// account itself when the service is installed or replaced (a window may
/// open before the account owner exists).
pub fn observe<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    on_change: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> Subscription {
    let on_change = std::rc::Rc::new(on_change);
    let current = std::rc::Rc::new(std::cell::RefCell::new(None::<Subscription>));
    let attach = {
        let (on_change, current) = (on_change.clone(), current.clone());
        move |window: &mut Window, cx: &mut Context<V>| {
            let account = cx.try_global::<CloudAccountService>().map(|s| s.0.clone());
            let subscription = account.map(|account| {
                let on_change = on_change.clone();
                cx.observe_in(&account, window, move |v, _, window, cx| {
                    on_change(v, window, cx)
                })
            });
            *current.borrow_mut() = subscription;
        }
    };
    attach(window, cx);
    cx.observe_global_in::<CloudAccountService>(window, move |v, window, cx| {
        attach(window, cx);
        on_change(v, window, cx);
    })
}
/// The account, once the app installed it (Cloud on and configured).
pub fn account(cx: &App) -> Option<Entity<CloudAccount>> {
    cx.try_global::<CloudAccountService>().map(|s| s.0.clone())
}
/// Whether the app has an account owner: Cloud is on and configured.
pub fn available(cx: &App) -> bool {
    cx.has_global::<CloudAccountService>()
}
/// Public deployment limits only. User preferences and server ACLs still apply.
pub fn deployment(cx: &App) -> DeploymentStatus {
    account(cx)
        .and_then(|a| a.read(cx).deployment.as_ref().map(DeploymentMonitor::current))
        .unwrap_or_default()
}

pub fn capabilities(cx: &App) -> DeploymentCapabilities {
    deployment(cx).capabilities()
}

pub fn foreground(cx: &App) {
    if let Some(account) = account(cx)
        && let Some(monitor) = &account.read(cx).deployment
    {
        monitor.foreground();
    }
}

pub fn retry_deployment(cx: &App) {
    if let Some(account) = account(cx)
        && let Some(monitor) = &account.read(cx).deployment
    {
        monitor.refresh();
    }
}

/// The account's public snapshot, once the Broker has reported one.
pub fn snapshot(cx: &App) -> Option<Snapshot> {
    cx.try_global::<CloudAccountService>()?
        .0
        .read(cx)
        .snapshot
        .clone()
}
/// The broker, signed in or not, for requests that need no account (the
/// compute directory).
pub fn broker(cx: &App) -> Option<Arc<Broker>> {
    cx.try_global::<CloudAccountService>()?
        .0
        .read(cx)
        .broker
        .clone()
}
/// The broker and the signed-in binding, for Cloud requests made on the
/// account's behalf (catalog, opening). `None` while signed out.
pub fn broker_and_binding(
    cx: &App,
) -> Option<(
    Arc<Broker>,
    po_client::cloud_access::account::model::Binding,
)> {
    let account = cx.try_global::<CloudAccountService>()?.0.read(cx);
    let displayed = account.snapshot.as_ref()?.signed_in_binding()?;
    let broker = account.broker.as_ref()?;
    let current = broker.signed_in_binding()?;
    (displayed == &current).then(|| (broker.clone(), current))
}
/// Picker tests start with a fully authenticated account.
#[cfg(test)]
pub(crate) fn install_signed_in_fixture(cx: &mut App) {
    let (broker, browser) = po_client::cloud_access::account::account_fixture();
    install_fixture(broker, browser, cx);
    assert_eq!(status(cx), Some(Status::Authenticated));
    assert!(has_account(cx));
}

/// Tests and dev captures: sign this app in through a fixture broker.
#[cfg(any(test, feature = "dev-capture"))]
pub fn install_fixture(
    broker: Arc<Broker>,
    browser: async_channel::Receiver<po_client::cloud_access::account::BrowserEvent>,
    cx: &mut App,
) -> Entity<CloudAccount> {
    let account = cx.new(|cx| CloudAccount::attach(broker, browser, DeploymentMonitor::fixture(DeploymentCapabilities::LEGACY), cx));
    cx.set_global(CloudAccountService(account.clone()));
    account
}
#[cfg(test)]
pub(crate) fn fixture_deployment(status: DeploymentStatus, cx: &mut App) {
    account(cx).unwrap().update(cx, |account, cx| {
        account.deployment.as_ref().unwrap().set_fixture_status(status);
        cx.notify();
    });
}

/// The configured Cloud environment, signed in or not.
pub fn environment(cx: &App) -> Option<Environment> {
    let account = cx.try_global::<CloudAccountService>()?.0.read(cx);
    account.snapshot.as_ref().map(|s| s.environment.clone())
}
/// The account's configuration/platform error when native sign-in could not
/// start (`CloudAccount::unavailable`).
pub fn unavailable(cx: &App) -> Option<Error> {
    cx.try_global::<CloudAccountService>()?
        .0
        .read(cx)
        .unavailable
}
/// Localized user-facing message for Cloud authentication errors (#121).
/// Never exposes raw English fallback strings when the UI is in another locale,
/// and gives OS-specific next steps when system credential storage is blocked.
pub fn error_message(error: Error, status: Option<Status>) -> &'static str {
    error_message_for_os(
        error,
        status,
        crate::platform::capabilities::Capabilities::probe().os,
    )
}
pub(crate) fn error_message_for_os(
    error: Error,
    status: Option<Status>,
    os: crate::platform::os::Os,
) -> &'static str {
    po_client::cloud_access::account::error_message(error, status, os)
}
/// Starts the browser sign-in (`CloudSignedOutRoute`).
pub fn sign_in(cx: &App) {
    sign_in_or_reopen(cx);
}

/// A browser round trip may keep a display account, but its new binding
/// does not authorize requests until the broker adopts the callback.
pub fn signing_in(cx: &App) -> bool {
    status(cx) == Some(Status::SigningIn)
}
/// Starts the browser sign-in or reopens the active browser page
/// (`CloudSignInDialog`). Returns `false` when no native sign-in service is
/// installed (e.g. offline capture), so the dialog may close itself.
pub fn sign_in_or_reopen(cx: &App) -> bool {
    request_sign_in(cx, LoginIntent::SignIn)
}

/// Only the account dialog may request an explicit renewal of a refused login.
pub(crate) fn verify_access(cx: &App) -> bool {
    request_sign_in(cx, LoginIntent::VerifyAccess)
}

/// Sign-up uses the same browser flow. A second window can only reopen it.
pub fn sign_up(cx: &App) -> bool {
    request_sign_in(cx, LoginIntent::SignUp)
}

enum LoginIntent {
    SignIn,
    SignUp,
    VerifyAccess,
}

fn request_sign_in(cx: &App, intent: LoginIntent) -> bool {
    let Some(service) = cx.try_global::<CloudAccountService>() else {
        return false;
    };
    let account = service.0.read(cx);
    // Two windows can submit before the UI observes the broker's first update.
    let Some(broker) = account.admitted() else {
        return account.unavailable.is_some();
    };
    let snapshot = broker.subscribe().borrow().clone();
    match snapshot.status {
        Status::SigningIn if snapshot.can_reopen => broker.reopen(),
        Status::SigningIn => {}
        Status::SignedOut if snapshot.account.is_none() => match intent {
            LoginIntent::SignUp => broker.sign_up(),
            _ => broker.sign_in(),
        },
        Status::Authenticated | Status::Offline
            if matches!(intent, LoginIntent::VerifyAccess) && snapshot.account.is_some() =>
        {
            broker.sign_in();
        }
        _ => return false,
    }
    true
}

/// A callback may arrive before the UI observes an account change. Check
/// the broker generation as well as the account shown by this window.
pub fn binding_is_current(
    cx: &App,
    expected: &po_client::cloud_access::account::model::Binding,
) -> bool {
    broker_and_binding(cx)
        .is_some_and(|(broker, binding)| binding == *expected && broker.current(binding.epoch))
}

/// The account's sign-in status, once the Broker has reported one.
pub fn status(cx: &App) -> Option<po_client::cloud_access::account::Status> {
    let account = cx.try_global::<CloudAccountService>()?.0.read(cx);
    account.snapshot.as_ref().map(|s| s.status)
}
/// Signs the account out (the Homepage's account menu, Settings › Account).
pub fn sign_out(cx: &App) {
    if let Some(service) = cx.try_global::<CloudAccountService>() {
        service.0.read(cx).sign_out();
    }
}
/// The account is ready for computer discovery and authenticated UI.
/// An email retained for display while login changes is insufficient.
pub fn has_account(cx: &App) -> bool {
    broker_and_binding(cx).is_some()
}

/// Retain the current view until the broker resolves the login transition.
/// All requests still check the live broker through `broker_and_binding`.
pub(crate) fn establishing_login(cx: &App) -> bool {
    status(cx).is_some_and(Status::establishing_login)
}
pub fn close_ready(cx: &App) -> bool {
    cx.try_global::<CloudAccountService>()
        .is_none_or(|s| s.0.read(cx).close_ready)
}
pub fn prepare_close(cx: &mut App) -> Result<bool, Error> {
    let Some(account) = cx.try_global::<CloudAccountService>().map(|s| s.0.clone()) else {
        return Ok(true);
    };
    account.update(cx, |s, cx| s.prepare_close(cx))
}
/// The pixel lab: an available account that is signed out, with no
/// broker, vault or service behind it (the product fixture's
/// `cloud: { enabled: true, session: null }`).
#[cfg(feature = "dev-capture")]
pub fn install_offline(cx: &mut App) {
    let model = cx.new(|_| CloudAccount {
        snapshot: None,
        deployment: Some(DeploymentMonitor::fixture(DeploymentCapabilities::LEGACY)),
        unavailable: None,
        broker: None,
        closing: false,
        close_ready: true,
        close_error: None,
    });
    cx.set_global(CloudAccountService(model));
}
pub fn install(enabled: bool, cx: &mut App) {
    if !enabled {
        return;
    } // Captures never read the vault or contact a service.
    let model = cx.new(|cx| CloudAccount::new(enabled, cx));
    cx.set_global(CloudAccountService(model));
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/component/po_app/cloud/account.rs"]
mod component_tests;
