//! The App's half of sharing this computer's folders (`host-ipc.mjs`):
//! PuppyOne Server runs on its own and serves them; the App finds it (and
//! starts it on sign-in), lends it the signed-in
//! person for the few Cloud calls that need one, reconciles the owner's
//! personal paths, and shows its status. Changing what a folder
//! allows is done here, on this computer, never from another.
use po_client::cloud_access::account::{
    Broker, Cancellation,
    model::{ApiRequest, Binding},
};
use po_client::server_access::{
    control::{self, Handler, Peer},
    access::Execution,
    connections::runtime,
};
use po_server_runtime::process::{SERVER_ARGUMENT, state_dir};
use gpui::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

/// A folder this computer shares, as its host reports it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedFolder {
    pub folder_id: String,
    pub name: String,
    pub writable: bool,
    pub root_path: PathBuf,
    /// Verified by this Server's registry. Older ServerConnections fail closed.
    #[serde(default)]
    pub personal_home: bool,
    #[serde(default)]
    pub execution: Execution,
}
/// `ComputerSharingStatus`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalServerStatus {
    pub screen_mode: Option<String>,
    pub device_exec: Option<bool>,
    #[serde(default)]
    pub screen_viewing: bool,
    #[serde(default)]
    pub state: String,
    pub device_id: Option<String>,
    #[serde(default)]
    pub paused: bool,
    /// Presence is independent of active path sharing.
    pub registered: Option<po_client::server_access::identity::Owner>,
    pub active: Option<po_client::server_access::identity::Owner>,
    pub previous_registration: Option<po_client::server_access::identity::Owner>,
    pub machine_id: Option<uuid::Uuid>,
    pub reconnect_account: Option<String>,
    pub sandbox: Option<String>,
    #[serde(default)]
    pub personal_owner: bool,
    #[serde(default)]
    pub home_pending: bool,
    pub deployment: Option<String>,
    #[serde(default)]
    pub supported: Option<po_client::server_access::access::FolderAccess>,
    #[serde(default)]
    pub folders: Vec<SharedFolder>,
    /// Terminals and Agents other computers run here now.
    #[serde(default)]
    pub running: Vec<Value>,
}

impl LocalServerStatus {
    /// A local Server advertises its own authority. No field from GET /hosts
    /// can make a different account, an old Server or a cloud VM personal.
    pub fn owner_paths(&self) -> bool {
        self.personal_owner
            && self.supported.is_some_and(|access| {
                access.allows(po_client::server_access::protocol::Capability::Agent)
            })
    }

    fn owner_matches(&self, api: &str, user: &str) -> bool {
        self.owner_paths()
            && !self.paused
            && self.deployment.as_deref() == Some(api.trim_end_matches('/'))
            && self.active.as_ref().is_some_and(|owner| {
                !user.is_empty() && owner.account_id == user && !owner.device_id.is_empty()
            })
    }

    /// Older ServerConnections only reported the sandbox. Unknown sandbox names must
    /// never enable guest programs.
    pub fn access(&self) -> po_client::server_access::access::FolderAccess {
        self.supported.unwrap_or_else(|| {
            let sandbox = matches!(self.sandbox.as_deref(), Some("seatbelt" | "bubblewrap"));
            po_client::server_access::access::FolderAccess::personal(true, sandbox)
        })
    }
}

type Account = Arc<Mutex<Option<(Arc<Broker>, Binding)>>>;

/// The Server engine's session statuses as its control channel tells them,
/// for the status reporter.
#[derive(Default)]
pub struct LocalServerStatuses {
    peer: Mutex<Option<Peer>>,
    subscribers: Mutex<
        Vec<
            tokio::sync::mpsc::UnboundedSender<
                crate::agent::contract::session_status::SessionStatusObservation,
            >,
        >,
    >,
}
impl LocalServerStatuses {
    fn heard(&self, data: Value) {
        if let Ok(observation) = serde_json::from_value(data) {
            self.subscribers
                .lock()
                .unwrap()
                .retain(|subscriber| subscriber.send(Clone::clone(&observation)).is_ok());
        }
    }
}
impl super::status_reporter::StatusSource for LocalServerStatuses {
    fn subscribe(
        &self,
    ) -> tokio::sync::mpsc::UnboundedReceiver<
        crate::agent::contract::session_status::SessionStatusObservation,
    > {
        let (sender, received) = tokio::sync::mpsc::unbounded_channel();
        self.subscribers.lock().unwrap().push(sender);
        received
    }
    fn snapshot(
        &self,
    ) -> futures_util::future::BoxFuture<
        'static,
        Option<Vec<crate::agent::contract::session_status::SessionStatusObservation>>,
    > {
        let peer = self.peer.lock().unwrap().clone();
        Box::pin(async move {
            let statuses = peer?.call("sessionStatuses", json!({})).await.ok()?;
            serde_json::from_value(statuses).ok()
        })
    }
}
/// Whether the person lets PuppyOne compute bill them (`experimental.payments`).
type Payments = Arc<dyn Fn() -> bool + Send + Sync>;

pub struct LocalServerConnection {
    /// Display metadata shared by the registration request and local settings.
    pub(crate) name: String,
    screen_request: u64,
    peer: Option<Peer>,
    connecting: bool,
    announcing: bool,
    automatic_access_enabled: bool,
    presence_retry: Option<std::time::Instant>,
    /// The account the host may borrow, as the App last saw it.
    account: Account,
    pub status: Option<LocalServerStatus>,
    /// Status events seen; a read answered after a newer event never
    /// overwrites it.
    status_events: u64,
    /// Shares and stops the host reported, by root (`markWorkspaceShared`).
    pub marks: Vec<(PathBuf, Option<String>)>,
    /// The person last signed in here, once known.
    last_user: Option<Option<String>>,
    /// The sign-in the Server last heard of (including broker instance): another one
    /// changes whom its PuppyOne compute bills.
    lent: Option<Option<Binding>>,
    /// Whether this profile participates in automatic account discovery.
    automatic_presence: bool,
    /// The host's state, beside the App's.
    dir: PathBuf,
    /// Migrate one path at a time, even if status changes mid-request.
    owner_syncing: bool,
    /// Back off on stale catalog entries so failed calls cannot loop on status.
    owner_attempts: std::collections::HashMap<String, std::time::Instant>,
    /// Its engine's session statuses, for the status reporter.
    statuses: Arc<LocalServerStatuses>,
}

