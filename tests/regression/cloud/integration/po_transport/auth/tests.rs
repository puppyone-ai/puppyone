use super::fixtures::*;
use super::{callback, model::*, service::Broker, store::Store};
use std::sync::{Arc, Barrier, Condvar, Mutex, atomic::Ordering};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Gate {
    entered: (Mutex<bool>, Condvar),
    released: (Mutex<bool>, Condvar),
}
impl Gate {
    fn block(&self) {
        *self.entered.0.lock().unwrap() = true;
        self.entered.1.notify_all();
        let lock = self.released.0.lock().unwrap();
        let (lock, _) = self
            .released
            .1
            .wait_timeout_while(lock, Duration::from_secs(5), |v| !*v)
            .unwrap();
        assert!(*lock, "controlled operation was not released");
    }
    fn entered(&self) {
        let lock = self.entered.0.lock().unwrap();
        let (lock, _) = self
            .entered
            .1
            .wait_timeout_while(lock, Duration::from_secs(4), |v| !*v)
            .unwrap();
        assert!(*lock, "controlled operation did not start");
    }
    fn release(&self) {
        *self.released.0.lock().unwrap() = true;
        self.released.1.notify_all();
    }
}
fn setup() -> (Arc<Broker>, Arc<FakeRemote>, Arc<MemoryStore>) {
    let remote = Arc::new(FakeRemote::default());
    let store = Arc::new(MemoryStore::default());
    let broker = Broker::new(env(), remote.clone(), store.clone()).0;
    (broker, remote, store)
}
fn request(method: reqwest::Method) -> ApiRequest {
    ApiRequest {
        idempotency_key: None,
        method,
        path: "/projects/p/workbench".into(),
        query: Vec::new(),
        body: None,
    }
}
pub(super) fn wait(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(4);
    while !predicate() {
        assert!(Instant::now() < deadline, "operation did not settle");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn configuration_is_explicit_credential_free_and_root_closed() {
    use super::store::profile_account;
    use std::ffi::OsStr;
    assert_ne!(
        profile_account(None),
        profile_account(Some(OsStr::new("default")))
    );
    assert_ne!(
        profile_account(Some(OsStr::new("a"))),
        profile_account(Some(OsStr::new("b")))
    );
    assert_eq!(
        profile_account(Some(OsStr::new("a"))),
        profile_account(Some(OsStr::new("a")))
    );
    for api in [
        "http://puppyone.ai/api/v1",
        "https://evil.test/api/v1",
        "https://puppyone.ai.evil.test/api/v1",
        "https://user:secret@puppyone.ai/api/v1",
        "https://puppyone.ai/api/v1?token=x",
        "https://puppyone.ai/api/v1#secret",
        "https://puppyone.ai/v2",
    ] {
        assert!(Environment::new(api, "https://www.puppyone.ai").is_err());
    }
    assert!(
        Environment::new(
            "https://api.puppyone.ai/api/v1",
            "https://www.puppyone.ai/login"
        )
        .is_err()
    );
    for path in [
        "//evil.test",
        "/../auth",
        "/projects/%2e%2e",
        "/foo?x=1",
        "/a\\b",
    ] {
        assert!(env().api_url(path, &[]).is_err());
    }
    assert_eq!(
        callback::challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}
#[test]
fn twenty_requests_share_refresh_and_initialization_without_exposing_secrets() {
    let (broker, remote, _) = setup();
    remote.expires.store(60, Ordering::SeqCst);
    login(&broker, "alice").unwrap();
    remote.expires.store(3600, Ordering::SeqCst);
    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    *remote.refresh_hook.lock().unwrap() = Some(Arc::new(move || g.block()));
    let start = Arc::new(Barrier::new(21));
    let binding = binding(&broker);
    let threads: Vec<_> = (0..20)
        .map(|_| {
            let (broker, binding, start) = (broker.clone(), binding.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                broker.request(&binding, &request(reqwest::Method::GET))
            })
        })
        .collect();
    start.wait();
    gate.entered();
    gate.release();
    for thread in threads {
        assert!(thread.join().unwrap().is_ok());
    }
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(remote.inits.load(Ordering::SeqCst), 1);
    let public = format!("{:?}", snapshot(&broker));
    assert!(!public.contains("private-access") && !public.contains("private-refresh"));
}
#[test]
fn simultaneous_old_token_401s_reuse_the_new_token() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    *remote.reject_access.lock().unwrap() = Some("private-access-0".into());
    *remote.first_requests.lock().unwrap() = Some(Arc::new(Barrier::new(20)));
    let binding = binding(&broker);
    let threads: Vec<_> = (0..20)
        .map(|_| {
            let (broker, binding) = (broker.clone(), binding.clone());
            std::thread::spawn(move || broker.request(&binding, &request(reqwest::Method::GET)))
        })
        .collect();
    for thread in threads {
        assert!(thread.join().unwrap().is_ok());
    }
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(remote.requests.load(Ordering::SeqCst), 40);
}
#[test]
fn offline_restore_keeps_identity_and_invalid_refresh_revokes_it() {
    let (broker, remote, store) = setup();
    login(&broker, "alice").unwrap();
    let restored = Broker::new(env(), remote.clone(), store.clone()).0;
    *remote.refresh_error.lock().unwrap() = Some(Error::Unavailable);
    restored.restore();
    wait(|| snapshot(&restored).status == Status::Offline);
    assert_eq!(binding(&restored).user, "alice");
    assert!(store.load().unwrap().is_some());
    // N-17: a refused refresh that is not a 401 keeps the credential.
    *remote.refresh_error.lock().unwrap() = Some(Error::Http(400));
    restored.restore();
    wait(|| snapshot(&restored).error == Some(Error::Http(400)));
    assert!(store.load().unwrap().is_some());
    *remote.refresh_error.lock().unwrap() = Some(Error::InvalidCredentials);
    restored.restore();
    wait(|| {
        snapshot(&restored).account.is_none() && snapshot(&restored).status == Status::SignedOut
    });
    assert!(store.load().unwrap().is_none());
}
#[test]
fn logout_and_account_switch_fence_a_late_failed_refresh() {
    let (broker, remote, store) = setup();
    remote.expires.store(60, Ordering::SeqCst);
    login(&broker, "alice").unwrap();
    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    *remote.refresh_hook.lock().unwrap() = Some(Arc::new(move || g.block()));
    *remote.refresh_error.lock().unwrap() = Some(Error::InvalidCredentials);
    let old = binding(&broker);
    let copy = broker.clone();
    let pending = std::thread::spawn(move || copy.request(&old, &request(reqwest::Method::GET)));
    gate.entered();
    broker.sign_out();
    wait(|| snapshot(&broker).status == Status::SignedOut);
    remote.expires.store(3600, Ordering::SeqCst);
    login(&broker, "bob").unwrap();
    gate.release();
    assert_eq!(pending.join().unwrap().err(), Some(Error::SessionChanged));
    assert_eq!(binding(&broker).user, "bob");
    assert_eq!(store.load().unwrap().unwrap().user, "bob");
}
#[test]
fn a_late_keychain_write_is_rolled_back_before_new_account_commit() {
    let (broker, _, store) = setup();
    login(&broker, "alice").unwrap();
    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    *store.before_save.lock().unwrap() = Some(Arc::new(move || g.block()));
    let b = broker.clone();
    let pending = std::thread::spawn(move || login(&b, "bob"));
    gate.entered();
    broker.cancel();
    *store.before_save.lock().unwrap() = None;
    gate.release();
    assert_eq!(pending.join().unwrap().err(), Some(Error::SessionChanged));
    assert_eq!(store.load().unwrap().unwrap().user, "alice");
    login(&broker, "carol").unwrap();
    assert_eq!(store.load().unwrap().unwrap().user, "carol");
}
#[test]
fn shutdown_drains_staged_credentials_and_cannot_resurrect_sign_in() {
    let (broker, _, store) = setup();
    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    *store.before_save.lock().unwrap() = Some(Arc::new(move || g.block()));
    let b = broker.clone();
    let pending = std::thread::spawn(move || login(&b, "alice"));
    gate.entered();
    let drained = broker.shutdown_and_drain();
    assert!(drained.try_recv().is_err());
    *store.before_save.lock().unwrap() = None;
    gate.release();
    drained.recv_blocking().unwrap().unwrap();
    assert_eq!(pending.join().unwrap().err(), Some(Error::SessionChanged));
    assert!(store.load().unwrap().is_none());
    assert!(snapshot(&broker).account.is_none());
}
#[test]
fn vault_failure_does_not_publish_authenticated_or_hide_failed_logout() {
    let (broker, _, store) = setup();
    store.fail_save.store(true, Ordering::SeqCst);
    assert_eq!(login(&broker, "alice").err(), Some(Error::SecureStorage));
    assert!(snapshot(&broker).account.is_none());
    store.fail_save.store(false, Ordering::SeqCst);
    login(&broker, "alice").unwrap();
    let old = binding(&broker);
    store.fail_clear.store(true, Ordering::SeqCst);
    broker.sign_out();
    wait(|| snapshot(&broker).status == Status::StorageBlocked);
    assert_eq!(
        broker.request(&old, &request(reqwest::Method::GET)).err(),
        Some(Error::SessionChanged)
    );
    store.fail_clear.store(false, Ordering::SeqCst);
    broker.sign_out();
    wait(|| snapshot(&broker).status == Status::SignedOut);
    assert!(store.load().unwrap().is_none());
}
#[test]
fn wrong_account_refresh_and_changed_environment_never_retarget_a_lease() {
    let (broker, remote, store) = setup();
    remote.expires.store(60, Ordering::SeqCst);
    login(&broker, "alice").unwrap();
    remote.wrong_user.store(true, Ordering::SeqCst);
    let old = binding(&broker);
    // N-18: a renewal for another account is adopted (`rotateGeneration`),
    // and the old account's lease ends instead of being retargeted.
    assert_eq!(
        broker.request(&old, &request(reqwest::Method::GET)).err(),
        Some(Error::SessionChanged)
    );
    assert_eq!(store.load().unwrap().map(|c| c.user), Some("other".into()));
    assert_ne!(binding(&broker), old);
    remote.wrong_user.store(false, Ordering::SeqCst);
    remote.expires.store(3600, Ordering::SeqCst);
    login(&broker, "alice").unwrap();
    let old = binding(&broker);
    broker.set_environment(
        Environment::new("http://localhost:19000/api/v1", "http://localhost:13000").unwrap(),
    );
    assert_eq!(
        broker.request(&old, &request(reqwest::Method::GET)).err(),
        Some(Error::SessionChanged)
    );
    assert!(snapshot(&broker).account.is_none());
}
#[test]
fn mutation_transport_errors_are_unknown_and_a_refused_one_is_replayed_once() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    let binding = binding(&broker);
    *remote.request_error.lock().unwrap() = Some(Error::Unavailable);
    assert_eq!(
        broker
            .request(&binding, &request(reqwest::Method::PUT))
            .err(),
        Some(Error::OutcomeUnknown)
    );
    assert_eq!(remote.requests.load(Ordering::SeqCst), 1);
    // N-15: a 401 was refused before anything happened, so any method is
    // refreshed and sent once more (and only once).
    *remote.request_error.lock().unwrap() = Some(Error::InvalidCredentials);
    assert_eq!(
        broker
            .request(&binding, &request(reqwest::Method::POST))
            .err(),
        Some(Error::InvalidCredentials)
    );
    assert_eq!(remote.requests.load(Ordering::SeqCst), 3);
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), 1);
}
/// `electron.cloud-auth-service.test.mjs`: a request under another account's
/// lease, or an obsolete lease of the same account, is refused before it is
/// sent and before any refresh.
#[test]
fn an_old_lease_is_refused_before_any_send_or_refresh() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    let first = binding(&broker);
    login(&broker, "alice").unwrap();
    let obsolete_generation = first;
    let previous = binding(&broker);
    broker.sign_out();
    wait(|| snapshot(&broker).status == Status::SignedOut);
    login(&broker, "bob").unwrap();
    let (requests, refreshes) = (
        remote.requests.load(Ordering::SeqCst),
        remote.refreshes.load(Ordering::SeqCst),
    );
    for old in [obsolete_generation, previous] {
        assert_eq!(
            broker.request(&old, &request(reqwest::Method::POST)).err(),
            Some(Error::SessionChanged)
        );
    }
    assert_eq!(remote.requests.load(Ordering::SeqCst), requests);
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), refreshes);
}
/// `electron.cloud-auth-service.test.mjs`: "clears a revoked refresh
/// credential but does not refresh or clear on a 403 API response" — a 403
/// is the account's answer, not a dead credential.
#[test]
fn a_forbidden_answer_neither_refreshes_nor_signs_out() {
    let (broker, remote, store) = setup();
    login(&broker, "alice").unwrap();
    *remote.request_error.lock().unwrap() = Some(Error::Http(403));
    let refreshes = remote.refreshes.load(Ordering::SeqCst);
    assert_eq!(
        broker
            .request(&binding(&broker), &request(reqwest::Method::GET))
            .err(),
        Some(Error::Http(403))
    );
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), refreshes);
    assert!(store.load().unwrap().is_some());
    assert_eq!(snapshot(&broker).status, Status::Authenticated);
}
/// `electron.cloud-auth-service.test.mjs` (Main-only template
/// authorization): a template download goes as the account to the store
/// URL it was given, once more with a renewed session if the store refuses
/// the first, keeping the same lease; signed out, nothing is sent.
#[test]
fn template_downloads_go_as_the_account_and_once_more_after_a_refusal() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    let lease = binding(&broker);
    let url = url::Url::parse("https://www.puppyone.ai/api/templates/t-1/download").unwrap();
    remote.template_refusals.store(1, Ordering::SeqCst);
    let refreshes = remote.refreshes.load(Ordering::SeqCst);
    assert_eq!(
        broker
            .template_download(&lease, &url, "r-1", &Default::default())
            .unwrap(),
        serde_json::json!({"schema_version": 1})
    );
    let sent = remote.templates.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|(to, _)| to == url.as_str()));
    assert_ne!(
        sent[0].1, sent[1].1,
        "the second goes with the renewed session"
    );
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), refreshes + 1);
    assert_eq!(binding(&broker), lease);
    broker.sign_out();
    wait(|| snapshot(&broker).status == Status::SignedOut);
    assert_eq!(
        broker
            .template_download(&lease, &url, "r-1", &Default::default())
            .err(),
        Some(Error::SessionChanged)
    );
    assert_eq!(remote.templates.lock().unwrap().len(), 2);
}
/// `electron.cloud-api-client.test.mjs`: "classifies transport failures
/// without retrying the request" — a repository-context resolution that
/// cannot reach Cloud, times out or is cancelled says so, after one send.
#[test]
fn transport_failures_of_a_context_resolution_are_classified_after_one_send() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    let binding = binding(&broker);
    let resolve = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::POST,
        path: "/projects/p/repository-context".into(),
        query: Vec::new(),
        body: Some(serde_json::json!({})),
    };
    for failure in [Error::Unavailable, Error::Timeout, Error::Cancelled] {
        *remote.request_error.lock().unwrap() = Some(failure);
        let before = remote.requests.load(Ordering::SeqCst);
        assert_eq!(broker.request(&binding, &resolve).err(), Some(failure));
        assert_eq!(remote.requests.load(Ordering::SeqCst), before + 1);
    }
    broker.shutdown();
}
#[test]
fn uncertain_response_is_not_replayed_and_success_recovers_offline_projection() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    let binding = binding(&broker);
    *remote.request_error.lock().unwrap() = Some(Error::InvalidResponse);
    assert_eq!(
        broker
            .request(&binding, &request(reqwest::Method::PUT))
            .err(),
        Some(Error::OutcomeUnknown)
    );
    assert_eq!(remote.requests.load(Ordering::SeqCst), 1);
    *remote.request_error.lock().unwrap() = Some(Error::Unavailable);
    assert!(
        broker
            .request(&binding, &request(reqwest::Method::GET))
            .is_err()
    );
    assert_eq!(snapshot(&broker).status, Status::Offline);
    *remote.request_error.lock().unwrap() = None;
    assert!(
        broker
            .request(&binding, &request(reqwest::Method::GET))
            .is_ok()
    );
    assert_eq!(snapshot(&broker).status, Status::Authenticated);
}
#[test]
fn failed_remote_logout_does_not_keep_local_credentials_or_pretend_remote_revocation() {
    let (broker, remote, store) = setup();
    login(&broker, "alice").unwrap();
    remote.fail_logout.store(true, Ordering::SeqCst);
    broker.sign_out();
    wait(|| snapshot(&broker).error == Some(Error::RemoteLogoutUnavailable));
    assert_eq!(snapshot(&broker).status, Status::SignedOut);
    assert!(store.load().unwrap().is_none());
}

