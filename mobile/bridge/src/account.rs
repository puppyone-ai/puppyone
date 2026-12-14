//! The account: the core's auth Broker, exactly as desktop uses it. Sign-in
//! is the Broker's loopback PKCE flow; the only phone-specific part is that
//! the app, not the core, opens the sign-in page (and closes it after).

use std::sync::Arc;

use po_platform::platform::credentials::{self, CredentialStore, Namespace};
use po_platform::platform::unsupported::Availability;
use po_platform::platform::os::Os;
use po_workspace::cloud::auth::{self as auth, BrowserEvent, Status};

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
                crate::files::clear(&s);
                s.agents.clear_all();
                s.events.changed(Change::AccountReset);
            }
            s.events.changed(Change::Account);
            if binding.is_some() && binding != previous {
                crate::places::refresh(&s);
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
mod unit_tests {
    use super::*;
    use crate::Change;
    use po_client::features::session_ports::cloud_computer::Pace;
    use po_workspace::cloud::auth::{account_fixture, sign_in_fixture};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    struct FakeSecureStore {
        entries: Mutex<HashMap<String, Vec<u8>>>,
        reject_writes: bool,
    }

    impl FakeSecureStore {
        fn new(reject_writes: bool) -> Arc<Self> {
            Arc::new(Self {
                entries: Mutex::new(HashMap::new()),
                reject_writes,
            })
        }
    }

    impl SecureStore for FakeSecureStore {
        fn get(&self, key: String) -> Option<Vec<u8>> {
            self.entries.lock().unwrap().get(&key).cloned()
        }
        fn set(&self, key: String, value: Vec<u8>) -> bool {
            if self.reject_writes {
                return false;
            }
            self.entries.lock().unwrap().insert(key, value);
            true
        }
        fn delete(&self, key: String) -> bool {
            self.entries.lock().unwrap().remove(&key).is_some()
        }
    }

    struct NoopEvents;
    impl crate::MobileEvents for NoopEvents {
        fn changed(&self, _change: Change) {}
    }

    fn shared_with(broker: Arc<po_workspace::cloud::auth::Broker>) -> Shared {
        Shared {
            broker,
            events: Arc::new(NoopEvents),
            places: Mutex::new(crate::places::State::default()),
            files: Mutex::default(),
            agents: crate::agents::AgentsCore::new(Pace::FAST),
        }
    }

    fn wait_for(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while !pred() {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    #[test]
    fn app_store_namespaces_keys_and_handles_write_refusal() {
        let backing = FakeSecureStore::new(false);
        let store = AppStore(backing.clone());
        assert_eq!(store.availability(), Availability::Available);
        assert_eq!(store.get(Namespace::CloudSignIn, "acct-1").unwrap(), None);

        store.set(Namespace::CloudSignIn, "acct-1", b"secret-bytes").unwrap();
        let expected_key = format!("{}/acct-1", Namespace::CloudSignIn.service_name());
        assert_eq!(
            backing.entries.lock().unwrap().get(&expected_key).map(Vec::as_slice),
            Some(b"secret-bytes".as_slice())
        );
        assert_eq!(
            store.get(Namespace::CloudSignIn, "acct-1").unwrap(),
            Some(b"secret-bytes".to_vec())
        );

        store.delete(Namespace::CloudSignIn, "acct-1").unwrap();
        assert_eq!(store.get(Namespace::CloudSignIn, "acct-1").unwrap(), None);

        let refusing = AppStore(FakeSecureStore::new(true));
        let err = refusing.set(Namespace::CloudSignIn, "acct-1", b"x").unwrap_err();
        assert!(matches!(err, credentials::Error::Backend(_)));
    }

    #[test]
    fn view_maps_signed_out_signing_in_error_and_signed_in_states() {
        let (broker, _browser, control) = sign_in_fixture();
        let shared = shared_with(broker.clone());
        let initial = view(&shared);
        assert_eq!(initial.state, AccountState::SignedOut);
        assert_eq!(initial.email, None);
        assert_eq!(initial.error, None);

        broker.sign_in();
        assert!(
            wait_for(Duration::from_secs(5), || view(&shared).state == AccountState::SigningIn),
            "expected SigningIn, got {:?}",
            view(&shared)
        );

        control.fail(auth::Error::Unavailable);
        assert!(
            wait_for(Duration::from_secs(5), || {
                let info = view(&shared);
                info.state == AccountState::SignedOut && info.error.is_some()
            }),
            "expected SignedOut with error, got {:?}",
            view(&shared)
        );

        control.complete("alice");
        let signed = view(&shared);
        assert_eq!(signed.state, AccountState::SignedIn);
        assert!(signed.email.as_deref().is_some_and(|e| e.contains("alice")));

        let (signed_broker, _browser2) = account_fixture();
        let signed_shared = shared_with(signed_broker);
        assert_eq!(view(&signed_shared).state, AccountState::SignedIn);
    }
}
