//! App-owned public authentication projection. Views never receive credentials.
//!
//! The account is one app global, reached only through this module's
//! entries: [`account`] (the entity, to observe or read its public
//! snapshot), [`snapshot`], [`observe`], [`broker_and_binding`] (for Cloud
//! requests made on the account's behalf) and the sign-in commands. No
//! other module names the global.
pub use crate::cloud::auth::Status;
use crate::cloud::auth::{Broker, Environment, Error, Snapshot};
use gpui::*;
use std::sync::Arc;

struct CloudAccountService(Entity<CloudAccount>);
impl Global for CloudAccountService {}
pub struct CloudAccount {
    pub snapshot: Option<Snapshot>,
    pub unavailable: Option<Error>,
    broker: Option<Arc<Broker>>,
    pub closing: bool,
    close_ready: bool,
    close_error: Option<Error>,
}
impl CloudAccount {
    fn new(enabled: bool, cx: &mut Context<Self>) -> Self {
        let configured = if enabled {
            Environment::configured().and_then(Broker::native)
        } else {
            Err(Error::Unsupported)
        };
        let (broker, browser) = match configured {
            Ok(value) => value,
            Err(error) => {
                return Self {
                    snapshot: None,
                    unavailable: Some(error),
                    broker: None,
                    closing: false,
                    close_ready: true,
                    close_error: None,
                };
            }
        };
        Self::attach(broker, browser, cx)
    }
    fn attach(
        broker: Arc<Broker>,
        browser: async_channel::Receiver<crate::cloud::auth::BrowserEvent>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut updates = broker.subscribe();
        broker.restore();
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
        let reveal = crate::cloud::auth::reveal_requests();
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
    pub fn sign_in(&self) {
        if let Some(broker) = self.admitted() {
            broker.sign_in();
        }
    }
    pub fn sign_out(&self) {
        if let Some(broker) = self.admitted() {
            broker.sign_out();
        }
    }
    pub fn reopen(&self) {
        if let Some(broker) = self.admitted() {
            broker.reopen();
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
pub fn broker_and_binding(cx: &App) -> Option<(Arc<Broker>, crate::cloud::auth::model::Binding)> {
    let account = cx.try_global::<CloudAccountService>()?.0.read(cx);
    let binding = account.snapshot.as_ref()?.account.as_ref()?.binding.clone();
    Some((account.broker.clone()?, binding))
}
/// Tests and dev captures: sign this app in through a fixture broker.
#[cfg(any(test, feature = "dev-capture"))]
pub fn install_fixture(
    broker: Arc<Broker>,
    browser: async_channel::Receiver<crate::cloud::auth::BrowserEvent>,
    cx: &mut App,
) -> Entity<CloudAccount> {
    let account = cx.new(|cx| CloudAccount::attach(broker, browser, cx));
    cx.set_global(CloudAccountService(account.clone()));
    account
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
    use crate::platform::os::Os;
    let key = match error {
        Error::SecureStorage if status == Some(Status::StorageBlocked) => {
            "native.auth.error.secureStorageSignOut"
        }
        Error::SecureStorage | Error::Unsupported => match os {
            Os::Macos => "native.auth.error.secureStorageMac",
            Os::Windows => "native.auth.error.secureStorageWindows",
            Os::Linux => "native.auth.error.secureStorageLinux",
            Os::Other => "native.auth.error.secureStorageGeneric",
        },
        Error::Configuration => "native.auth.error.configuration",
        Error::Unavailable => "native.auth.error.unavailable",
        Error::Timeout => "native.auth.error.timeout",
        Error::InvalidResponse => "native.auth.error.invalidResponse",
        Error::InvalidCredentials => "native.auth.error.invalidCredentials",
        Error::SessionChanged => "native.auth.error.sessionChanged",
        Error::Cancelled => "native.auth.error.cancelled",
        Error::Expired => "native.auth.error.expired",
        Error::NoProviders => "native.auth.error.noProviders",
        Error::RemoteLogoutUnavailable => "native.auth.error.remoteLogoutUnavailable",
        Error::Http(_) | Error::Service(_, _) | Error::Response(..) => {
            "native.auth.error.requestFailed"
        }
        Error::OutcomeUnknown => "native.auth.error.outcomeUnknown",
    };
    crate::localization::t(key)
}
/// Starts the browser sign-in (`CloudSignedOutRoute`).
pub fn sign_in(cx: &App) {
    if let Some(service) = cx.try_global::<CloudAccountService>() {
        service.0.read(cx).sign_in();
    }
}
/// Starts the browser sign-in or reopens the active browser page
/// (`CloudSignInDialog`). Returns `false` when no native sign-in service is
/// installed (e.g. offline capture), so the dialog may close itself.
pub fn sign_in_or_reopen(cx: &App) -> bool {
    let Some(service) = cx.try_global::<CloudAccountService>() else {
        return false;
    };
    let account = service.0.read(cx);
    if account.admitted().is_none() {
        return account.unavailable.is_some();
    }
    if account
        .snapshot
        .as_ref()
        .is_some_and(|s| s.status == Status::SigningIn && s.can_reopen)
    {
        account.reopen();
    } else if account
        .snapshot
        .as_ref()
        .is_none_or(|s| s.status != Status::SigningIn)
    {
        account.sign_in();
    }
    true
}
/// The account's sign-in status, once the Broker has reported one.
pub fn status(cx: &App) -> Option<crate::cloud::auth::Status> {
    let account = cx.try_global::<CloudAccountService>()?.0.read(cx);
    account.snapshot.as_ref().map(|s| s.status)
}
/// Signs the account out (the Homepage's account menu, Settings › Account).
pub fn sign_out(cx: &App) {
    if let Some(service) = cx.try_global::<CloudAccountService>() {
        service.0.read(cx).sign_out();
    }
}
pub fn has_account(cx: &App) -> bool {
    cx.try_global::<CloudAccountService>().is_some_and(|s| {
        s.0.read(cx)
            .snapshot
            .as_ref()
            .is_some_and(|v| v.account.is_some())
    })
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
mod component_tests {
    use super::*;
    use core::prelude::v1::test;
    #[gpui::test]
    fn public_account_projection_observes_restore_and_logout_without_a_native_vault(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            install(false, cx);
            assert!(cx.try_global::<CloudAccountService>().is_none());
        });
        let (broker, browser) = crate::cloud::auth::account_fixture();
        let account = cx.new(|cx| CloudAccount::attach(broker, browser, cx));
        cx.update(|cx| cx.set_global(CloudAccountService(account.clone())));
        for expected in [Status::Authenticated, Status::SignedOut] {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
            loop {
                cx.run_until_parked();
                if account.read_with(cx, |s, _| {
                    s.snapshot.as_ref().is_some_and(|v| v.status == expected)
                }) {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            account.read_with(cx, |s, _| {
                let snapshot = s.snapshot.as_ref().unwrap();
                if expected == Status::Authenticated {
                    assert_eq!(
                        snapshot.account.as_ref().unwrap().email,
                        "alice@example.test"
                    );
                } else {
                    assert!(snapshot.account.is_none());
                }
            });
            cx.update(|cx| assert_eq!(has_account(cx), expected == Status::Authenticated));
            if expected == Status::Authenticated {
                account.update(cx, |s, _| s.sign_out());
            }
        }
        account.update(cx, |s, cx| assert!(!s.prepare_close(cx).unwrap()));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while !account.read_with(cx, |s, _| s.close_ready) {
            cx.run_until_parked();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        account.update(cx, |s, cx| {
            assert!(s.prepare_close(cx).unwrap());
            assert!(s.admitted().is_none());
        });
    }

    #[test]
    fn localized_cloud_auth_error_messages_give_actionable_os_guidance() {
        use crate::platform::os::Os;
        let prev = crate::localization::current_code();
        crate::localization::set_current("zh-Hans");
        let mac_zh = error_message_for_os(Error::SecureStorage, Some(Status::SignedOut), Os::Macos);
        assert!(mac_zh.contains("钥匙串访问"), "{mac_zh}");
        let win_zh = error_message_for_os(Error::Unsupported, Some(Status::SignedOut), Os::Windows);
        assert!(win_zh.contains("Windows 凭据管理器"), "{win_zh}");
        let linux_zh =
            error_message_for_os(Error::SecureStorage, Some(Status::SignedOut), Os::Linux);
        assert!(linux_zh.contains("GNOME Keyring"), "{linux_zh}");
        let signout_zh = error_message_for_os(
            Error::SecureStorage,
            Some(Status::StorageBlocked),
            Os::Macos,
        );
        assert!(signout_zh.contains("退出登录"), "{signout_zh}");

        crate::localization::set_current("en");
        let mac_en = error_message_for_os(Error::SecureStorage, Some(Status::SignedOut), Os::Macos);
        assert!(mac_en.contains("Keychain Access"), "{mac_en}");
        crate::localization::set_current(&prev);
    }
}