/// N-19: the server revokes the session before the local copy goes.
#[test]
fn sign_out_revokes_remotely_before_clearing_the_saved_sign_in() {
    let (broker, remote, store) = setup();
    login(&broker, "alice").unwrap();
    let saw = Arc::new(Mutex::new(None));
    let (seen, kept) = (saw.clone(), store.clone());
    *remote.logout_hook.lock().unwrap() = Some(Arc::new(move || {
        *seen.lock().unwrap() = Some(kept.saved.lock().unwrap().is_some());
    }));
    broker.sign_out();
    wait(|| snapshot(&broker).status == Status::SignedOut);
    assert_eq!(*saw.lock().unwrap(), Some(true));
    assert!(store.load().unwrap().is_none());
    assert_eq!(snapshot(&broker).error, None);
}

#[test]
fn late_read_is_discarded_and_late_write_reports_unknown() {
    for method in [reqwest::Method::GET, reqwest::Method::PUT] {
        let (broker, remote, _) = setup();
        login(&broker, "alice").unwrap();
        let gate = Arc::new(Gate::default());
        let g = gate.clone();
        *remote.request_hook.lock().unwrap() = Some(Arc::new(move || g.block()));
        let old = binding(&broker);
        let b = broker.clone();
        let writing = method == reqwest::Method::PUT;
        let pending = std::thread::spawn(move || b.request(&old, &request(method)));
        gate.entered();
        broker.cancel();
        gate.release();
        assert_eq!(
            pending.join().unwrap().err(),
            Some(if writing {
                Error::OutcomeUnknown
            } else {
                Error::SessionChanged
            })
        );
    }
}
#[test]
fn failed_business_initialization_does_not_undo_sign_in_and_retries_once_needed() {
    let (broker, remote, _) = setup();
    remote.fail_initialize.store(true, Ordering::SeqCst);
    login(&broker, "alice").unwrap();
    assert_eq!(snapshot(&broker).status, Status::Authenticated);
    remote.fail_initialize.store(false, Ordering::SeqCst);
    broker
        .request(&binding(&broker), &request(reqwest::Method::GET))
        .unwrap();
    broker
        .request(&binding(&broker), &request(reqwest::Method::GET))
        .unwrap();
    assert_eq!(remote.inits.load(Ordering::SeqCst), 2);
}

