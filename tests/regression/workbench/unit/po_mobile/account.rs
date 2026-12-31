use super::*;
use crate::Change;
use po_client::cloud_access::account::{account_fixture, sign_in_fixture};
use po_client::application::computers::cloud::Pace;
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

fn shared_with(broker: Arc<po_client::cloud_access::account::Broker>) -> Shared {
    Shared {
        personal_connections: std::sync::Mutex::default(),
        deployment: po_client::application::deployment::DeploymentMonitor::fixture(
            po_client::cloud_access::account::deployment::DeploymentCapabilities::LEGACY,
        ),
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

    store
        .set(Namespace::CloudSignIn, "acct-1", b"secret-bytes")
        .unwrap();
    let expected_key = format!("{}/acct-1", Namespace::CloudSignIn.service_name());
    assert_eq!(
        backing
            .entries
            .lock()
            .unwrap()
            .get(&expected_key)
            .map(Vec::as_slice),
        Some(b"secret-bytes".as_slice())
    );
    assert_eq!(
        store.get(Namespace::CloudSignIn, "acct-1").unwrap(),
        Some(b"secret-bytes".to_vec())
    );

    store.delete(Namespace::CloudSignIn, "acct-1").unwrap();
    assert_eq!(store.get(Namespace::CloudSignIn, "acct-1").unwrap(), None);

    let refusing = AppStore(FakeSecureStore::new(true));
    let err = refusing
        .set(Namespace::CloudSignIn, "acct-1", b"x")
        .unwrap_err();
    assert!(matches!(err, credentials::Error::Backend(_)));
}

#[test]
fn view_maps_signed_out_signing_in_error_and_signed_in_states() {
    let (broker, _browser, control) = sign_in_fixture();
    let shared = shared_with(broker.clone());
    let initial = view(&shared);
    assert_eq!(initial.state, AccountState::SignedOut);
    assert_eq!(initial.login, None);
    assert_eq!(initial.email, None);
    assert_eq!(initial.error, None);

    broker.sign_in();
    assert!(
        wait_for(Duration::from_secs(5), || view(&shared).state
            == AccountState::SigningIn),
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
    assert!(signed.login.is_some());
    assert_eq!(signed.login, view(&shared).login);
    broker.sign_out();
    assert!(wait_for(Duration::from_secs(5), || view(&shared).login.is_none()));
    control.complete("alice");
    let replacement = view(&shared);
    assert_eq!(replacement.email, signed.email);
    assert_ne!(replacement.login, signed.login);
    let next = account_transition(signed.login, replacement);
    assert!(next.reset && next.signed_in);
    assert!(signed.email.as_deref().is_some_and(|e| e.contains("alice")));

    let (signed_broker, _browser2) = account_fixture();
    let signed_shared = shared_with(signed_broker);
    assert_eq!(view(&signed_shared).state, AccountState::SignedIn);
}

#[test]
fn restoration_suspends_access_until_its_login_resumes_or_is_discarded() {
    let snapshot = |state, login: Option<&str>| AccountInfo {
        state,
        login: login.map(str::to_owned),
        email: Some("same@example.org".into()),
        error: None,
    };
    let signed = snapshot(AccountState::SignedIn, Some("one"));
    let first = account_transition(None, signed.clone());
    assert!(first.signed_in && !first.reset);
    let offline = account_transition(first.login, snapshot(AccountState::Offline, Some("one")));
    assert!(offline.signed_in && !offline.reset);
    let suspended = account_transition(offline.login, snapshot(AccountState::Restoring, None));
    assert_eq!(suspended.login.as_deref(), Some("one"));
    assert!(!suspended.signed_in && !suspended.reset);

    let resumed = account_transition(suspended.login.clone(), signed);
    assert!(resumed.signed_in && !resumed.reset);
    for state in [AccountState::Blocked, AccountState::SignedOut, AccountState::SigningIn] {
        let terminal = snapshot(state, Some("one"));
        let end = account_transition(suspended.login.clone(), terminal.clone());
        assert!(end.reset && !end.signed_in && end.login.is_none());
        assert!(!account_transition(end.login, terminal).reset);
    }
    let missing = account_transition(suspended.login.clone(), snapshot(AccountState::Offline, None));
    assert!(missing.reset && !missing.signed_in);
    let successor = snapshot(AccountState::SignedIn, Some("two"));
    let replaced = account_transition(suspended.login, successor.clone());
    assert!(replaced.signed_in && replaced.reset);
    let duplicate = account_transition(replaced.login, successor);
    assert!(duplicate.signed_in && !duplicate.reset);
}
