use super::{
    callback,
    http::{Http, Remote},
    model::*,
    store::Store,
};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct BrowserEvent {
    pub epoch: u64,
    pub url: String,
    expires: Instant,
}
struct Flight<T> {
    result: Mutex<Option<Result<T>>>,
    ready: Condvar,
}
impl<T: Clone> Flight<T> {
    fn new() -> Self {
        Self {
            result: Mutex::new(None),
            ready: Condvar::new(),
        }
    }
    fn wait(&self, fence: &Fence) -> Result<T> {
        let mut result = self.result.lock().unwrap();
        loop {
            fence.check()?;
            if let Some(result) = &*result {
                return result.clone();
            }
            result = self
                .ready
                .wait_timeout(result, Duration::from_millis(100))
                .unwrap()
                .0;
        }
    }
}
#[derive(Default)]
struct Mutation {
    rollback: Option<Option<Credential>>,
}
struct State {
    environment: Environment,
    epoch: u64,
    credential: Option<Credential>,
    session: Option<Session>,
    status: Status,
    error: Option<Error>,
    flight: Option<Arc<Flight<Session>>>,
    login: Option<BrowserEvent>,
    initialized: bool,
    initializing: Option<Arc<Flight<()>>>,
    closing: bool,
    logout_pending: bool,
    /// Sign-ins committed so far: a newer one is a new session generation.
    sign_ins: u64,
}
pub struct Broker {
    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    test_profile: Option<(tempfile::TempDir, crate::identity::MemoryKeys)>,
    /// An independently authenticated terminal client has its own revocable registration.
    computer_profile: Option<std::path::PathBuf>,
    pub(super) control: Arc<Control>,
    instance: uuid::Uuid,
    state: Mutex<State>,
    remote: Arc<dyn Remote>,
    store: Arc<dyn Store>,
    mutations: Mutex<Mutation>,
    updates: tokio::sync::watch::Sender<Snapshot>,
    browser: async_channel::Sender<BrowserEvent>,
}
impl Broker {
    /// CLI sessions bind their calling identity to an isolated profile.
    pub fn computer_profile(&self) -> Option<&std::path::Path> {
        self.computer_profile.as_deref()
    }

    /// One explicit browser sign-in, isolated from all persistent accounts.
    pub fn temporary(
        environment: Environment,
    ) -> Result<(Arc<Self>, async_channel::Receiver<BrowserEvent>)> {
        Ok(Self::build(
            environment,
            Arc::new(Http::new()?),
            Arc::new(super::store::SessionOnly::default()),
            None,
        ))
    }

    pub fn native(
        environment: Environment,
    ) -> Result<(Arc<Self>, async_channel::Receiver<BrowserEvent>)> {
        Self::native_profile(environment, None, true)
    }
    /// Desktop restores on a worker and checks storage again on each explicit
    /// login. A keyring unavailable at launch must not disable that broker.
    pub fn desktop(
        environment: Environment,
    ) -> Result<(Arc<Self>, async_channel::Receiver<BrowserEvent>)> {
        Self::native_profile(environment, None, false)
    }
    /// Keep the desktop's rotating refresh credential and caller key out of
    /// the command-line client, even when both use the same Cloud account.
    pub fn native_computer(
        environment: Environment,
    ) -> Result<(Arc<Self>, async_channel::Receiver<BrowserEvent>)> {
        let profile = Self::computer_directory(&environment);
        Self::native_profile(environment, Some(profile), true)
    }
    pub fn computer_directory(environment: &Environment) -> std::path::PathBuf {
        let service = format!("{}\n{}", environment.api(), environment.web());
        crate::platform::paths::data_dir()
            .join("computer-cli")
            .join(blake3::hash(service.as_bytes()).to_hex().as_str())
    }
    fn native_profile(
        environment: Environment,
        profile: Option<std::path::PathBuf>,
        probe_now: bool,
    ) -> Result<(Arc<Self>, async_channel::Receiver<BrowserEvent>)> {
        let mut keychain = super::store::Keychain::new(profile.as_deref());
        if environment.self_hosted {
            keychain.scope_to(&environment);
        }
        if probe_now && !keychain.is_available() {
            return Err(Error::Unsupported);
        }
        Ok(Self::build(
            environment,
            Arc::new(Http::new()?),
            Arc::new(keychain),
            profile,
        ))
    }
    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    pub(super) fn new(
        environment: Environment,
        remote: Arc<dyn Remote>,
        store: Arc<dyn Store>,
    ) -> (Arc<Self>, async_channel::Receiver<BrowserEvent>) {
        let (mut broker, browser) = Self::build(environment, remote, store, None);
        Arc::get_mut(&mut broker)
            .expect("new fixture broker")
            .test_profile = Some((
            tempfile::tempdir().expect("isolated fixture profile"),
            Default::default(),
        ));
        (broker, browser)
    }