#[test]
fn expiry_finishes_the_public_attempt_and_retires_queued_browser_actions() {
    let remote = Arc::new(FakeRemote::default());
    let (broker, browser) = Broker::new(env(), remote, Arc::new(MemoryStore::default()));
    broker.sign_in_until(Instant::now() + Duration::from_secs(1));
    let mut event = None;
    wait(|| {
        event = browser.try_recv().ok();
        event.is_some()
    });
    let event = event.unwrap();
    assert!(broker.browser_current(&event));
    wait(|| snapshot(&broker).error == Some(Error::Expired));
    assert_eq!(snapshot(&broker).status, Status::SignedOut);
    assert!(!snapshot(&broker).can_reopen && !broker.browser_current(&event));
    broker.shutdown();
}
/// `electron.cloud-auth-service.test.mjs`: "reopens the same pending sign-in
/// page instead of waiting silently" — asking again shows the same page of
/// the same attempt, which stays the one that can finish.
#[test]
fn reopening_a_pending_sign_in_shows_the_same_page_of_the_same_attempt() {
    let remote = Arc::new(FakeRemote::default());
    let (broker, browser) = Broker::new(env(), remote, Arc::new(MemoryStore::default()));
    broker.sign_in_until(Instant::now() + Duration::from_secs(30));
    let mut first = None;
    wait(|| {
        first = browser.try_recv().ok();
        first.is_some()
    });
    let first = first.unwrap();
    assert!(snapshot(&broker).can_reopen);
    broker.reopen();
    let mut again = None;
    wait(|| {
        again = browser.try_recv().ok();
        again.is_some()
    });
    let again = again.unwrap();
    assert_eq!(again.url, first.url);
    assert!(broker.browser_current(&first) && broker.browser_current(&again));
    assert_eq!(snapshot(&broker).status, Status::SigningIn);
    broker.shutdown();
}
/// The App's "Sign up" opens the web's sign-up page (`/login?mode=signup`)
/// with the same Desktop handoff; "Sign in" keeps the plain sign-in page.
#[test]
fn sign_up_opens_the_web_sign_up_page_with_the_same_handoff() {
    let opened = |entry: Entry| {
        let remote = Arc::new(FakeRemote::default());
        let (broker, browser) = Broker::new(env(), remote, Arc::new(MemoryStore::default()));
        match entry {
            Entry::SignIn => broker.sign_in(),
            Entry::SignUp => broker.sign_up(),
        }
        let mut event = None;
        wait(|| {
            event = browser.try_recv().ok();
            event.is_some()
        });
        assert_eq!(snapshot(&broker).status, Status::SigningIn);
        broker.shutdown();
        url::Url::parse(&event.unwrap().url).unwrap()
    };
    let up = opened(Entry::SignUp);
    let query = |url: &url::Url, key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    assert_eq!(up.path(), "/login");
    assert_eq!(query(&up, "mode").as_deref(), Some("signup"));
    assert_eq!(query(&up, "client").as_deref(), Some("desktop"));
    assert!(query(&up, "desktop_state").is_some() && query(&up, "code_challenge").is_some());
    assert_eq!(query(&opened(Entry::SignIn), "mode"), None);
}
#[test]
fn retry_performs_network_validation_even_when_old_access_token_is_not_expired() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    *remote.refresh_error.lock().unwrap() = Some(Error::Unavailable);
    broker.restore();
    wait(|| snapshot(&broker).status == Status::Offline);
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), 1);
    *remote.refresh_error.lock().unwrap() = None;
    broker.restore();
    wait(|| snapshot(&broker).status == Status::Authenticated);
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), 2);
}
#[test]
fn restoring_a_changed_vault_cannot_pair_another_identity_with_the_old_access_token() {
    let (broker, remote, store) = setup();
    login(&broker, "alice").unwrap();
    let old = binding(&broker);
    store
        .save(&remote.session(&env(), "bob", 9).credential)
        .unwrap();
    broker.restore();
    wait(|| snapshot(&broker).error == Some(Error::SessionChanged));
    assert!(snapshot(&broker).account.is_none());
    assert_eq!(
        broker.request(&old, &request(reqwest::Method::GET)).err(),
        Some(Error::SessionChanged)
    );
    assert_eq!(
        store.load().unwrap().unwrap().user,
        "bob",
        "Do not erase another writer's credential"
    );
}
#[test]
fn quitting_immediately_after_logout_still_clears_the_saved_sign_in() {
    let (broker, _, store) = setup();
    login(&broker, "alice").unwrap();
    broker.sign_out();
    broker
        .shutdown_and_drain()
        .recv_blocking()
        .unwrap()
        .unwrap();
    assert!(store.load().unwrap().is_none());
}