struct Service(Entity<LocalServerConnection>);
impl Global for Service {}
pub fn global(cx: &mut App) -> Entity<LocalServerConnection> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let link = cx.new(|_| LocalServerConnection {
        name: hostname(),
        screen_request: 0,
        peer: None,
        connecting: false,
        announcing: false,
        automatic_access_enabled: false,
        automatic_presence: crate::platform::paths::automatic_server_presence(),
        presence_retry: None,
        account: Arc::default(),
        status: None,
        status_events: 0,
        marks: Vec::new(),
        last_user: None,
        lent: None,
        statuses: Arc::default(),
        owner_syncing: false,
        owner_attempts: Default::default(),
        // Tests bring a host of their own, never this user's.
        dir: if cfg!(test) {
            std::env::temp_dir().join(format!("puppyone-no-host-{}", std::process::id()))
        } else {
            state_dir(&crate::platform::paths::server_data_dir())
        },
    });
    cx.set_global(Service(link.clone()));
    link
}
pub fn read(cx: &App) -> Option<&LocalServerConnection> {
    cx.try_global::<Service>().map(|s| s.0.read(cx))
}

/// What the host asks of the App: who is signed in (never a credential)
/// and whether they let PuppyOne compute bill them, its own routes as that
/// person, and a short-lived model token for its PuppyOne compute
/// (ADR-025 C), asked for as that person while they allow it.
fn desktop(account: Account, payments: Payments) -> Handler {
    Arc::new(move |method, params| {
        let account = account.lock().unwrap().clone();
        let payments = payments();
        Box::pin(async move {
            let Some((broker, binding)) = account else {
                return match method.as_str() {
                    "session" => Ok(Value::Null),
                    _ => Err("Sign in before changing what this computer shares.".into()),
                };
            };
            match method.as_str() {
                "session" => Ok(json!({
                    "user_id": binding.user,
                    "session_generation": format!("{}:{}", binding.instance, binding.epoch),
                    "api_base_url": binding.environment.api(),
                    "payments": payments,
                })),
                "modelToken" => {
                    if !payments {
                        return Err("PuppyOne compute is off in this App's settings.".into());
                    }
                    // Only for the person still signed in.
                    if params["user_id"].as_str() != Some(binding.user.as_str()) {
                        return Err("Another person is signed in to PuppyOne now.".into());
                    }
                    let request = ApiRequest {
                        idempotency_key: None,
                        method: reqwest::Method::POST,
                        path: "/ai/model-tokens".into(),
                        query: vec![],
                        body: None,
                    };
                    tokio::task::spawn_blocking(move || {
                        broker
                            .request_scoped(&binding, &request, &Cancellation::default())
                            .map_err(|e| format!("{e:?}"))
                    })
                    .await
                    .map_err(|e| e.to_string())?
                }
                "api" | "verifyRegistration" => {
                    if let Some(expected) = params.get("expected")
                        && (expected["user_id"] != binding.user
                            || expected["api_base_url"] != binding.environment.api()
                            || expected["session_generation"]
                                != format!("{}:{}", binding.instance, binding.epoch))
                    {
                        return Err("The sign-in changed.".into());
                    }
                    if method == "verifyRegistration" {
                        if params.get("expected").is_none() {
                            return Err("The sign-in changed.".into());
                        }
                        return tokio::task::spawn_blocking(move || {
                            use po_client::cloud_access::gateway::{CloudGateway, AccessGateway};
                            let cloud = CloudGateway {
                                broker,
                                binding,
                                cancel: Default::default(),
                            };
                            let value = cloud
                                .catalog()
                                .map_err(|_| "Sign in again to reconnect this computer.")?;
                            verified_registration(&value, &params["deviceId"]).map(Value::Bool)
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    }
                    let route = params["route"].as_str().unwrap_or_default().to_owned();
                    let method = params["init"]["method"]
                        .as_str()
                        .unwrap_or("GET")
                        .to_owned();
                    if !po_transport::control::is_registration_route(&route) {
                        return Err("This request is not available to the host service.".into());
                    }
                    let method = reqwest::Method::from_bytes(method.as_bytes())
                        .ok()
                        .filter(|m| ["GET", "POST", "PATCH", "DELETE"].contains(&m.as_str()))
                        .ok_or("This request is not available to the host service.")?;
                    let request = ApiRequest {
                        idempotency_key: None,
                        method,
                        path: route,
                        query: vec![],
                        body: Some(params["init"]["body"].clone()).filter(|b| !b.is_null()),
                    };
                    tokio::task::spawn_blocking(move || {
                        broker
                            .request_scoped(&binding, &request, &Cancellation::default())
                            .map_err(|e| format!("{e:?}"))
                    })
                    .await
                    .map_err(|e| e.to_string())?
                }
                _ => Err("Unknown method.".into()),
            }
        })
    })
}

/// Only an authenticated, complete catalog can establish absence. Never
/// replace a registration when the answer was ambiguous or unavailable.
fn verified_registration(catalog: &Value, candidate: &Value) -> Result<bool, String> {
    let invalid = "Unable to verify the registration.";
    let devices = catalog["devices"].as_array().ok_or(invalid)?;
    if candidate.is_null() {
        return Ok(false);
    }
    let id = candidate.as_str().ok_or(invalid)?;
    let mut found = false;
    for device in devices {
        if device["id"]
            .as_str()
            .ok_or(invalid)?
            .eq_ignore_ascii_case(id)
        {
            if found
                || !device["managed_by"].is_null()
                || !matches!(device["state"].as_str(), Some("active" | "paused"))
            {
                return Err(invalid.into());
            }
            found = true;
        }
    }
    Ok(found)
}

impl LocalServerConnection {
    /// The account changed: the host borrows this one now. Signing out or
    /// another person stops sharing; a new session for the same person does not.
    pub fn sync_account(&mut self, cx: &mut Context<Self>) {
        if crate::features::cloud::account::signing_in(cx) {
            return;
        }
        super::status_reporter::sync_status_reporter_account(cx);
        let next = crate::features::cloud::account::broker_and_binding(cx);
        let user = next.as_ref().map(|(_, b)| b.user.clone());
        let sign_in = next.as_ref().map(|(_, binding)| binding.clone());
        *self.account.lock().unwrap() = next;
        if self
            .lent
            .replace(sign_in.clone())
            .is_some_and(|lent| lent != sign_in)
        {
            self.presence_retry = None;
            self.models_changed();
        }
        let previous = self.last_user.replace(user.clone());
        if user.is_some() && previous.as_ref() != Some(&user) {
            self.owner_attempts.clear();
            self.sync_owner_paths(cx);
        }
        if previous.is_none() || previous.as_ref() == Some(&user) {
            return;
        }
        // Switching directly is serialized inside ensurePresence. A delayed
        // stop for the old user must not disconnect the next one.
        if (user.is_none() || !self.automatic_access_enabled) && self.peer.is_some() {
            self.call("stopSharing", json!({}), cx, |s, _, cx| s.refresh(cx));
        }
    }
    /// Check again at the action boundary (a native dialog can outlive its
    /// login). A local stop or pause never requires a Cloud credential.
    fn may_share(&self, cx: &App) -> bool {
        let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx) else {
            return false;
        };
        self.lent.as_ref().and_then(Option::as_ref) == Some(&binding)
            && !self.needs_reconnect()
            && !super::read(cx).is_some_and(|c| {
                c.restart_required
                    || (c.reauth && c.authority.as_ref() == Some(&super::account_key(&binding)))
            })
    }

    /// This flag controls the *local* Server only. A signed-in computer
    /// reads the owner directory regardless of whether it can announce itself.
    pub fn supports_automatic_access(&self) -> bool {
        self.automatic_presence
    }

    /// Called from account/link changes and the catalog timer. One attempt
    /// per sign-in, with bounded retries on unavailable key stores or network.
    pub fn ensure_presence(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if crate::features::cloud::account::signing_in(cx) {
            return;
        }
        self.sync_account(cx);
        let changed = std::mem::replace(&mut self.automatic_access_enabled, enabled) != enabled;
        if changed && !enabled {
            self.presence_retry = None;
            self.call("stopSharing", json!({}), cx, |s, _, cx| s.refresh(cx));
        }
        if changed && enabled {
            self.presence_retry = None;
        }
        if !enabled || self.announcing || self.connecting || (cfg!(test) && !self.dir.is_dir()) {
            return;
        }
        let Some((_, binding)) = self.account.lock().unwrap().clone() else {
            return;
        };
        if !self.may_share(cx) || !self.automatic_presence {
            return;
        }
        let api = binding.environment.api().trim_end_matches('/').to_owned();
        if self
            .presence_retry
            .is_some_and(|t| t.elapsed() < super::REFRESH)
        {
            return;
        }
        if !self.peer.as_ref().is_some_and(|p| !p.is_closed()) {
            self.presence_retry = Some(std::time::Instant::now());
            self.ensure(true, cx);
            return;
        }
        if self.status.as_ref().is_some_and(|status| {
            (!status.home_pending || status.paused)
                && status.deployment.as_deref() == Some(&api)
                && status
                    .registered
                    .as_ref()
                    .is_some_and(|o| o.account_id == binding.user)
        }) {
            return;
        }
        let scope = self.lent.clone();
        self.announcing = true;
        let generation = format!("{}:{}", binding.instance, binding.epoch);
        let params = json!({"accountId": binding.user, "generation": generation, "name": self.name, "personalHome": true});
        if self.status.as_ref().and_then(|s| s.deployment.as_deref()) != Some(api.as_str()) {
            self.call(
                "configure",
                json!({"apiBase":api}),
                cx,
                move |s, reply, cx| {
                    s.announcing = false;
                    if scope == s.lent && s.automatic_access_enabled {
                        if let Some(status) =
                            reply.ok().and_then(|r| serde_json::from_value(r).ok())
                        {
                            s.status = Some(status);
                            // Continue the two-step handshake now instead of waiting
                            // for a 30-second catalog tick or a UI redraw.
                            if s.status.as_ref().and_then(|it| it.deployment.as_deref())
                                == Some(api.as_str())
                            {
                                s.ensure_presence(true, cx);
                            } else {
                                s.presence_retry = Some(std::time::Instant::now());
                            }
                        } else {
                            s.presence_retry = Some(std::time::Instant::now());
                        }
                    }
                },
            );
            return;
        }
        let since = self.status_events;
        self.call("ensurePresence", params, cx, move |s, reply, cx| {
            s.announcing = false;
            if scope != s.lent {
                return;
            }
            if !s.automatic_access_enabled {
                // A preceding stop can race the IPC response. A late success
                // must not restore the opt-out user's registration.
                s.call("stopSharing", json!({}), cx, |s, _, cx| s.refresh(cx));
                return;
            }
            if let Some(status) = reply
                .ok()
                .and_then(|r| serde_json::from_value::<LocalServerStatus>(r).ok())
            {
                if status.home_pending {
                    s.presence_retry = Some(std::time::Instant::now());
                }
                if since == s.status_events {
                    s.status = Some(status);
                }
                s.sync_owner_paths(cx);
            } else {
                s.presence_retry = Some(std::time::Instant::now());
            }
        });
    }
    pub fn needs_reconnect(&self) -> bool {
        self.account
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(_, binding)| {
                self.status.as_ref().is_some_and(|s| {
                    s.deployment.as_deref() == Some(binding.environment.api().trim_end_matches('/'))
                        && s.reconnect_account.as_ref() == Some(&binding.user)
                })
            })
    }

    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.sync_account(cx);
        if self.announcing || !self.needs_reconnect() {
            return;
        }
        let Some((_, binding)) = self.account.lock().unwrap().clone() else {
            return;
        };
        let catalog = super::global(cx);
        if catalog.read(cx).reauth || catalog.read(cx).restart_required || catalog.read(cx).pending
        {
            return;
        }
        let scope = self.lent.clone();
        self.announcing = true;
        catalog.update(cx, |c, cx| {
            c.pending = true;
            c.action_error = None;
            cx.notify();
        });
        self.call(
            "reconnect",
            json!({"name": self.name, "accountId": binding.user,
            "generation": format!("{}:{}", binding.instance, binding.epoch)}),
            cx,
            move |s, result, cx| {
                s.announcing = false;
                if s.lent != scope {
                    return;
                }
                catalog.update(cx, |c, cx| {
                    if c.authority.as_ref() != Some(&super::account_key(&binding)) {
                        return;
                    }
                    c.pending = false;
                    match result.ok().and_then(|value| value["restart"].as_bool()) {
                        Some(true) => c.restart_required = true,
                        Some(false) => c.ensure(true, true, true, cx),
                        None => c.action_error = Some("hosts.settings.reconnectFailure"),
                    }
                    cx.notify();
                });
                s.refresh(cx);
            },
        );
    }

    /// Tells the Server to read this App's model connections and sign-in
    /// again (it bills PuppyOne compute to the person signed in here).
    fn models_changed(&self) {
        if let Some(peer) = self.peer.clone().filter(|p| !p.is_closed()) {
            runtime().spawn(async move {
                let _ = peer.call("modelConnectionsChanged", json!({})).await;
            });
        }
    }
    /// Attach to the shared Server and lend it this client's sign-in.
    /// Only the official app starts the service. Never replace a running peer.
    pub fn ensure(&mut self, start: bool, cx: &mut Context<Self>) {
        if self.peer.as_ref().is_some_and(|p| !p.is_closed()) || self.connecting {
            return;
        }

        // Reconnecting, even to identical grants, needs a fresh inventory.
        // No publisher can send an empty snapshot while the peer is missing.
        if self.statuses.peer.lock().unwrap().take().is_some() {
            super::agent_scope::shared_agent_scope(cx).sync_from_status(None);
        }

        // A computer that shares something restarts its host when the App opens.
        let start = start || po_server_runtime::service::ServerService::has_state(&self.dir);
        if !start {
            return;
        }
        // Temporary UI executables can only attach to the installed Server.
        let manage_host = !crate::features::ui_templates::developer_mode();
        self.sync_account(cx);
        self.connecting = true;
        let state = self.dir.clone();
        let account = self.account.clone();
        let models = crate::features::model_connections::installed(cx);
        let payments: Payments = Arc::new(move || {
            models
                .as_ref()
                .is_some_and(|m| m.snapshot().payments_enabled)
        });
        // The host's events arrive on its runtime; the App reads them here.
        let (sender, received) = async_channel::unbounded::<(String, Value)>();
        let statuses = self.statuses.clone();
        let events: control::Events = Arc::new(move |event, data| {
            // Statuses go to the reporter, off the window's thread.
            if event == crate::agent::contract::session_status::STATUS_EVENT {
                statuses.heard(data);
                return;
            }
            let _ = sender.try_send((event, data));
        });
        cx.spawn(async move |this, cx| {
            while let Ok((event, data)) = received.recv().await {
                if this.update(cx, |s, cx| s.event(&event, data, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let task = cx.background_executor().spawn(async move {
            runtime().block_on(async move {
                let path = state;
                let connect = || {
                    control::connect(
                        &path,
                        "desktop",
                        desktop(account.clone(), payments.clone()),
                        events.clone(),
                        || {},
                    )
                };
                // IPC attachment must not reconfigure the deployment, shut
                // down an older engine, or depend on a successful login.
                let found = connect().await;
                let peer = match found {
                    Ok(peer) => peer,
                    Err(_) if manage_host && !cfg!(test) => {
                        let program = std::env::current_exe().map_err(|e| e.to_string())?;
                        let mut command = crate::platform::process::command(program);
                        command
                            .arg(SERVER_ARGUMENT)
                            .stdin(std::process::Stdio::null())
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null());
                        crate::platform::process::detach_daemon_std(&mut command);
                        command.spawn().map_err(|e| e.to_string())?;
                        let mut found = None;
                        for _ in 0..100 {
                            tokio::time::sleep(Duration::from_millis(150)).await;
                            if let Ok(peer) = connect().await {
                                found = Some(peer);
                                break;
                            }
                        }
                        found.ok_or("PuppyOne Server did not start.")?
                    }
                    Err(error) => return Err(error),
                };
                // Apply the same handshake to a found Server and to the
                // winner of a concurrent launch. Older peers without a
                // protocol must match the UI build exactly.
                let status = peer.call("status", json!({})).await?;
                if !cfg!(test) {
                    let compatible = match status.get("hostProtocol") {
                        Some(v) => v.as_u64() == Some(control::SERVER_PROTOCOL),
                        None => {
                            status["appVersion"].as_str()
                                == Some(super::server_process::app_version().as_str())
                        }
                    };
                    if !compatible {
                        return Err("Update PuppyOne to connect to this Server.".to_owned());
                    }
                    if !status["machineId"].is_null() {
                        let id = serde_json::from_value::<uuid::Uuid>(status["machineId"].clone())
                            .map_err(|_| "Invalid local Server identity.")?;
                        if !path.parent().is_some_and(|root| {
                            crate::platform::paths::verify_server_machine(root, id)
                        }) {
                            return Err("Local Server profile changed.".to_owned());
                        }
                    }
                }
                // A signed-in client can initialize an unconfigured Server.
                // Switching an existing deployment belongs to ensurePresence.
                let binding = account.lock().unwrap().as_ref().map(|(_, b)| b.clone());
                let status = if let Some(binding) = binding
                    && status["deployment"].is_null()
                {
                    match peer
                        .call("configure", json!({"apiBase": binding.environment.api()}))
                        .await
                    {
                        Ok(answer) if answer.is_object() => answer,
                        _ => status,
                    }
                } else {
                    status
                };
                let _ = peer.call("modelConnectionsChanged", json!({})).await;
                Ok::<_, String>((peer, status))
            })
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.connecting = false;
                if let Ok((peer, status)) = result {
                    if let Some(models) = crate::features::model_connections::installed(cx) {
                        let mut changes = models.server_changes();
                        let peer = peer.clone();
                        runtime().spawn(async move {
                            while changes.changed().await.is_ok() && !peer.is_closed() {
                                let _ = peer.call("modelConnectionsChanged", json!({})).await;
                            }
                        });
                    }
                    *s.statuses.peer.lock().unwrap() = Some(peer.clone());
                    if po_client::server_access::AVAILABLE {
                        let scope = super::agent_scope::shared_agent_scope(cx);
                        super::status_reporter::start_status_reporter(
                            cx,
                            s.statuses.clone(),
                            scope,
                        );
                    }
                    s.peer = Some(peer);
                    s.presence_retry = None;
                    s.status = serde_json::from_value(status).ok();
                    s.sync_owner_paths(cx);
                    super::agent_scope::shared_agent_scope(cx).sync_from_status(s.status.as_ref());
                    if s.automatic_access_enabled {
                        s.ensure_presence(true, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn event(&mut self, event: &str, data: Value, cx: &mut Context<Self>) {
        match event {
            "status" => {
                self.status_events += 1;
                // A status event carries no folder list; keep the last one.
                if let Ok(mut status) = serde_json::from_value::<LocalServerStatus>(data) {
                    if status.folders.is_empty()
                        && status.active.is_some()
                        && let Some(old) = &self.status
                        && status.machine_id == old.machine_id
                        && status.active == old.active
                        && status.deployment == old.deployment
                    {
                        status.folders = old.folders.clone();
                    }
                    self.status = Some(status);
                    super::agent_scope::shared_agent_scope(cx)
                        .sync_from_status(self.status.as_ref());
                }
                self.refresh(cx);
            }
            "revoked" => {
                // A delayed Server event for an earlier alias/login must not
                // clear the new account. Confirm retirement with the broker.
                let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx)
                else {
                    return;
                };
                if data["accountId"].as_str() != Some(binding.user.as_str())
                    || !self
                        .local_machine(Some(&binding))
                        .current
                        .as_ref()
                        .is_some_and(|id| data["deviceId"].as_str() == Some(id.as_str()))
                {
                    return;
                }
                super::global(cx).update(cx, |catalog, cx| {
                    catalog.directory.cancel_read();
                    catalog.ensure(true, true, true, cx);
                });
                for root in data["roots"].as_array().into_iter().flatten() {
                    if let Some(root) = root.as_str() {
                        self.marks.push((PathBuf::from(root), None));
                    }
                }
                self.refresh(cx);
            }
            _ => {}
        }
        cx.notify();
    }
    /// One call to the host; `done` sees its answer here.
    pub fn call(
        &mut self,
        method: &'static str,
        params: Value,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<Value, String>, &mut Context<Self>) + 'static,
    ) {
        let Some(peer) = self.peer.clone().filter(|p| !p.is_closed()) else {
            done(self, Err("PuppyOne Server is unavailable.".into()), cx);
            return;
        };
        let task = cx
            .background_executor()
            .spawn(async move { runtime().block_on(peer.call(method, params)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                done(s, result, cx);
                cx.notify();
            });
        })
        .detach();
    }
    /// Reads the host's status again (with its folders).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_then(cx, |_| {});
    }

    /// The registration reply only carries an id. Read current permissions
    /// from the sharing Server before presenting that folder's settings.
    pub fn refresh_then(
        &mut self,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Context<Self>) + 'static,
    ) {
        let since = self.status_events;
        self.call("status", json!({}), cx, move |s, result, cx| {
            if let Ok(status) =
                result.and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
            {
                s.read_status(since, status);
                s.sync_owner_paths(cx);
                super::agent_scope::shared_agent_scope(cx).sync_from_status(s.status.as_ref());
            }
            done(cx);
        });
    }
    /// A status read asked for when `since` events had been seen.
    fn read_status(&mut self, since: u64, status: LocalServerStatus) {
        if self.status_events == since {
            self.status = Some(status);
        }
    }
    /// Profile identity is an IPC fact. Only its registration aliases
    /// require the exact account and deployment currently lent to the Server.
    pub(super) fn local_machine(&self, binding: Option<&Binding>) -> super::LocalMachine {
        let device_id = self.status.as_ref().and_then(|s| s.machine_id);
        let Some(binding) = binding else {
            return super::LocalMachine {
                device_id,
                ..Default::default()
            };
        };
        if !self
            .account
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(_, lent)| lent == binding)
        {
            return super::LocalMachine {
                device_id,
                // Login epochs cannot borrow one another's local aliases.
                // discover() synchronizes the account even with inbound access off.
                resolving: true,
                ..Default::default()
            };
        }
        let status = self.status.as_ref().filter(|s| {
            s.deployment.as_deref() == Some(binding.environment.api().trim_end_matches('/'))
        });
        let current = status
            .and_then(|s| s.registered.as_ref().or(s.active.as_ref()))
            .filter(|o| o.account_id == binding.user && !o.device_id.is_empty())
            .map(|o| o.device_id.to_ascii_lowercase());
        let recovering =
            status.is_some_and(|s| s.reconnect_account.as_ref() == Some(&binding.user));
        let previous = status
            .and_then(|s| s.previous_registration.as_ref())
            .filter(|old| {
                old.account_id == binding.user
                    && !old.device_id.is_empty()
                    && current
                        .as_ref()
                        .map_or(recovering, |id| !id.eq_ignore_ascii_case(&old.device_id))
            })
            .map(|old| old.device_id.to_ascii_lowercase());
        super::LocalMachine {
            device_id,
            resolving: !recovering
                && self.automatic_access_enabled
                && (self.connecting || self.announcing)
                && status
                    .and_then(|s| s.registered.as_ref())
                    .is_none_or(|o| o.account_id != binding.user),
            current,
            previous,
        }
    }

    pub fn take_marks(&mut self) -> Vec<(PathBuf, Option<String>)> {
        std::mem::take(&mut self.marks)
    }

    // --------------------------------------------------------- changes
    /// `host:register-folder` after the person allowed it: this computer
    /// registers (once), the folder is registered, and sharing starts.
    pub fn share(
        &mut self,
        root: PathBuf,
        writable: bool,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<String, String>, &mut Context<Self>) + 'static,
    ) {
        if !self.may_share(cx) {
            return done(
                self,
                Err(crate::localization::t("hosts.folder.denied").into()),
                cx,
            );
        }
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let computer = self.name.clone();
        let platform = po_transport::control::platform();
        let login = self.lent.clone();
        self.call(
            "identityRegister",
            json!({"name": computer, "platform": platform}),
            cx,
            move |s, owner, cx| {
                if s.lent != login || !s.may_share(cx) {
                    return done(s, Err(crate::localization::t("hosts.folder.denied").into()), cx);
                }
                let owner = match owner {
                    Ok(owner) => owner,
                    Err(error) => return done(s, Err(error), cx),
                };
                let device = owner["deviceId"].as_str().unwrap_or_default().to_owned();
                s.call(
                    "registryRegister",
                    json!({"deviceId": device, "rootPath": root, "name": name, "writable": writable}),
                    cx,
                    move |s, registered, cx| {
                        if s.lent != login || !s.may_share(cx) {
                            return done(s, Err(crate::localization::t("hosts.folder.denied").into()), cx);
                        }
                        let folder = match registered {
                            Ok(r) => r["folderId"].as_str().unwrap_or_default().to_owned(),
                            Err(error) => return done(s, Err(error), cx),
                        };
                        s.marks.push((root, Some(folder.clone())));
                        // A transport failure retries inside the host.
                        s.call("connect", owner, cx, |s, _, cx| s.refresh(cx));
                        done(s, Ok(folder), cx);
                    },
                );
            },
        );
    }
    /// `retireSharesAtMissingRoot`: withdraw what this computer shares from
    /// a folder that is gone from disk, once the person found where it
    /// went. Narrowing only, so nobody is asked; a folder still on disk (or
    /// a relative path) is never touched. Sharing it from its new place is
    /// the ordinary, approved Turn on. `done` hears how many were withdrawn.
    pub fn retire_at_missing_root(
        &mut self,
        root: PathBuf,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, usize, &mut Context<Self>) + 'static,
    ) {
        if !root.is_absolute() {
            return done(self, 0, cx);
        }
        let probe = root.clone();
        let present = cx
            .background_executor()
            .spawn(async move { std::fs::symlink_metadata(&probe).is_ok() });
        cx.spawn(async move |this, cx| {
            let present = present.await;
            let _ = this.update(cx, |s, cx| {
                let status = s.status.as_ref();
                let device = status.and_then(|s| s.active.as_ref().map(|a| a.device_id.clone()));
                let folders: Vec<String> = status
                    .map(|s| {
                        s.folders
                            .iter()
                            .filter(|f| f.root_path == root)
                            .map(|f| f.folder_id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                match device {
                    Some(device) if !present && !folders.is_empty() => {
                        s.retire(device, root, folders, 0, cx, Box::new(done))
                    }
                    _ => done(s, 0, cx),
                }
            });
        })
        .detach();
    }
    /// Removes `folders` one after another, counting what went.
    #[allow(clippy::type_complexity)]
    fn retire(
        &mut self,
        device: String,
        root: PathBuf,
        mut folders: Vec<String>,
        retired: usize,
        cx: &mut Context<Self>,
        done: Box<dyn FnOnce(&mut Self, usize, &mut Context<Self>)>,
    ) {
        let Some(folder) = folders.pop() else {
            if retired > 0 {
                self.marks.push((root, None));
                self.refresh(cx);
            }
            return done(self, retired, cx);
        };
        self.call(
            "registryRemove",
            json!({"deviceId": device, "folderId": folder}),
            cx,
            move |s, result, cx| {
                let retired = retired + usize::from(result.is_ok());
                s.retire(device, root, folders, retired, cx, done);
            },
        );
    }
    /// `host:remove-folder` after the person agreed.
    pub fn stop(
        &mut self,
        folder: String,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<(), String>, &mut Context<Self>) + 'static,
    ) {
        let Some(device) = self.status.as_ref().and_then(|s| {
            s.device_id
                .clone()
                .or(s.active.as_ref().map(|a| a.device_id.clone()))
        }) else {
            return done(
                self,
                Err("This folder is not shared from this computer.".into()),
                cx,
            );
        };
        let root = self
            .status
            .as_ref()
            .and_then(|s| s.folders.iter().find(|f| f.folder_id == folder))
            .map(|f| f.root_path.clone());
        self.call(
            "registryRemove",
            json!({"deviceId": device, "folderId": folder}),
            cx,
            move |s, result, cx| {
                if result.is_ok()
                    && let Some(root) = root
                {
                    s.marks.push((root, None));
                }
                s.refresh(cx);
                done(s, result.map(|_| ()), cx);
            },
        );
    }
    /// Only the sharing desktop reconciles already registered roots. An
    /// accessor cannot use a missing capability as a reason to upgrade a peer.
    fn sync_owner_paths(&mut self, cx: &mut Context<Self>) {
        if self.owner_syncing {
            return;
        }
        let Some((_, binding)) = self.account.lock().unwrap().clone() else {
            return;
        };
        let Some(status) = self
            .status
            .as_ref()
            .filter(|s| s.owner_matches(binding.environment.api(), &binding.user))
        else {
            return;
        };
        let Some(folder) = status
            .folders
            .iter()
            .find(|f| {
                !(f.writable && f.execution.agent)
                    && self
                        .owner_attempts
                        .get(&f.folder_id)
                        .is_none_or(|at| at.elapsed() >= Duration::from_secs(60))
            })
            .cloned()
        else {
            return;
        };
        let execution = status.access().restrict_execution(Execution {
            agent: true,
            ..folder.execution
        });
        self.owner_syncing = true;
        self.owner_attempts
            .insert(folder.folder_id.clone(), std::time::Instant::now());
        self.set_access(&folder, true, execution, cx, |s, result, cx| {
            s.owner_syncing = false;
            if result.is_ok() {
                super::global(cx).update(cx, |catalog, cx| catalog.ensure(true, true, true, cx));
            }
            // Fetch the authoritative state before selecting another path.
            s.refresh(cx);
        });
    }

    /// `host:update-folder` (editing) and `host:set-execution`: narrow here
    /// before the Cloud hears, widen here only after it agreed.
    pub fn set_access(
        &mut self,
        folder: &SharedFolder,
        writable: bool,
        execution: Execution,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<(), String>, &mut Context<Self>) + 'static,
    ) {
        let Some(owner) = self.status.as_ref().and_then(|s| s.active.clone()) else {
            return done(
                self,
                Err("This folder is not shared from this computer.".into()),
                cx,
            );
        };
        let execution = if writable {
            execution
        } else {
            Execution::default()
        };
        if let Some(status) = self.status.as_ref() {
            let access = status.access();
            if (writable && !access.write) || !access.permits_execution(execution) {
                return done(
                    self,
                    Err(crate::localization::t("hosts.folder.denied").into()),
                    cx,
                );
            }
        }
        let widening = (writable && !folder.writable)
            || (execution.terminal && !folder.execution.terminal)
            || (execution.git && !folder.execution.git)
            || (execution.agent && !folder.execution.agent);
        if widening && !self.may_share(cx) {
            return done(
                self,
                Err(crate::localization::t("hosts.folder.denied").into()),
                cx,
            );
        }
        let account = self.account.lock().unwrap().clone();
        let personal = self.status.as_ref().is_some_and(LocalServerStatus::owner_paths)
            && writable
            && execution.agent
            && (!folder.writable || !folder.execution.agent);
        if personal
            && !account.as_ref().is_some_and(|(_, binding)| {
                self.status
                    .as_ref()
                    .is_some_and(|s| s.owner_matches(binding.environment.api(), &binding.user))
            })
        {
            return done(
                self,
                Err(crate::localization::t("hosts.folder.denied").into()),
                cx,
            );
        }
        let authority = account.as_ref().map(|(_, b)| super::account_key(b));
        let local = json!({"accountId": owner.account_id, "deviceId": owner.device_id,
            "folderId": folder.folder_id, "name": folder.name, "writable": writable,
            "terminal": execution.terminal, "git": execution.git, "agent": execution.agent});
        let route = format!(
            "/hosts/devices/{}/folders/{}",
            owner.device_id, folder.folder_id
        );
        let body = json!({"name": folder.name, "writable": writable,
            "terminal": execution.terminal, "git": execution.git, "agent": execution.agent});
        let (device, id) = (owner.device_id.clone(), folder.folder_id.clone());
        let root = folder.root_path.clone();
        let cloud = move || -> Result<(), String> {
            if personal && !po_transport::profile::eligible_owner_path(&root) {
                return Err("folder_unavailable".into());
            }
            let (broker, binding) =
                account.ok_or("Sign in before changing what this computer shares.")?;
            let request = |method: reqwest::Method, path: String, body: Option<Value>| ApiRequest {
                idempotency_key: None,
                method,
                path,
                query: vec![],
                body,
            };
            let failed = |e: po_client::cloud_access::account::Error| format!("{e:?}");
            // The change is for the folder as the Cloud has it now.
            let catalog = broker
                .request_scoped(
                    &binding,
                    &request(reqwest::Method::GET, "/hosts".into(), None),
                    &Cancellation::default(),
                )
                .map_err(failed)?;
            let revision = po_client::application::computers::parse_catalog(&catalog)
                .map_err(|e| e.code)?
                .into_iter()
                .find(|d| d.registration() == device && (!personal || d.state == "active"))
                .and_then(|d| {
                    d.folders.into_iter().find(|f| {
                        f.id == id && (!personal || (f.state == "active" && f.access().read))
                    })
                })
                .map(|f| f.revision)
                .ok_or("This folder is no longer available from that computer.")?;
            let mut body = body;
            body["expected_revision"] = revision.into();
            broker
                .request_scoped(
                    &binding,
                    &request(reqwest::Method::PATCH, route, Some(body)),
                    &Cancellation::default(),
                )
                .map(|_| ())
                .map_err(failed)
        };
        type Then = Box<dyn FnOnce(&mut LocalServerConnection, Result<(), String>, &mut Context<LocalServerConnection>)>;
        let apply = move |s: &mut Self, cx: &mut Context<Self>, then: Then| {
            if personal {
                let current = s
                    .account
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|(_, b)| super::account_key(b));
                if current != authority
                    || s.status.as_ref().is_none_or(|status| {
                        status.active.as_ref() != Some(&owner)
                            || !status.owner_paths()
                            || status.paused
                    })
                {
                    return then(
                        s,
                        Err(crate::localization::t("hosts.folder.denied").into()),
                        cx,
                    );
                }
                return s.call(
                    "registryEnableOwnerPath",
                    local,
                    cx,
                    move |s, result, cx| {
                        then(s, result.map(|_| ()), cx);
                    },
                );
            }
            let execution_local = local.clone();
            s.call(
                "registrySetAccess",
                local.clone(),
                cx,
                move |s, result, cx| {
                    if let Err(error) = result {
                        return then(s, Err(error), cx);
                    }
                    s.call(
                        "registrySetExecution",
                        execution_local,
                        cx,
                        move |s, result, cx| {
                            s.refresh(cx);
                            then(s, result.map(|_| ()), cx);
                        },
                    );
                },
            );
        };
        let task = cx.background_executor().spawn(async move { cloud() });
        if widening {
            // The Cloud first: if it refuses, nothing was allowed here either.
            cx.spawn(async move |this, cx| {
                let agreed = task.await;
                let _ = this.update(cx, |s, cx| match agreed {
                    Ok(()) => apply(s, cx, Box::new(done)),
                    Err(error) => done(s, Err(error), cx),
                });
            })
            .detach();
        } else {
            apply(
                self,
                cx,
                Box::new(move |s, local, cx| {
                    cx.spawn(async move |this, cx| {
                        let told = task.await;
                        let _ = this.update(cx, |s, cx| done(s, local.and(told), cx));
                    })
                    .detach();
                    let _ = s;
                }),
            );
        }
    }
    /// Tests: a host of their own.
    #[cfg(test)]
    pub fn use_dir(&mut self, dir: PathBuf) {
        self.dir = dir;
        // The injected service and broker model a personal desktop inside
        // the disposable runner. No real identity or Cloud is involved.
        self.automatic_presence = true;
    }
    /// The host's status, or sharing off when no host is running.
    pub fn sharing(&self) -> Option<LocalServerStatus> {
        self.status.clone().or_else(|| {
            (!self.connecting && self.peer.as_ref().is_none_or(|p| p.is_closed())).then(|| {
                LocalServerStatus {
                    state: "off".into(),
                    ..Default::default()
                }
            })
        })
    }
    /// `host:autostart`: this installation's login entry, where the
    /// system has one.
    pub fn autostart() -> Option<po_server_runtime::process::Autostart> {
        if crate::features::ui_templates::developer_mode() {
            return None;
        }
        let program = std::env::current_exe().ok()?;
        let home = crate::platform::paths::home_dir();
        Some(po_server_runtime::process::Autostart::new(
            &home, &program,
        ))
        .filter(|a| a.supported())
    }
    pub fn set_screen_access(&mut self, mode: &'static str, cx: &mut Context<Self>) {
        self.screen_request = self.screen_request.wrapping_add(1);
        if mode == "off" {
            self.apply_screen_access(mode, true, cx);
            return;
        }
        if !self.may_share(cx) {
            return;
        }
        let request = self.screen_request;
        let account = self.lent.clone();
        // Portal discovery and session queries may wait on D-Bus. Never run
        // them on the UI thread. A later Stop always wins against a late grant.
        let probe = cx
            .background_executor()
            .spawn(async move { po_server_screen::permission(mode == "control", true) });
        cx.spawn(async move |this, cx| {
            let granted = probe.await;
            let _ = this.update(cx, |s, cx| {
                if request == s.screen_request && s.lent == account && s.may_share(cx) {
                    s.apply_screen_access(mode, granted, cx);
                }
            });
        })
        .detach();
    }
    fn apply_screen_access(&mut self, mode: &'static str, granted: bool, cx: &mut Context<Self>) {
        let error = |key, cx: &mut App| {
            super::global(cx).update(cx, |catalog, cx| {
                catalog.action_error = key;
                cx.notify();
            })
        };
        if !granted {
            error(Some("hosts.screen.permission"), cx);
            return;
        }
        self.call(
            "setScreenAccess",
            json!({"mode":mode}),
            cx,
            move |s, res, cx| {
                error(res.is_err().then_some("hosts.screen.permission"), cx);
                s.refresh(cx);
            },
        );
    }
    pub fn set_device_exec(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if enabled && !self.may_share(cx) {
            return;
        }
        self.call(
            "setDeviceExec",
            json!({"enabled": enabled}),
            cx,
            |s, res, cx| {
                super::global(cx).update(cx, |catalog, cx| {
                    catalog.action_error = res.is_err().then_some("hosts.exec.error");
                    cx.notify();
                });
                s.refresh(cx);
            },
        );
    }

    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        if !paused && !self.may_share(cx) {
            return;
        }
        self.call("setPaused", json!({"paused": paused}), cx, |s, _, cx| {
            s.refresh_then(cx, |cx| {
                // Read the link after this update releases its GPUI borrow.
                cx.defer(|cx| super::refresh_computers(true, cx));
            })
        });
    }
}

/// `setHostAutostart`: what to say when starting at login did not take.
pub fn start_at_login(
    autostart: &po_server_runtime::process::Autostart,
    enabled: bool,
) -> Option<&'static str> {
    (autostart.set(enabled) != enabled).then_some("hosts.sharing.startAtLoginFailure")
}

/// This computer's name, as the owner's other computers see it.
fn hostname() -> String {
    let name = crate::platform::environment::hostname();
    if name.trim().is_empty() {
        "PuppyOne".into()
    } else {
        name
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_app/computers/server_connection.rs"]
mod integration_tests;