    /// Keep registration files and signing prompts out of the user's profile
    /// when exercising a simulated login, including in a linked desktop test.
    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    pub fn fixture_identity(
        &self,
        client: bool,
        deployment: &str,
    ) -> Option<crate::identity::DeviceIdentity> {
        let (root, keys) = self.test_profile.as_ref()?;
        let file = if client { "client.json" } else { "server.json" };
        Some(crate::identity::DeviceIdentity::new(
            root.path().join(file),
            Box::new(keys.clone()),
            deployment,
        ))
    }

    fn build(
        environment: Environment,
        remote: Arc<dyn Remote>,
        store: Arc<dyn Store>,
        computer_profile: Option<std::path::PathBuf>,
    ) -> (Arc<Self>, async_channel::Receiver<BrowserEvent>) {
        let (browser, receiver) = async_channel::bounded(4);
        let snapshot = Snapshot {
            epoch: 1,
            environment: environment.clone(),
            status: Status::SignedOut,
            account: None,
            error: None,
            can_reopen: false,
        };
        (
            Arc::new(Self {
                #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
                test_profile: None,
                computer_profile,
                control: Control::new(),
                instance: uuid::Uuid::new_v4(),
                state: Mutex::new(State {
                    environment,
                    epoch: 1,
                    credential: None,
                    session: None,
                    status: Status::SignedOut,
                    error: None,
                    flight: None,
                    login: None,
                    initialized: false,
                    initializing: None,
                    closing: false,
                    logout_pending: false,
                    sign_ins: 0,
                }),
                remote,
                store,
                mutations: Mutex::default(),
                updates: tokio::sync::watch::channel(snapshot).0,
                browser,
            }),
            receiver,
        )
    }
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<Snapshot> {
        self.updates.subscribe()
    }
    pub fn current(&self, epoch: u64) -> bool {
        let fence = self.control.fence();
        fence.epoch == epoch && fence.check().is_ok()
    }
    fn publish(&self, state: &State) {
        let next = Snapshot {
            epoch: state.epoch,
            environment: state.environment.clone(),
            status: state.status,
            account: state.credential.as_ref().map(|c| Account {
                email: c.email.clone(),
                binding: self.binding(state, c),
            }),
            error: state.error,
            can_reopen: state
                .login
                .as_ref()
                .is_some_and(|e| e.expires > Instant::now()),
        };
        self.updates.send_if_modified(|current| {
            if *current == next {
                false
            } else {
                *current = next;
                true
            }
        });
    }
    fn binding(&self, state: &State, credential: &Credential) -> Binding {
        Binding {
            environment: state.environment.clone(),
            user: credential.user.clone(),
            instance: self.instance,
            epoch: state.epoch,
        }
    }
    fn update(&self, fence: &Fence, change: impl FnOnce(&mut State)) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        fence.check()?;
        if state.closing {
            return Err(Error::SessionChanged);
        }
        state.epoch = fence.epoch;
        change(&mut state);
        self.publish(&state);
        Ok(())
    }
    fn begin(&self, status: Status) -> Result<Fence> {
        let mut state = self.state.lock().unwrap();
        self.control.fence().check()?;
        if state.closing {
            return Err(Error::SessionChanged);
        }
        let epoch = self.control.advance();
        let fence = Fence {
            control: self.control.clone(),
            epoch,
            deadline: None,
            cancel: None,
        };
        state.epoch = epoch;
        state.status = status;
        state.logout_pending |= status == Status::SigningOut;
        state.error = None;
        state.flight = None;
        state.login = None;
        state.initialized = false;
        state.initializing = None;
        self.publish(&state);
        Ok(fence)
    }
    fn fail(&self, fence: &Fence, error: Error) {
        // Expiry retires the attempt, not its right to publish the final state.
        // Only a newer generation/disposal may suppress this completion.
        let mut completion = fence.clone();
        completion.deadline = None;
        let _ = self.update(&completion, |s| {
            s.login = None;
            s.status =
                if matches!(error, Error::SecureStorage | Error::SecureStorageLocked)
                    && (s.credential.is_some() || s.logout_pending)
                {
                    Status::StorageBlocked
                } else if matches!(s.status, Status::SigningIn | Status::SignedOut)
                    && s.session.as_ref().is_some_and(Session::fresh)
                {
                    Status::Authenticated
                } else if s.credential.is_some() {
                    Status::Offline
                } else {
                    Status::SignedOut
                };
            s.error = Some(error);
        });
    }
    pub fn restore(self: &Arc<Self>) {
        let broker = self.clone();
        let fence = self.control.fence();
        {
            let mut state = self.state.lock().unwrap();
            if fence.check().is_err()
                || state.closing
                || state.logout_pending
                || state.status.establishing_login()
                || state.status == Status::SigningOut
            {
                return;
            }
            state.status = Status::Restoring;
            state.error = None;
            self.publish(&state);
        }
        std::thread::spawn(move || {
            if let Err(error) = broker.restore_now(&fence) {
                broker.fail(&fence, error);
            }
        });
    }
    fn restore_now(&self, fence: &Fence) -> Result<()> {
        let mut serial = self.mutations.lock().unwrap();
        fence.check()?;
        self.reconcile_store(&mut serial, false)?;
        let credential = self.store.load()?;
        let rejected = {
            let mut state = self.state.lock().unwrap();
            fence.check()?;
            let credential = credential.filter(|c| c.environment == state.environment);
            if state.credential.as_ref().is_some_and(|old| {
                credential
                    .as_ref()
                    .is_none_or(|new| old.user != new.user || old.environment != new.environment)
            }) {
                state.epoch = self.control.advance();
                state.credential = None;
                state.session = None;
                state.flight = None;
                state.status = Status::SignedOut;
                state.error = Some(Error::SessionChanged);
                self.publish(&state);
                return Err(Error::SessionChanged);
            }
            let rejected = state.session.as_ref().map(|s| s.access.clone());
            state.credential = credential;
            if state.credential.is_none() {
                state.session = None;
                state.status = Status::SignedOut;
                self.publish(&state);
                return Ok(());
            }
            self.publish(&state);
            rejected
        };
        drop(serial);
        // Only restoration can use the credential before the remote has
        // validated it. A picker or catalog cannot borrow this login yet.
        self.obtain_session(fence, rejected.as_ref())?;
        self.update(fence, |s| {
            s.status = Status::Authenticated;
            s.error = None;
        })
    }
    pub fn sign_in(self: &Arc<Self>) {
        self.sign_in_until(Instant::now() + Duration::from_secs(600));
    }
    /// The same browser sign-in, opened on the web's sign-up page.
    pub fn sign_up(self: &Arc<Self>) {
        drop(self.start(
            Entry::SignUp,
            Instant::now() + Duration::from_secs(600),
        ));
    }
    pub(super) fn sign_in_until(self: &Arc<Self>, deadline: Instant) {
        drop(self.start(Entry::SignIn, deadline));
    }
    /// A short-lived client must let the browser callback finish writing
    /// its response before exiting, even after credentials have been saved.
    pub fn sign_in_tracked(self: &Arc<Self>) -> Result<std::thread::JoinHandle<()>> {
        self.start(Entry::SignIn, Instant::now() + Duration::from_secs(600))
    }
    fn start(
        self: &Arc<Self>,
        entry: Entry,
        deadline: Instant,
    ) -> Result<std::thread::JoinHandle<()>> {
        let fence = self.begin(Status::SigningIn)?;
        let broker = self.clone();
        // The result page speaks the app's language.
        let locale = super::result_page::locale(&crate::localization::current_code(), None);
        Ok(std::thread::spawn(move || {
            let mut fence = fence;
            fence.deadline = Some(deadline);
            // A system unlock prompt can outlive this sign-in attempt.
            if let Err(error) = fence
                .check()
                .and_then(|_| broker.store.prepare_sign_in())
                .and_then(|_| fence.check())
            {
                broker.fail(&fence, error);
                return;
            }
            let environment = broker.state.lock().unwrap().environment.clone();
            let result = broker
                .remote
                .providers(&environment, &fence)
                .and_then(|_| callback::run(&broker, environment, entry, locale, &fence));
            if let Err(error) = result {
                broker.fail(&fence, error);
            }
        }))
    }
    pub fn reopen(&self) {
        let state = self.state.lock().unwrap();
        if self.current(state.epoch)
            && let Some(event) = &state.login
            && event.expires > Instant::now()
        {
            let _ = self.browser.try_send(event.clone());
        }
    }
    pub fn browser_current(&self, event: &BrowserEvent) -> bool {
        let state = self.state.lock().unwrap();
        self.current(event.epoch)
            && state.status == Status::SigningIn
            && event.expires > Instant::now()
            && state
                .login
                .as_ref()
                .is_some_and(|current| current.url == event.url && current.epoch == event.epoch)
    }
    /// Abandons the sign-in in flight: the phone's in-app sign-in page can be
    /// closed by the user (desktop never cancels; tests stop one here).
    pub fn cancel(&self) {
        let Ok(fence) = self.begin(Status::SignedOut) else {
            return;
        };
        self.fail(&fence, Error::Cancelled);
    }
    pub(super) fn browser_ready(&self, fence: &Fence, url: String) -> Result<()> {
        let event = BrowserEvent {
            epoch: fence.epoch,
            url,
            expires: fence
                .deadline
                .unwrap_or_else(|| Instant::now() + Duration::from_secs(600)),
        };
        self.update(fence, |s| s.login = Some(event.clone()))?;
        self.browser.try_send(event).map_err(|_| Error::Unavailable)
    }
    pub(super) fn complete_login(
        &self,
        environment: Environment,
        input: callback::Input,
        verifier: &Secret,
        fence: &Fence,
    ) -> Result<()> {
        fence.check()?;
        let session = match input {
            callback::Input::Code(code) => {
                self.remote.exchange(&environment, &code, verifier, fence)?
            }
            callback::Input::Refresh(refresh) => {
                let provisional = Credential {
                    version: 1,
                    environment,
                    user: String::new(),
                    email: String::new(),
                    refresh,
                };
                self.remote.refresh(&provisional, fence)?
            }
            callback::Input::Cancelled => return Err(Error::Cancelled),
            callback::Input::Rejected(_) => return Err(Error::InvalidResponse),
        };
        self.adopt(&session, fence)?;
        // Initialization failure does not undo successful authentication. The
        // existing server endpoint is idempotent; no workspace is opened here.
        let mut initialized = fence.clone();
        initialized.deadline = None;
        let _ = self.initialize(&session, &initialized);
        initialized.check()
    }
    fn reconcile_store(&self, mutation: &mut Mutation, clear: bool) -> Result<()> {
        if clear {
            self.store.clear()?;
        } else if let Some(previous) = &mutation.rollback {
            match previous {
                Some(value) => self.store.save(value)?,
                None => self.store.clear()?,
            }
        }
        mutation.rollback = None;
        Ok(())
    }
    fn report_storage_error(&self) {
        let fence = self.control.fence();
        let _ = self.update(&fence, |s| {
            s.status = Status::StorageBlocked;
            s.error = Some(Error::SecureStorage);
        });
    }
    fn adopt(&self, session: &Session, fence: &Fence) -> Result<()> {
        let mut mutation = self.mutations.lock().unwrap();
        fence.check()?;
        self.reconcile_store(&mut mutation, false)?;
        mutation.rollback = Some(self.store.load()?);
        let committed = self.store.save(&session.credential).and_then(|_| {
            self.update(fence, |s| {
                s.credential = Some(session.credential.clone());
                s.session = Some(session.clone());
                s.status = Status::Authenticated;
                s.error = None;
                s.login = None;
                s.logout_pending = false;
                s.sign_ins += 1;
            })
        });
        if committed.is_ok() {
            mutation.rollback = None;
        } else if self.reconcile_store(&mut mutation, false).is_err() {
            // Keep failed cleanup owned by the serialized mutation coordinator.
            // A cancelled attempt must not leave an undisclosed saved login.
            self.report_storage_error();
            return Err(Error::SecureStorage);
        }
        committed
    }
    fn initialize(&self, session: &Session, fence: &Fence) -> Result<()> {
        let (flight, leader) = {
            let mut state = self.state.lock().unwrap();
            fence.check()?;
            if state.initialized {
                return Ok(());
            }
            if let Some(flight) = &state.initializing {
                (flight.clone(), false)
            } else {
                let flight = Arc::new(Flight::new());
                state.initializing = Some(flight.clone());
                (flight, true)
            }
        };
        if leader {
            let result = self.remote.initialize(session, fence);
            let _ = self.update(fence, |s| {
                s.initialized = result.is_ok();
                s.initializing = None;
            });
            *flight.result.lock().unwrap() = Some(result);
            flight.ready.notify_all();
        }
        flight.wait(fence)
    }
    fn authorized(&self, binding: &Binding) -> Result<Fence> {
        let fence = self.control.fence();
        fence.check()?;
        let state = self.state.lock().unwrap();
        if state.closing
            || state.epoch != fence.epoch
            || binding.epoch != fence.epoch
            || binding.instance != self.instance
            || binding.environment != state.environment
            || !state
                .credential
                .as_ref()
                .is_some_and(|c| c.user == binding.user)
            || !state.status.permits_requests()
        {
            return Err(Error::SessionChanged);
        }
        Ok(fence)
    }
    /// Call under the Computer login lock after restore. The command can use
    /// this access token but must never rotate or clear another process's login.
    pub fn pin_computer_access(&self, binding: &Binding) -> Result<()> {
        let _serial = self.mutations.lock().unwrap();
        let fence = self.authorized(binding)?;
        let mut state = self.state.lock().unwrap();
        fence.check()?;
        if state.status != Status::Authenticated {
            return Err(Error::SessionChanged);
        }
        let session = state.session.as_mut().ok_or(Error::SessionChanged)?;
        session.credential.refresh = Secret(String::new());
        state
            .credential
            .as_mut()
            .ok_or(Error::SessionChanged)?
            .refresh = Secret(String::new());
        Ok(())
    }

    fn session_for(&self, binding: &Binding, rejected: Option<&Secret>) -> Result<Session> {
        self.obtain_session(&self.authorized(binding)?, rejected)
    }

    fn obtain_session(&self, fence: &Fence, rejected: Option<&Secret>) -> Result<Session> {
        let (flight, leader, credential) = {
            let mut state = self.state.lock().unwrap();
            fence.check()?;
            if let Some(session) = &state.session
                && session.fresh()
                && rejected.is_none_or(|token| token.0 != session.access.0)
            {
                return Ok(session.clone());
            }
            let credential = state.credential.clone().ok_or(Error::InvalidCredentials)?;
            if !credential.refresh.valid() {
                return Err(Error::SessionChanged);
            }
            if let Some(flight) = &state.flight {
                (flight.clone(), false, credential)
            } else {
                let flight = Arc::new(Flight::new());
                state.flight = Some(flight.clone());
                if state.status != Status::Restoring {
                    state.status = Status::Refreshing;
                }
                self.publish(&state);
                (flight, true, credential)
            }
        };
        if leader {
            let result = self.remote.refresh(&credential, fence).and_then(|session| {
                fence.check()?;
                if session.credential.environment != credential.environment {
                    return Err(Error::InvalidCredentials);
                }
                // `rotateGeneration`: the server renewed another account.
                // It is adopted, and every lease of the old one ends.
                let rotated = session.credential.user != credential.user;
                self.adopt(&session, fence)?;
                if rotated {
                    let mut state = self.state.lock().unwrap();
                    state.epoch = self.control.advance();
                    state.flight = None;
                    state.initialized = false;
                    self.publish(&state);
                }
                Ok(session)
            });
            // Only this generation may clear credentials. A late 401 cannot
            // erase a replacement account or its durable credential.
            if result.as_ref().err() == Some(&Error::InvalidCredentials) && fence.check().is_ok() {
                self.invalidate_credential(fence);
            } else if let Err(error) = result {
                self.fail(fence, error);
            }
            let _ = self.update(fence, |s| {
                if s.flight.as_ref().is_some_and(|f| Arc::ptr_eq(f, &flight)) {
                    s.flight = None;
                }
            });
            *flight.result.lock().unwrap() = Some(result);
            flight.ready.notify_all();
        }
        flight.wait(fence)
    }
    fn invalidate_credential(&self, fence: &Fence) {
        let mut mutation = self.mutations.lock().unwrap();
        if fence.check().is_err() {
            return;
        }
        let cleared = self.reconcile_store(&mut mutation, true);
        // Revocation fences existing resource consumers even when Keychain fails.
        let mut state = self.state.lock().unwrap();
        if fence.check().is_err() {
            return;
        }
        state.epoch = self.control.advance();
        state.credential = None;
        state.session = None;
        state.flight = None;
        state.logout_pending = cleared.is_err();
        state.error = Some(cleared.err().unwrap_or(Error::InvalidCredentials));
        state.status = if cleared.is_ok() {
            Status::SignedOut
        } else {
            Status::StorageBlocked
        };
        self.publish(&state);
    }
    pub fn sign_out(self: &Arc<Self>) {
        let Ok(fence) = self.begin(Status::SigningOut) else {
            return;
        };
        let broker = self.clone();
        std::thread::spawn(move || {
            let (credential, session) = {
                let mut state = broker.state.lock().unwrap();
                if fence.check().is_err() {
                    return;
                }
                (state.credential.take(), state.session.take())
            };
            // `signOut`: the server revokes the session first (bounded), then
            // the local copy goes; a revocation that cannot be reached does
            // not keep the account signed in here.
            let revoked = credential.as_ref().map(|credential| {
                let control = Control::new();
                let mut remote_fence = control.fence();
                remote_fence.deadline = Some(Instant::now() + Duration::from_secs(4));
                broker
                    .remote
                    .logout(credential, session.as_ref(), &remote_fence)
                    .is_ok()
            });
            let cleared = {
                let mut mutation = broker.mutations.lock().unwrap();
                if fence.check().is_err() {
                    // A sign-in began meanwhile: remove only the credential
                    // this sign-out was for, never its replacement.
                    let ours = broker.store.load().ok().flatten().is_some_and(|stored| {
                        credential.as_ref().is_some_and(|c| {
                            c.user == stored.user && c.refresh.0 == stored.refresh.0
                        })
                    });
                    if ours {
                        let _ = broker.reconcile_store(&mut mutation, true);
                    }
                    return;
                }
                broker.reconcile_store(&mut mutation, true)
            };
            let _ = broker.update(&fence, |s| {
                s.logout_pending = cleared.is_err();
                s.status = if cleared.is_ok() {
                    Status::SignedOut
                } else {
                    Status::StorageBlocked
                };
                s.error = match (cleared, revoked) {
                    (Err(error), _) => Some(error),
                    (Ok(()), Some(false)) => Some(Error::RemoteLogoutUnavailable),
                    _ => None,
                };
            });
        });
    }
    /// Internal native consumer API: no caller receives an access token. A
    /// 401 refreshes the session and replays the request once, whatever its
    /// method (`requestSessionApi`): the server refused it before acting.
    /// When the same account signs in again while a request is in flight,
    /// what is safe to send again (`ApiRequest::safe_session_retry`) is
    /// replayed once under the newer session
    /// (`retrySessionApiWithCurrentGeneration`). Nothing else is replayed.
    pub fn request(&self, binding: &Binding, request: &ApiRequest) -> Result<serde_json::Value> {
        self.request_scoped(binding, request, &super::Cancellation::default())
    }
    pub fn check_binding(&self, binding: &Binding) -> Result<()> {
        self.authorized(binding).map(|_| ())
    }
    pub fn request_scoped(
        &self,
        binding: &Binding,
        request: &ApiRequest,
        cancel: &super::Cancellation,
    ) -> Result<serde_json::Value> {
        self.request_scoped_with_headers(binding, request, &[], cancel)
    }
    pub fn request_scoped_with_headers(
        &self,
        binding: &Binding,
        request: &ApiRequest,
        extra_headers: &[(String, String)],
        cancel: &super::Cancellation,
    ) -> Result<serde_json::Value> {
        let sign_ins = || self.state.lock().unwrap().sign_ins;
        let before = sign_ins();
        match self.request_once(binding, request, extra_headers, cancel) {
            Err(error @ (Error::SessionChanged | Error::OutcomeUnknown))
                if request.safe_session_retry() && sign_ins() > before =>
            {
                // Only a newer sign-in of the same account in the same
                // environment, never another actor.
                match self.signed_in_binding().filter(|current| {
                    current != binding
                        && current.user == binding.user
                        && current.environment == binding.environment
                }) {
                    Some(current) if cancel.check().is_ok() => {
                        self.request_once(&current, request, extra_headers, cancel)
                    }
                    _ => Err(error),
                }
            }
            result => result,
        }
    }
    fn request_once(
        &self,
        binding: &Binding,
        request: &ApiRequest,
        extra_headers: &[(String, String)],
        cancel: &super::Cancellation,
    ) -> Result<serde_json::Value> {
        let mut fence = self.authorized(binding)?;
        fence.cancel = Some(cancel.clone());
        fence.check()?;
        binding.environment.api_url(&request.path, &request.query)?;
        let session = self.session_for(binding, None)?;
        let _ = self.initialize(&session, &fence);
        fence.check()?;
        let mut result = self
            .remote
            .request_with_headers(&session, request, extra_headers, &fence);
        if result.as_ref().err() == Some(&Error::InvalidCredentials) {
            let session = self.session_for(binding, Some(&session.access))?;
            result = self
                .remote
                .request_with_headers(&session, request, extra_headers, &fence);
        }
        let valid = fence.check();
        if matches!(result, Err(Error::Unavailable | Error::Timeout)) {
            let _ = self.update(&fence, |s| s.status = Status::Offline);
        }
        // A server error or timeout after a non-idempotent mutation was sent is ambiguous.
        let ambiguous_response =
            matches!(result, Err(Error::Response(status, _, _)) if status >= 500 || status == 408);
        if !request.preserves_failure()
            && (valid.is_err()
                || ambiguous_response
                || matches!(
                    result,
                    Err(Error::Unavailable
                        | Error::Timeout
                        | Error::SessionChanged
                        | Error::Cancelled
                        | Error::InvalidResponse)
                ))
        {
            return Err(Error::OutcomeUnknown);
        }
        valid?;
        if result.is_ok() {
            self.update(&fence, |s| {
                s.status = Status::Authenticated;
                s.error = None;
            })?;
        }
        result
    }
    pub fn stream(
        &self,
        binding: &Binding,
        request: &ApiRequest,
        cancel: &super::Cancellation,
        sink: &mut super::transport::StreamSink<'_>,
    ) -> Result<()> {
        self.stream_with_headers(binding, request, &[], cancel, sink)
    }
    pub fn stream_with_headers(
        &self,
        binding: &Binding,
        request: &ApiRequest,
        extra_headers: &[(String, String)],
        cancel: &super::Cancellation,
        sink: &mut super::transport::StreamSink<'_>,
    ) -> Result<()> {
        if request.method != reqwest::Method::GET || request.body.is_some() {
            return Err(Error::Configuration);
        }
        let mut fence = self.authorized(binding)?;
        fence.cancel = Some(cancel.clone());
        fence.check()?;
        let mut session = self.session_for(binding, None)?;
        let mut retried_401 = false;
        loop {
            fence.check()?;
            let result = self.remote.stream_with_headers(
                &session,
                request,
                extra_headers,
                &fence,
                &mut |event| {
                    fence.check()?;
                    if matches!(event, super::StreamEvent::Connected) {
                        self.update(&fence, |state| {
                            state.status = Status::Authenticated;
                            state.error = None;
                        })?;
                    }
                    sink(event)
                },
            );
            fence.check()?;
            // Planned renewal is not a transport failure and must not consume
            // the Provider's bounded reconnect budget. Never cross bindings.
            if result == Err(Error::Expired)
                || (result == Err(Error::InvalidCredentials) && !retried_401)
            {
                retried_401 |= result == Err(Error::InvalidCredentials);
                session = self.session_for(binding, Some(&session.access))?;
            } else {
                return result;
            }
        }
    }
    /// `openHostTunnelSocket`: the byte tunnel to a folder on the owner's
    /// other computer; the SSH session inside it is end to end. A session
    /// request first refreshes an expiring token and checks the account. The
    /// address must be a folder's tunnel in the PuppyOne host family.
    pub fn server_tunnel(
        &self,
        binding: &Binding,
        url: &url::Url,
        cancel: &super::Cancellation,
    ) -> Result<super::ServerTunnel> {
        self.server_tunnel_with_headers(binding, url, &[], cancel)
    }
    pub fn server_tunnel_with_headers(
        &self,
        binding: &Binding,
        url: &url::Url,
        extra_headers: &[(String, String)],
        cancel: &super::Cancellation,
    ) -> Result<super::ServerTunnel> {
        let servers = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::GET,
            path: "/hosts".into(),
            query: vec![],
            body: None,
        };
        self.request_scoped(binding, &servers, cancel)?;
        if !tunnel_address(url, &binding.environment) {
            return Err(Error::Configuration);
        }
        let mut fence = self.authorized(binding)?;
        fence.cancel = Some(cancel.clone());
        fence.check()?;
        let session = self.session_for(binding, None)?;
        let mut result =
            self.remote
                .server_tunnel_with_headers(&session, url, extra_headers, &fence);
        if matches!(result, Err(Error::InvalidCredentials)) {
            let session = self.session_for(binding, Some(&session.access))?;
            result = self
                .remote
                .server_tunnel_with_headers(&session, url, extra_headers, &fence);
        }
        fence.check()?;
        result
    }
    /// `VncScreenViewer`: opens `/projects/{project}/workbench/screen/stream`
    /// with a single-use ticket subprotocol (`puppyone.screen.v1`,
    /// `puppyone.screen.ticket.<ticket>`). No bearer token is sent.
    pub fn screen_stream(
        &self,
        binding: &Binding,
        project: &str,
        protocols: (&str, &str),
        cancel: &super::Cancellation,
    ) -> Result<super::ScreenSocket> {
        if project.is_empty()
            || project.len() > 100
            || !project
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(Error::Configuration);
        }
        if protocols.0 != "puppyone.screen.v1"
            || !protocols
                .1
                .strip_prefix("puppyone.screen.ticket.")
                .is_some_and(|t| {
                    !t.is_empty()
                        && t.len() <= 512
                        && t.bytes().all(|b| b.is_ascii_graphic() && b != b',')
                })
        {
            return Err(Error::Configuration);
        }
        let mut fence = self.authorized(binding)?;
        fence.cancel = Some(cancel.clone());
        fence.check()?;
        let http_url = binding
            .environment
            .api_url(&format!("/projects/{project}/workbench/screen/stream"), &[])?;
        let scheme = match http_url.scheme() {
            "https" => "wss",
            "http" => "ws",
            _ => return Err(Error::Configuration),
        };
        let ws_raw = format!("{scheme}{}", &http_url.as_str()[http_url.scheme().len()..]);
        let url = url::Url::parse(&ws_raw).map_err(|_| Error::Configuration)?;
        let socket = self.remote.screen_stream(&url, protocols, &fence)?;
        fence.check()?;
        Ok(socket)
    }
    /// Opens `/projects/{project}/workbench/screen/signal` for WebRTC SDP/ICE
    /// signaling with a single-use ticket subprotocol (`puppyone.screen.signal.v1`,
    /// `puppyone.screen.ticket.<ticket>`). Zero media bytes cross the API server.
    pub fn screen_signal(
        &self,
        binding: &Binding,
        project: &str,
        protocols: (&str, &str),
        cancel: &super::Cancellation,
    ) -> Result<super::ScreenSocket> {
        if project.is_empty()
            || project.len() > 100
            || !project
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(Error::Configuration);
        }
        if protocols.0 != "puppyone.screen.signal.v1"
            || !protocols
                .1
                .strip_prefix("puppyone.screen.ticket.")
                .is_some_and(|t| {
                    !t.is_empty()
                        && t.len() <= 512
                        && t.bytes().all(|b| b.is_ascii_graphic() && b != b',')
                })
        {
            return Err(Error::Configuration);
        }
        let mut fence = self.authorized(binding)?;
        fence.cancel = Some(cancel.clone());
        fence.check()?;
        let http_url = binding
            .environment
            .api_url(&format!("/projects/{project}/workbench/screen/signal"), &[])?;
        let scheme = match http_url.scheme() {
            "https" => "wss",
            "http" => "ws",
            _ => return Err(Error::Configuration),
        };
        let ws_raw = format!("{scheme}{}", &http_url.as_str()[http_url.scheme().len()..]);
        let url = url::Url::parse(&ws_raw).map_err(|_| Error::Configuration)?;
        let socket = self.remote.screen_stream(&url, protocols, &fence)?;
        fence.check()?;
        Ok(socket)
    }
    /// `requestPublic`: a read of the paired Cloud that needs no account
    /// (the managed compute price list).
    pub fn public(&self, path: &str) -> Result<serde_json::Value> {
        let environment = self.state.lock().unwrap().environment.clone();
        let control = Control::new();
        self.remote.public(&environment, path, &control.fence())
    }
    /// Managed inference (`openAgentStream`): a single POST of the Chat
    /// Completions `body`, its stream delivered to `sink`. Never retried —
    /// a lost response may still have been charged. The wallet is read
    /// first (`/ai/balance`), so a refused account fails before anything
    /// is sent for inference.
    pub fn completion(
        &self,
        binding: &Binding,
        body: &serde_json::Value,
        request_id: &str,
        cancel: &super::Cancellation,
        sink: &mut super::transport::StreamSink<'_>,
    ) -> Result<()> {
        self.request_scoped(
            binding,
            &ApiRequest {
                idempotency_key: None,
                method: reqwest::Method::GET,
                path: "/ai/balance".into(),
                query: vec![],
                body: None,
            },
            cancel,
        )?;
        let mut fence = self.authorized(binding)?;
        fence.cancel = Some(cancel.clone());
        fence.check()?;
        let session = self.session_for(binding, None)?;
        self.remote
            .completion(&session, body, request_id, &fence, sink)
    }
    /// `requestTemplateDownload`: the template store's download for a
    /// release it keeps for accounts, as this account, once more with a
    /// fresh session if the first is refused. Only `url` on the store's
    /// fixed origin ever receives the credential.
    pub fn template_download(
        &self,
        binding: &Binding,
        url: &url::Url,
        release: &str,
        cancel: &super::Cancellation,
    ) -> Result<serde_json::Value> {
        let mut fence = self.authorized(binding)?;
        fence.cancel = Some(cancel.clone());
        fence.check()?;
        let body = serde_json::json!({ "release_id": release });
        let session = self.session_for(binding, None)?;
        let mut result = self.remote.template_download(&session, url, &body, &fence);
        if result.as_ref().err() == Some(&Error::InvalidCredentials) {
            let session = self.session_for(binding, Some(&session.access))?;
            result = self.remote.template_download(&session, url, &body, &fence);
        }
        fence.check()?;
        result
    }
    /// The signed-in account's binding, for owners outside the UI (the
    /// built-in Agent's managed compute).
    pub fn signed_in_binding(&self) -> Option<Binding> {
        self.updates
            .borrow()
            .signed_in_binding()
            .filter(|binding| self.current(binding.epoch))
            .cloned()
    }
    pub fn set_environment(&self, environment: Environment) {
        let Ok(fence) = self.begin(Status::SignedOut) else {
            return;
        };
        let _ = self.update(&fence, |s| {
            s.environment = environment;
            s.credential = None;
            s.session = None;
        });
    }
    pub fn shutdown(&self) {
        let mut state = self.state.lock().unwrap();
        state.closing = true;
        self.control.close();
    }
    /// Application close preflight, before GPUI's bounded last-chance quit hook.
    pub fn prepare_close(self: &Arc<Self>) -> async_channel::Receiver<Result<()>> {
        {
            let mut state = self.state.lock().unwrap();
            if !state.closing {
                state.epoch = self.control.advance();
            }
            state.closing = true;
            state.login = None;
            self.publish(&state);
        }
        self.drain_store()
    }
    pub fn shutdown_and_drain(self: &Arc<Self>) -> async_channel::Receiver<Result<()>> {
        self.shutdown();
        self.drain_store()
    }
    fn drain_store(self: &Arc<Self>) -> async_channel::Receiver<Result<()>> {
        let broker = self.clone();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let mut mutation = broker.mutations.lock().unwrap();
            let logout = broker.state.lock().unwrap().logout_pending;
            let result = broker.reconcile_store(&mut mutation, logout);
            let mut state = broker.state.lock().unwrap();
            if result.is_ok() {
                state.logout_pending = false;
                if logout {
                    state.credential = None;
                    state.session = None;
                    state.status = Status::SignedOut;
                }
            } else if broker.control.fence().check().is_ok() {
                // A failed preflight can be retried; do not irreversibly disable
                // the account owner while the application remains open.
                state.closing = false;
                state.status = Status::StorageBlocked;
                state.error = Some(Error::SecureStorage);
            }
            if broker.control.fence().check().is_ok() {
                broker.publish(&state);
            }
            let _ = tx.send_blocking(result);
        });
        rx
    }
}