#[test]
fn close_preflight_waits_for_slow_vault_work_before_framework_shutdown() {
    let (broker, _, store) = setup();
    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    *store.before_save.lock().unwrap() = Some(Arc::new(move || g.block()));
    let b = broker.clone();
    let pending = std::thread::spawn(move || login(&b, "alice"));
    gate.entered();
    let closed = broker.prepare_close();
    // GPUI's 200ms last-chance hook must not be the credential-write barrier.
    std::thread::sleep(Duration::from_millis(250));
    assert!(closed.try_recv().is_err());
    *store.before_save.lock().unwrap() = None;
    gate.release();
    closed.recv_blocking().unwrap().unwrap();
    assert_eq!(pending.join().unwrap().err(), Some(Error::SessionChanged));
    assert!(store.load().unwrap().is_none());
    broker.shutdown();
}
#[test]
fn failed_rollback_blocks_close_until_cleanup_succeeds() {
    let (broker, _, store) = setup();
    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    *store.before_save.lock().unwrap() = Some(Arc::new(move || g.block()));
    let b = broker.clone();
    let pending = std::thread::spawn(move || login(&b, "alice"));
    gate.entered();
    broker.cancel();
    store.fail_clear.store(true, Ordering::SeqCst);
    *store.before_save.lock().unwrap() = None;
    gate.release();
    assert_eq!(pending.join().unwrap().err(), Some(Error::SecureStorage));
    assert_eq!(snapshot(&broker).status, Status::StorageBlocked);
    assert_eq!(
        broker.prepare_close().recv_blocking().unwrap(),
        Err(Error::SecureStorage)
    );
    store.fail_clear.store(false, Ordering::SeqCst);
    broker.prepare_close().recv_blocking().unwrap().unwrap();
    assert!(store.load().unwrap().is_none());
    broker.shutdown();
}
#[test]
fn ordinary_successful_requests_do_not_invalidate_unchanged_public_ui_state() {
    let (broker, _, _) = setup();
    login(&broker, "alice").unwrap();
    let mut updates = broker.subscribe();
    drop(updates.borrow_and_update());
    for _ in 0..20 {
        broker
            .request(&binding(&broker), &request(reqwest::Method::GET))
            .unwrap();
    }
    assert!(!updates.has_changed().unwrap());
    broker.shutdown();
}

