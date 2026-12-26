//! The account: the core's auth Broker, exactly as desktop uses it. Sign-in
//! is the Broker's loopback PKCE flow; the only phone-specific part is that
//! the app, not the core, opens the sign-in page (and closes it after).

use std::sync::Arc;

use po_platform::platform::credentials::{self, CredentialStore, Namespace};
use po_platform::platform::unsupported::Availability;
use po_platform::platform::os::Os;
use po_client::cloud_access::account::{self as auth, BrowserEvent, Status};

use crate::{Change, SecureStore, Shared};

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum AccountState {
    SignedOut,
    /// Reading the saved sign-in at launch.
    Restoring,
    SigningIn,
    SignedIn,
    /// Signed in, but the Cloud cannot be reached right now.
    Offline,
    /// The device's secure storage refused the sign-in.
    Blocked,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct AccountInfo {
    pub state: AccountState,
    pub email: Option<String>,
    /// A short, fixed reason when the last attempt failed.
    pub error: Option<String>,
}

pub(crate) fn view(shared: &Shared) -> AccountInfo {
    let s = shared.broker.subscribe().borrow().clone();
    let state = match s.status {
        Status::SignedOut | Status::SigningOut => AccountState::SignedOut,
        Status::Restoring => AccountState::Restoring,
        Status::SigningIn => AccountState::SigningIn,
        Status::Authenticated | Status::Refreshing => AccountState::SignedIn,
        Status::Offline => AccountState::Offline,
        Status::StorageBlocked => AccountState::Blocked,
        #[allow(unreachable_patterns)]
        _ => AccountState::SignedOut,
    };
    AccountInfo { state, email: s.account.map(|a| a.email), error: s.error.map(|e| auth::error_message(e, Some(s.status), Os::Other).to_owned()) }
}

/// Read public deployment features off the UI thread, before inventory requests.
pub(crate) fn refresh_computers(shared: &Arc<Shared>) {
    let Some(binding) = shared.broker.signed_in_binding() else {
        return;
    };
    let env = shared.broker.subscribe().borrow().environment.clone();
    let s = shared.clone();
    crate::runtime::get().spawn_blocking(move || {
        let discovered = env.discover_capabilities();
        if s.broker.signed_in_binding().as_ref() != Some(&binding) {
            return;
        }
        if let Ok(flags) = discovered {
            *s.deployment.lock().unwrap() = flags;
        }
        crate::places::refresh(&s);
        crate::personal::refresh(&s);
    });
}

/// Follows the Broker: every snapshot is an account change; signing in loads
/// the account's places; each sign-in page the Broker asks for goes to the app.
pub(crate) fn start(shared: &Arc<Shared>, browser: async_channel::Receiver<BrowserEvent>) {
    let rt = crate::runtime::get();
    let s = shared.clone();
    let mut updates = shared.broker.subscribe();
    rt.spawn(async move {
        let mut previous = None;
        loop {
            let status = updates.borrow_and_update().status;
            let signed_in = matches!(status, Status::Authenticated | Status::Refreshing | Status::Offline);
            if status != Status::SigningIn {
                s.events.changed(Change::CloseBrowser);
            }
            let binding = signed_in.then(|| s.broker.signed_in_binding()).flatten();
            if previous.is_some() && previous != binding {
                crate::places::clear(&s);
                crate::files::account_changed(&s);
                s.agents.clear_all();
                s.events.changed(Change::AccountReset);
            }
            s.events.changed(Change::Account);
            if binding.is_some() && binding != previous {
                refresh_computers(&s);
            }
            previous = binding;
            if updates.changed().await.is_err() {
                break;
            }
        }
    });
    let s = shared.clone();
    rt.spawn(async move {
        while let Ok(event) = browser.recv().await {
            if s.broker.browser_current(&event) {
                s.events.changed(Change::OpenUrl { url: event.url.clone() });
            }
        }
    });
    shared.broker.restore();
}

// MARK: Android's secure store

struct AppStore(Arc<dyn SecureStore>);

fn key(ns: Namespace, account: &str) -> String {
    format!("{}/{account}", ns.service_name())
}

impl CredentialStore for AppStore {
    fn get(&self, ns: Namespace, account: &str) -> Result<Option<Vec<u8>>, credentials::Error> {
        Ok(self.0.get(key(ns, account)))
    }
    fn set(&self, ns: Namespace, account: &str, secret: &[u8]) -> Result<(), credentials::Error> {
        if self.0.set(key(ns, account), secret.to_vec()) { Ok(()) } else { Err(credentials::Error::Backend("app store refused".into())) }
    }
    fn delete(&self, ns: Namespace, account: &str) -> Result<(), credentials::Error> {
        self.0.delete(key(ns, account)).then_some(())
            .ok_or_else(|| credentials::Error::Backend("app store refused deletion".into()))
    }
    fn availability(&self) -> Availability {
        Availability::Available
    }
}

pub(crate) fn install_store(store: Arc<dyn SecureStore>) {
    credentials::install(Arc::new(AppStore(store)));
}

#[cfg(test)]
#[path = "../../../tests/regression/workbench/unit/po_mobile/account.rs"]
mod unit_tests;
