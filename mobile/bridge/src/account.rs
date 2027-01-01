//! The account: the core's auth Broker, exactly as desktop uses it. Sign-in
//! is the Broker's loopback PKCE flow; the only phone-specific part is that
//! the app, not the core, opens the sign-in page (and closes it after).

use std::sync::Arc;

use po_platform::platform::credentials::{self, CredentialStore, Namespace};
use po_platform::platform::unsupported::Availability;
use po_platform::platform::os::Os;
use po_client::cloud_access::account::{self as auth, BrowserEvent, Status};

use sha2::{Digest, Sha256};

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
    /// Opaque, process-local identity of an established binding. Never
    /// persist this or use it as a credential, user id, or file owner key.
    pub login: Option<String>,
    pub email: Option<String>,
    /// A short, fixed reason when the last attempt failed.
    pub error: Option<String>,
}

/// Native caches belong to one login, even while restoration temporarily
/// suspends access. A missed intermediate notification must not let the
/// next login inherit that cache, even when the email is unchanged.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct AccountTransition {
    /// Pass this value as previous on the next notification.
    pub login: Option<String>,
    /// Whether the native app may activate account-scoped features.
    pub signed_in: bool,
    /// Discard the previous login's resources before applying this snapshot.
    pub reset: bool,
}

#[uniffi::export]
pub fn account_transition(previous: Option<String>, account: AccountInfo) -> AccountTransition {
    if account.state == AccountState::Restoring {
        return AccountTransition {
            login: previous,
            signed_in: false,
            reset: false,
        };
    }
    let login = match account.state {
        AccountState::SignedIn | AccountState::Offline => account.login.filter(|id| !id.is_empty()),
        _ => None,
    };
    AccountTransition {
        reset: previous.is_some() && previous != login,
        signed_in: login.is_some(),
        login,
    }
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
    // Include the broker instance and epoch as well as the owner. A token
    // refresh can replace the owner while the broker advances its epoch.
    let login = s.signed_in_binding().map(|binding| {
        hex::encode(Sha256::digest(format!(
            "{}\0{}\0{}\0{}",
            binding.instance,
            binding.epoch,
            binding.environment.api(),
            binding.user,
        )))
    });
    AccountInfo {
        state,
        login,
        email: s.account.map(|a| a.email),
        error: s
            .error
            .map(|e| auth::error_message(e, Some(s.status), Os::Other).to_owned()),
    }
}

/// Pull-to-refresh interrupts the Application timer. The deployment feed
/// notifies both inventories after the shared probe completes.
pub(crate) fn refresh_computers(shared: &Arc<Shared>) {
    if shared.broker.signed_in_binding().is_some() && !shared.deployment.refresh() {
        refresh_directories(shared);
    }
}

fn refresh_directories(shared: &Arc<Shared>) {
    if !shared.directories().cloud() {
        crate::files::account_changed(shared);
        shared.agents.clear_all();
    }
    crate::places::refresh(shared);
    crate::personal::refresh(shared);
}

/// Track both watches together. A deployment arriving during a login switch
/// cannot repopulate the old account or race the new account's reset.
pub(crate) fn start(shared: &Arc<Shared>, browser: async_channel::Receiver<BrowserEvent>) {
    let rt = crate::runtime::get();
    let owner = Arc::downgrade(shared);
    let mut updates = shared.broker.subscribe();
    let mut deployment = shared.deployment.subscribe();
    // Start restoration before the watcher can read a pre-restoration login.
    // Otherwise a coalesced watch update can hide the temporary loss of
    // access and leave a synchronously cleared directory idle.
    shared.broker.restore();
    rt.spawn(async move {
        let mut previous = None;
        let mut account_changed = true;
        loop {
            let Some(s) = owner.upgrade() else { break };
            let (status, binding) = {
                let account = updates.borrow_and_update();
                (account.status, account.signed_in_binding().cloned())
            };
            let switched = previous != binding;
            if account_changed || switched {
                if status != Status::SigningIn {
                    s.events.changed(Change::CloseBrowser);
                }
                if previous.is_some() && switched {
                    crate::places::clear(&s);
                    s.personal_connections.lock().unwrap().clear();
                    crate::files::account_changed(&s);
                    s.agents.clear_all();
                }
                s.events.changed(Change::Account);
            }
            let refreshed = deployment.borrow_and_update().has_changed() || !account_changed;
            if binding.is_some() && (switched || refreshed) {
                refresh_directories(&s);
            }
            previous = binding;
            drop(s);
            account_changed = tokio::select! {
                result = updates.changed() => if result.is_err() { break } else { true },
                result = deployment.changed() => if result.is_err() { break } else { false },
            };
        }
    });
    let owner = Arc::downgrade(shared);
    rt.spawn(async move {
        while let Ok(event) = browser.recv().await {
            let Some(s) = owner.upgrade() else { break };
            if s.broker.browser_current(&event) {
                s.events.changed(Change::OpenUrl { url: event.url.clone() });
            }
        }
    });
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