#[test]
fn normal_close_preserves_an_accepted_login_instead_of_treating_it_as_logout() {
    let (broker, _, store) = setup();
    login(&broker, "alice").unwrap();
    broker.prepare_close().recv_blocking().unwrap().unwrap();
    assert_eq!(store.load().unwrap().unwrap().user, "alice");
    assert!(
        broker
            .request(&binding(&broker), &request(reqwest::Method::GET))
            .is_err()
    );
    broker.shutdown();
}

fn form(host: &str, origin: &str, body: &str) -> Vec<u8> {
    format!("POST /auth/session HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}
#[test]
fn callback_parser_rejects_host_origin_duplicates_framing_and_token_urls() {
    let host = "127.0.0.1:1234";
    let origin = "https://www.puppyone.ai";
    assert!(matches!(
        callback::parse(
            &form(host, origin, "state=s&refresh_token=t"),
            host,
            origin,
            "s"
        ),
        Ok(Some(callback::Input::Refresh(_)))
    ));
    for body in [
        "state=bad&refresh_token=t",
        "state=s&state=s&refresh_token=t",
    ] {
        assert!(callback::parse(&form(host, origin, body), host, origin, "s").is_err());
    }
    // This attempt's state with a bad token came from the real login page:
    // the sign-in fails now instead of waiting (565439f04).
    for body in [
        "state=s&refresh_token=t&refresh_token=t",
        "state=s&refresh_token=",
    ] {
        assert!(matches!(
            callback::parse(&form(host, origin, body), host, origin, "s"),
            Ok(Some(callback::Input::Rejected("refresh-token")))
        ));
    }
    // Fields the receiver does not read are ignored, as in the product.
    assert!(matches!(
        callback::parse(
            &form(host, origin, "state=s&refresh_token=t&user_id=trusted"),
            host,
            origin,
            "s"
        ),
        Ok(Some(callback::Input::Refresh(_)))
    ));
    assert!(
        callback::parse(
            &form("evil.test", origin, "state=s&refresh_token=t"),
            host,
            origin,
            "s"
        )
        .is_err()
    );
    assert!(matches!(
        callback::parse(
            &form(host, "https://evil.test", "state=s&refresh_token=t"),
            host,
            origin,
            "s"
        ),
        Ok(Some(callback::Input::Rejected("origin")))
    ));
    assert!(
        callback::parse(
            &form(host, "https://evil.test", "state=x&refresh_token=t"),
            host,
            origin,
            "s"
        )
        .is_err()
    );
    let valid = String::from_utf8(form(host, origin, "state=s&refresh_token=t")).unwrap();
    for extra in [
        "Host: 127.0.0.1:1234\r\n",
        "Transfer-Encoding: chunked\r\n",
        "Content-Length: 22\r\n",
    ] {
        let raw = valid.replacen("Origin:", &format!("{extra}Origin:"), 1);
        assert!(callback::parse(raw.as_bytes(), host, origin, "s").is_err());
    }
    for query in [
        "state=s&access_token=leak",
        "state=s&code=c&refresh_token=leak",
        "state=s&code=c&code=c",
        "state=s&error=denied&code=c&code=c",
        "state=s&error=denied&error_description=x&error_description=y",
        "state=s&code=c#hash",
    ] {
        let raw = format!("GET /auth/callback?{query} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        assert!(callback::parse(raw.as_bytes(), host, origin, "s").is_err());
    }
    let raw = form(
        host,
        origin,
        &format!("state=s&refresh_token={}", "a".repeat(17000)),
    );
    assert_eq!(callback::parse(&raw, host, origin, "s").err(), Some(413));
}

/// N-14: managed inference reads the wallet first, so a refused account
/// fails before anything is sent for inference.
#[test]
fn managed_inference_reads_the_wallet_first() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let record = seen.clone();
    *remote.responder.lock().unwrap() = Some(Arc::new(move |request: &ApiRequest| {
        record.lock().unwrap().push(request.path.clone());
        Err(Error::Http(402))
    }));
    let result = broker.completion(
        &binding(&broker),
        &serde_json::json!({"model": "m", "messages": []}),
        "11111111-1111-4111-8111-111111111111",
        &crate::auth::Cancellation::default(),
        &mut |_| Ok(()),
    );
    assert_eq!(result.err(), Some(Error::Http(402)));
    assert_eq!(*seen.lock().unwrap(), vec!["/ai/balance".to_owned()]);
}

#[test]
fn workbench_open_posts_preserve_structured_failures_while_file_writes_stay_unknown() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    let diagnostic = Diagnostic::read(
        &serde_json::json!({"data": {"code": "workbench_preparing", "retryable": true}}),
        Some("req-open-1"),
    );
    let open_request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::POST,
        path: "/projects/project-a/workbench".into(),
        query: Vec::new(),
        body: None,
    };
    let write_request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::PUT,
        path: "/projects/project-a/workbench/file".into(),
        query: Vec::new(),
        body: Some(serde_json::json!({"path": "a.md"})),
    };
    for (injected, expected_status) in [
        (
            Error::Response(503, Some("workbench_preparing"), diagnostic),
            Status::Authenticated,
        ),
        (Error::Timeout, Status::Offline),
    ] {
        *remote.responder.lock().unwrap() = Some(Arc::new(move |_| Err(injected)));
        assert_eq!(
            broker.request(&binding(&broker), &open_request).err(),
            Some(injected)
        );
        assert_eq!(snapshot(&broker).status, expected_status);
        assert_eq!(
            broker.request(&binding(&broker), &write_request).err(),
            Some(Error::OutcomeUnknown)
        );
    }
    broker.shutdown();
}