/// Folder and device SSH tunnels and device screen signaling over WSS (WS only for loopback
/// development), with no credentials, query or fragment of its own.
pub(super) fn tunnel_address(url: &url::Url, env: &Environment) -> bool {
    let secure = match url.scheme() {
        "wss" => true,
        "ws" => false,
        _ => return false,
    };
    let origin = format!(
        "{}://{}",
        if secure { "https" } else { "http" },
        &url[url::Position::BeforeHost..url::Position::AfterPort]
    );
    let resource = url
        .path()
        .strip_prefix("/api/v1/hosts/folders/")
        .and_then(|rest| rest.strip_suffix("/tunnel"))
        .or_else(|| {
            url.path()
                .strip_prefix("/api/v1/hosts/devices/")
                .and_then(|s| {
                    s.strip_suffix("/screen")
                        .or_else(|| s.strip_suffix("/tunnel"))
                        .or_else(|| s.strip_suffix("/apps"))
                })
        });
    let trusted = if env.self_hosted {
        format!("{origin}/api/v1") == env.api()
    } else {
        super::model::endpoint(&origin, true).is_ok()
    };
    trusted
        && resource.is_some_and(|f| {
            f.len() == 36
                && uuid::Uuid::parse_str(f).is_ok()
                && f.bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'-'))
        })
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}