/// `desktop credential store`: what the keychain item holds and how an
/// unreadable one is set aside, over an in-memory item store.
#[test]
fn the_saved_sign_in_holds_only_the_refresh_credential_and_bad_records_are_set_aside() {
    use super::store::{Items, load, save};
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    #[derive(Default)]
    struct Memory(Mutex<BTreeMap<String, Vec<u8>>>);
    impl Items for Memory {
        fn get(&self, account: &str) -> super::model::Result<Option<Vec<u8>>> {
            Ok(self.0.lock().unwrap().get(account).cloned())
        }
        fn set(&self, account: &str, bytes: &[u8]) -> super::model::Result<()> {
            self.0
                .lock()
                .unwrap()
                .insert(account.into(), bytes.to_vec());
            Ok(())
        }
        fn delete(&self, account: &str) -> super::model::Result<()> {
            self.0.lock().unwrap().remove(account);
            Ok(())
        }
    }
    let items = Memory::default();
    let credential = Credential {
        version: 1,
        environment: Environment::new("https://api.puppyone.ai/api/v1", "https://www.puppyone.ai")
            .unwrap(),
        user: "user-1".into(),
        email: "person@example.com".into(),
        refresh: Secret("refresh-credential".into()),
    };
    save(&items, "session-v1/default", &credential).unwrap();
    let stored: serde_json::Value =
        serde_json::from_slice(&items.0.lock().unwrap()["session-v1/default"]).unwrap();
    let mut keys: Vec<&str> = stored
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    assert_eq!(keys, ["email", "environment", "refresh", "user", "version"]);
    let restored = load(&items, "session-v1/default").unwrap().unwrap();
    assert_eq!(
        (restored.user.as_str(), restored.refresh.0.as_str()),
        ("user-1", "refresh-credential")
    );
    // An unreadable record is set aside, and reads as signed out.
    items.set("session-v1/default", b"{not-json").unwrap();
    assert!(load(&items, "session-v1/default").unwrap().is_none());
    let accounts: Vec<String> = items.0.lock().unwrap().keys().cloned().collect();
    assert_eq!(accounts.len(), 1);
    assert!(
        accounts[0].starts_with("session-v1/default.corrupt."),
        "{accounts:?}"
    );
    assert_eq!(items.0.lock().unwrap()[&accounts[0]], b"{not-json");
    assert!(load(&items, "session-v1/default").unwrap().is_none());
}

/// `replays a read-only repository-context POST once after a newer session
/// generation wins` and `replays a keyed main-owned mutation once when only
/// the same user's generation changes`: a request in flight when the same
/// account signs in again is sent once more under the newer session if it
/// is safe to; never under another account, nor a mutation without a
/// canonical idempotency key.
#[test]
fn a_same_account_sign_in_replays_what_is_safe_once() {
    let api = |method: reqwest::Method, path: &str, key: Option<&str>| ApiRequest {
        idempotency_key: key.map(str::to_owned),
        method,
        path: path.into(),
        query: Vec::new(),
        body: Some(serde_json::json!({})),
    };
    let key = Some("11111111-1111-4111-8111-111111111111");
    for (name, request, again, replays) in [
        (
            "context read",
            api(
                reqwest::Method::POST,
                "/projects/p/repository-context",
                None,
            ),
            "alice",
            true,
        ),
        (
            "keyed creation",
            api(reqwest::Method::POST, "/projects/", key),
            "alice",
            true,
        ),
        (
            "another actor",
            api(reqwest::Method::POST, "/projects/", key),
            "bob",
            false,
        ),
        (
            "no key",
            api(reqwest::Method::POST, "/projects/", None),
            "alice",
            false,
        ),
    ] {
        let (broker, remote, _) = setup();
        login(&broker, "alice").unwrap();
        let gate = Arc::new(Gate::default());
        let g = gate.clone();
        *remote.request_hook.lock().unwrap() = Some(Arc::new(move || g.block()));
        let old = binding(&broker);
        let b = broker.clone();
        let pending = std::thread::spawn(move || b.request(&old, &request));
        gate.entered();
        sign_in_again(&broker, again);
        gate.release();
        let result = pending.join().unwrap();
        let sent = remote.requests.load(Ordering::SeqCst);
        if replays {
            assert!(result.is_ok(), "{name}: {result:?}");
            assert_eq!(sent, 2, "{name}: replayed once");
        } else {
            assert!(
                matches!(result, Err(Error::SessionChanged | Error::OutcomeUnknown)),
                "{name}: {result:?}"
            );
            assert_eq!(sent, 1, "{name}: never replayed");
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn desktop_can_start_and_retry_without_a_session_bus() {
    // Never touch the developer's actual session bus or modify process-wide
    // environment variables while the other tests run.
    const CHILD: &str = "PUPPYONE_TEST_MISSING_BUS";
    if std::env::var_os(CHILD).is_none() {
        let dir = tempfile::tempdir().unwrap();
        let output = crate::platform::process::command(std::env::current_exe().unwrap())
            .arg("desktop_can_start_and_retry_without_a_session_bus")
            .env(CHILD, "1")
            .env("PUPPYONE_RUST_DATA_DIR", dir.path())
            .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}/missing", dir.path().display()))
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
        return;
    }
    let (broker, browser) = Broker::desktop(env()).unwrap();
    broker.restore();
    wait(|| snapshot(&broker).error == Some(Error::SecureStorage));
    let restored = snapshot(&broker);
    assert_eq!(restored.status, Status::SignedOut);
    broker.sign_in();
    wait(|| {
        let next = snapshot(&broker);
        next.epoch > restored.epoch && next.error == Some(Error::SecureStorage)
    });
    assert_eq!(snapshot(&broker).status, Status::SignedOut);
    assert!(browser.try_recv().is_err());
    broker.shutdown();
}

#[test]
fn unavailable_secure_storage_fails_sign_in_before_opening_browser() {
    let remote = Arc::new(FakeRemote::default());
    let store = Arc::new(MemoryStore::default());
    store.unavailable.store(true, Ordering::SeqCst);
    let (broker, browser) = Broker::new(env(), remote.clone(), store.clone());
    broker.sign_in();
    wait(|| {
        snapshot(&broker).status == Status::SignedOut
            && snapshot(&broker).error == Some(Error::SecureStorage)
    });
    assert!(
        browser.try_recv().is_err(),
        "browser must not open when secure storage is unavailable"
    );
    assert_eq!(remote.providers_calls.load(Ordering::SeqCst), 0);
    assert!(store.load().unwrap().is_none());

    // The same desktop process can retry after the service starts, even
    // when the first unlock prompt is dismissed.
    store.unavailable.store(false, Ordering::SeqCst);
    store.locked.store(true, Ordering::SeqCst);
    broker.sign_up();
    wait(|| snapshot(&broker).error == Some(Error::SecureStorageLocked));
    assert_eq!(snapshot(&broker).status, Status::SignedOut);
    assert!(browser.try_recv().is_err());
    assert_eq!(remote.providers_calls.load(Ordering::SeqCst), 0);
    store.locked.store(false, Ordering::SeqCst);
    // Stop at discovery. The callback listener is covered by the HTTP tests.
    *remote.providers_error.lock().unwrap() = Some(Error::NoProviders);
    broker.sign_in();
    wait(|| snapshot(&broker).error == Some(Error::NoProviders));
    assert_eq!(remote.providers_calls.load(Ordering::SeqCst), 1);
    broker.shutdown();
}

#[test]
fn tracked_cli_login_completes_the_browser_response_before_exit() {
    use std::io::{Read, Write};
    let (broker, browser) = Broker::new(
        env(),
        Arc::new(FakeRemote::default()),
        Arc::new(MemoryStore::default()),
    );
    let worker = broker.sign_in_tracked().unwrap();
    let mut event = None;
    wait(|| {
        event = browser.try_recv().ok();
        event.is_some()
    });
    let url = url::Url::parse(&event.unwrap().url).unwrap();
    let params = url.query_pairs().collect::<std::collections::HashMap<_, _>>();
    let callback = url::Url::parse(&params["desktop_callback"]).unwrap();
    let address = format!("127.0.0.1:{}", callback.port().unwrap());
    let mut socket = std::net::TcpStream::connect(&address).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let state = &params["desktop_state"];
    write!(socket, "GET /auth/callback?state={state}&code=alice HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"));
    wait(|| worker.is_finished());
    worker.join().unwrap();
    assert_eq!(broker.signed_in_binding().unwrap().user, "alice");
    broker.shutdown_and_drain().recv_blocking().unwrap().unwrap();
}

#[test]
fn terminal_profile_separates_cloud_environments_and_desktop() {
    let cli = Broker::computer_directory(&env());
    let other = Environment::new("http://127.0.0.1:19080/api/v1", env().web()).unwrap();
    assert_ne!(cli, Broker::computer_directory(&other));
    assert_ne!(cli, crate::platform::paths::data_dir());
    assert_eq!(cli, Broker::computer_directory(&env()));
}

#[test]
fn pinned_computer_command_does_not_rotate_or_clear_the_login_after_a_late_401() {
    let (broker, remote, store) = setup();
    login(&broker, "alice").unwrap();
    let binding = binding(&broker);
    broker.pin_computer_access(&binding).unwrap();
    *remote.request_error.lock().unwrap() = Some(Error::InvalidCredentials);
    assert_eq!(
        broker
            .request(&binding, &request(reqwest::Method::GET))
            .err(),
        Some(Error::SessionChanged)
    );
    assert_eq!(remote.requests.load(Ordering::SeqCst), 1);
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), 0);
    assert!(store.load().unwrap().unwrap().refresh.valid());
}

#[test]
fn sign_out_disables_new_client_work_while_remote_revocation_is_in_flight() {
    let (broker, remote, _) = setup();
    login(&broker, "alice").unwrap();
    let original = broker.signed_in_binding().unwrap();
    let gate = Arc::new(Gate::default());
    let held = gate.clone();
    *remote.logout_hook.lock().unwrap() = Some(Arc::new(move || held.block()));
    broker.sign_out();
    gate.entered();
    // A scheduled retry must never interrupt revocation.
    broker.restore();
    let during = snapshot(&broker);
    let offered = broker.signed_in_binding();
    gate.release();
    wait(|| snapshot(&broker).status == Status::SignedOut);
    assert_eq!(during.status, Status::SigningOut);
    assert!(broker.check_binding(&original).is_err());
    assert!(offered.is_none(), "signing out must not lend a fresh login");
    assert!(broker.signed_in_binding().is_none());
}

#[test]
fn restoring_an_installation_does_not_lend_its_unverified_identity_to_new_work() {
    let (original, remote, store) = setup();
    login(&original, "alice").unwrap();
    let restored = Broker::new(env(), remote.clone(), store).0;
    let gate = Arc::new(Gate::default());
    let worker = gate.clone();
    *remote.refresh_hook.lock().unwrap() = Some(Arc::new(move || worker.block()));
    restored.restore();
    gate.entered();
    let restoring = snapshot(&restored);
    restored.restore();
    let during = restored.signed_in_binding();
    let access = restored.check_binding(&restoring.account.as_ref().unwrap().binding);
    gate.release();
    assert_eq!(access, Err(Error::SessionChanged));
    wait(|| snapshot(&restored).status == Status::Authenticated);
    assert_eq!(restoring.account.unwrap().binding.user, "alice");
    assert_eq!(restoring.status, Status::Restoring);
    assert!(during.is_none());
    assert_eq!(remote.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(restored.signed_in_binding().unwrap().user, "alice");
}
