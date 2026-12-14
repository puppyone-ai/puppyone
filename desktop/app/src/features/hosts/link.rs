//! The App's half of sharing this computer's folders (`host-ipc.mjs`):
//! PuppyOne Host runs on its own and serves them; the App finds it (and
//! starts it when the person shares something), lends it the signed-in
//! person for the few Cloud calls that need one, asks the person before
//! anything is widened, and shows its status. Changing what a folder
//! allows is done here, on this computer, never from another.
use crate::cloud::auth::{
    Broker, Cancellation,
    model::{ApiRequest, Binding},
};
use crate::workspace::hosts::{
    control::{self, Handler, Peer},
    process::{HOST_ARGUMENT, state_dir},
    registry::Execution,
    remote::runtime,
};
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
    #[serde(default)]
    pub execution: Execution,
}
/// `HostSharingStatus`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostStatus {
    #[serde(default)]
    pub state: String,
    pub device_id: Option<String>,
    #[serde(default)]
    pub paused: bool,
    pub active: Option<crate::workspace::hosts::identity::Owner>,
    pub sandbox: Option<String>,
    #[serde(default)]
    pub supported: Option<crate::workspace::hosts::access::FolderAccess>,
    #[serde(default)]
    pub folders: Vec<SharedFolder>,
    /// Terminals and Agents other computers run here now.
    #[serde(default)]
    pub running: Vec<Value>,
}

impl HostStatus {
    /// Older Hosts only reported the sandbox. Unknown sandbox names must
    /// never enable guest programs.
    pub fn access(&self) -> crate::workspace::hosts::access::FolderAccess {
        self.supported.unwrap_or_else(|| {
            let sandbox = matches!(self.sandbox.as_deref(), Some("seatbelt" | "bubblewrap"));
            crate::workspace::hosts::access::FolderAccess::personal(true, sandbox)
        })
    }
}

type Account = Arc<Mutex<Option<(Arc<Broker>, Binding)>>>;

/// The Host engine's session statuses as its control channel tells them,
/// for the status reporter.
#[derive(Default)]
pub struct HostStatuses {
    peer: Mutex<Option<Peer>>,
    subscribers: Mutex<
        Vec<tokio::sync::mpsc::UnboundedSender<crate::agent::contract::session_status::SessionStatusObservation>>,
    >,
}
impl HostStatuses {
    fn heard(&self, data: Value) {
        if let Ok(observation) = serde_json::from_value(data) {
            self.subscribers
                .lock()
                .unwrap()
                .retain(|subscriber| subscriber.send(Clone::clone(&observation)).is_ok());
        }
    }
}
impl super::status_reporter::StatusSource for HostStatuses {
    fn subscribe(
        &self,
    ) -> tokio::sync::mpsc::UnboundedReceiver<crate::agent::contract::session_status::SessionStatusObservation> {
        let (sender, received) = tokio::sync::mpsc::unbounded_channel();
        self.subscribers.lock().unwrap().push(sender);
        received
    }
    fn snapshot(
        &self,
    ) -> futures_util::future::BoxFuture<'static, Vec<crate::agent::contract::session_status::SessionStatusObservation>>
    {
        let peer = self.peer.lock().unwrap().clone();
        Box::pin(async move {
            let Some(peer) = peer else {
                return Vec::new();
            };
            peer.call("sessionStatuses", json!({}))
                .await
                .ok()
                .and_then(|statuses| serde_json::from_value(statuses).ok())
                .unwrap_or_default()
        })
    }
}
/// Whether the person lets PuppyOne compute bill them (`experimental.payments`).
type Payments = Arc<dyn Fn() -> bool + Send + Sync>;

pub struct HostLink {
    peer: Option<Peer>,
    connecting: bool,
    /// The account the host may borrow, as the App last saw it.
    account: Account,
    pub status: Option<HostStatus>,
    /// Status events seen; a read answered after a newer event never
    /// overwrites it.
    status_events: u64,
    /// Shares and stops the host reported, by root (`markWorkspaceShared`).
    pub marks: Vec<(PathBuf, Option<String>)>,
    /// The person last signed in here, once known.
    last_user: Option<Option<String>>,
    /// The sign-in the Host last heard of (`api`, user, epoch): another one
    /// changes whom its PuppyOne compute bills.
    lent: Option<Option<(String, String, u64)>>,
    /// The host's state, beside the App's.
    dir: PathBuf,
    /// Its engine's session statuses, for the status reporter.
    statuses: Arc<HostStatuses>,
}

struct Service(Entity<HostLink>);
impl Global for Service {}
pub fn global(cx: &mut App) -> Entity<HostLink> {
    if let Some(service) = cx.try_global::<Service>() {
        return service.0.clone();
    }
    let link = cx.new(|_| HostLink {
        peer: None,
        connecting: false,
        account: Arc::default(),
        status: None,
        status_events: 0,
        marks: Vec::new(),
        last_user: None,
        lent: None,
        statuses: Arc::default(),
        // Tests bring a host of their own, never this user's.
        dir: if cfg!(test) {
            std::env::temp_dir().join(format!("puppyone-no-host-{}", std::process::id()))
        } else {
            state_dir(&crate::platform::data_dir())
        },
    });
    cx.set_global(Service(link.clone()));
    link
}
pub fn read(cx: &App) -> Option<&HostLink> {
    cx.try_global::<Service>().map(|s| s.0.read(cx))
}

/// Whether the Host's engine for the state in `dir` is this App's build.
async fn engine_current(dir: &std::path::Path) -> bool {
    let Some(data_dir) = dir.parent().map(std::path::Path::to_path_buf) else {
        return false;
    };
    crate::workspace::hosts::agent_session::probe_local_socket_version(&data_dir)
        .await
        .is_ok_and(|welcome| {
            super::host_engine::same_build(
                &welcome.host_version,
                &super::host_engine::app_version(),
            )
        })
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
                "api" => {
                    let route = params["route"].as_str().unwrap_or_default().to_owned();
                    let method = params["init"]["method"]
                        .as_str()
                        .unwrap_or("GET")
                        .to_owned();
                    if !crate::workspace::hosts::service::is_host_route(&route) {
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

impl HostLink {
    /// The account changed: the host borrows this one now. Signing out or
    /// another person stops sharing; a new session for the same person does not.
    pub fn sync_account(&mut self, cx: &mut Context<Self>) {
        super::status_reporter::sync_status_reporter_account(cx);
        let next = crate::features::cloud::account::broker_and_binding(cx);
        let user = next.as_ref().map(|(_, b)| b.user.clone());
        let sign_in = next
            .as_ref()
            .map(|(_, b)| (b.environment.api().to_owned(), b.user.clone(), b.epoch));
        *self.account.lock().unwrap() = next;
        if self.lent.replace(sign_in.clone()).is_some_and(|lent| lent != sign_in) {
            self.models_changed();
        }
        let previous = self.last_user.replace(user.clone());
        if previous.is_none() || previous.as_ref() == Some(&user) {
            return;
        }
        let sharing_for = self
            .status
            .as_ref()
            .and_then(|s| s.active.as_ref())
            .map(|a| a.account_id.clone());
        if sharing_for.is_some() && sharing_for != user {
            self.call("stopSharing", json!({}), cx, |s, _, cx| s.refresh(cx));
        }
    }
    /// Tells the Host to read this App's model connections and sign-in
    /// again (it bills PuppyOne compute to the person signed in here).
    fn models_changed(&self) {
        if let Some(peer) = self.peer.clone().filter(|p| !p.is_closed()) {
            runtime().spawn(async move {
                let _ = peer.call("modelConnectionsChanged", json!({})).await;
            });
        }
    }
    /// Finds this computer's Host (starting it when `start`, and replacing
    /// one of another build), lends it the signed-in person, tells it its
    /// Cloud, and from then on when the App's model connections change.
    pub fn ensure(&mut self, start: bool, cx: &mut Context<Self>) {
        if self.peer.as_ref().is_some_and(|p| !p.is_closed()) || self.connecting {
            return;
        }
        let api = crate::features::cloud::account::environment(cx).map(|e| e.api().to_owned());
        // A computer that shares something restarts its host when the App opens.
        let start = start || crate::workspace::hosts::service::HostService::has_state(&self.dir);
        if !start {
            return;
        }
        self.sync_account(cx);
        self.connecting = true;
        let state = self.dir.clone();
        let account = self.account.clone();
        let models = crate::features::model_connections::installed(cx);
        let payments: Payments =
            Arc::new(move || models.as_ref().is_some_and(|m| m.snapshot().payments_enabled));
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
                let found = match connect().await {
                    // Another build's Host (an App update): it leaves, this one starts.
                    Ok(peer) if start && !cfg!(test) && !engine_current(&path).await => {
                        let _ = peer.call("shutdown", json!({})).await;
                        for _ in 0..150 {
                            tokio::time::sleep(Duration::from_millis(150)).await;
                            if connect().await.is_err() {
                                break;
                            }
                        }
                        Err("replaced".to_owned())
                    }
                    found => found,
                };
                let peer = match found {
                    Ok(peer) => peer,
                    Err(_) if start && !cfg!(test) => {
                        let program = std::env::current_exe().map_err(|e| e.to_string())?;
                        let mut command = crate::platform::process::command(program);
                        command
                            .arg(HOST_ARGUMENT)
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
                        found.ok_or("PuppyOne Host did not start.")?
                    }
                    Err(error) => return Err(error),
                };
                if let Some(api) = api {
                    peer.call("configure", json!({"apiBase": api})).await?;
                }
                // It reads whom it bills now that the person is lent.
                let _ = peer.call("modelConnectionsChanged", json!({})).await;
                let status = peer.call("status", json!({})).await?;
                Ok::<_, String>((peer, status))
            })
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.connecting = false;
                if let Ok((peer, status)) = result {
                    if let Some(models) = crate::features::model_connections::installed(cx) {
                        let mut changes = models.host_changes();
                        let peer = peer.clone();
                        runtime().spawn(async move {
                            while changes.changed().await.is_ok() && !peer.is_closed() {
                                let _ = peer.call("modelConnectionsChanged", json!({})).await;
                            }
                        });
                    }
                    *s.statuses.peer.lock().unwrap() = Some(peer.clone());
                    if crate::workspace::hosts::AVAILABLE {
                        let scope = super::agent_scope::shared_agent_scope(cx);
                        super::status_reporter::start_status_reporter(cx, s.statuses.clone(), scope);
                    }
                    s.peer = Some(peer);
                    s.status = serde_json::from_value(status).ok();
                    super::agent_scope::shared_agent_scope(cx)
                        .sync_from_status(s.status.as_ref());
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
                let folders = self.status.as_ref().map(|s| s.folders.clone());
                if let Ok(mut status) = serde_json::from_value::<HostStatus>(data) {
                    if status.folders.is_empty()
                        && let Some(folders) = folders
                    {
                        status.folders = folders;
                    }
                    self.status = Some(status);
                    super::agent_scope::shared_agent_scope(cx)
                        .sync_from_status(self.status.as_ref());
                }
                self.refresh(cx);
            }
            "revoked" => {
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
            done(self, Err("PuppyOne Host is unavailable.".into()), cx);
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
        let since = self.status_events;
        self.call("status", json!({}), cx, move |s, result, cx| {
            if let Ok(status) =
                result.and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
            {
                s.read_status(since, status);
                super::agent_scope::shared_agent_scope(cx).sync_from_status(s.status.as_ref());
            }
        });
    }
    /// A status read asked for when `since` events had been seen.
    fn read_status(&mut self, since: u64, status: HostStatus) {
        if self.status_events == since {
            self.status = Some(status);
        }
    }
    /// This computer's id once it shares, for the signed-in account.
    pub fn device_for(&self, account: &str) -> Option<String> {
        let status = self.status.as_ref()?;
        (status.active.as_ref()?.account_id == account)
            .then(|| status.device_id.clone())
            .flatten()
            .or_else(|| status.active.as_ref().map(|a| a.device_id.clone()))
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
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let computer = hostname();
        let platform = crate::workspace::hosts::service::platform();
        self.call(
            "identityRegister",
            json!({"name": computer, "platform": platform}),
            cx,
            move |s, owner, cx| {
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
        let account = self.account.lock().unwrap().clone();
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
        let cloud = move || -> Result<(), String> {
            let (broker, binding) =
                account.ok_or("Sign in before changing what this computer shares.")?;
            let request = |method: reqwest::Method, path: String, body: Option<Value>| ApiRequest {
                idempotency_key: None,
                method,
                path,
                query: vec![],
                body,
            };
            let failed = |e: crate::cloud::auth::Error| format!("{e:?}");
            // The change is for the folder as the Cloud has it now.
            let catalog = broker
                .request_scoped(
                    &binding,
                    &request(reqwest::Method::GET, "/hosts".into(), None),
                    &Cancellation::default(),
                )
                .map_err(failed)?;
            let revision = crate::workspace::hosts::remote::parse_catalog(&catalog)
                .map_err(|e| e.code)?
                .into_iter()
                .find(|d| d.id == device)
                .and_then(|d| d.folders.into_iter().find(|f| f.id == id))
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
        type Then = Box<dyn FnOnce(&mut HostLink, Result<(), String>, &mut Context<HostLink>)>;
        let apply = move |s: &mut Self, cx: &mut Context<Self>, then: Then| {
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
    }
    /// The host's status, or sharing off when no host is running.
    pub fn sharing(&self) -> Option<HostStatus> {
        self.status.clone().or_else(|| {
            (!self.connecting && self.peer.as_ref().is_none_or(|p| p.is_closed())).then(|| {
                HostStatus {
                    state: "off".into(),
                    ..Default::default()
                }
            })
        })
    }
    /// `host:autostart`: this installation's login entry, where the
    /// system has one.
    pub fn autostart() -> Option<crate::workspace::hosts::process::Autostart> {
        let program = std::env::current_exe().ok()?;
        let home = crate::platform::paths::home_dir();
        Some(crate::workspace::hosts::process::Autostart::new(
            &home, &program,
        ))
        .filter(|a| a.supported())
    }
    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        self.call("setPaused", json!({"paused": paused}), cx, |s, _, cx| {
            s.refresh(cx)
        });
    }
}

/// `setHostAutostart`: what to say when starting at login did not take.
pub fn start_at_login(
    autostart: &crate::workspace::hosts::process::Autostart,
    enabled: bool,
) -> Option<&'static str> {
    (autostart.set(enabled) != enabled).then_some("hosts.sharing.startAtLoginFailure")
}

/// This computer's name, as the owner's other computers see it.
fn hostname() -> String {
    crate::platform::environment::hostname()
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn host_status_distinguishes_explicit_support_from_legacy_sandbox_detection() {
        let status = |value| {
            serde_json::from_value::<HostStatus>(value)
                .unwrap()
                .access()
        };
        assert!(!status(json!({})).execution.agent);
        assert!(!status(json!({"sandbox": "unknown"})).execution.terminal);
        assert!(status(json!({"sandbox": "seatbelt"})).execution.git);
        let files = status(json!({"sandbox": "seatbelt", "supported": {"read": true}}));
        assert!(files.read);
        assert!(!files.write);
        assert_eq!(files.execution, Execution::default());
    }

    /// Starting at login says so when the setting cannot be changed.
    #[cfg(target_os = "macos")]
    #[test]
    fn starting_at_login_says_when_it_cannot_be_changed() {
        crate::localization::set_current("en");
        let home = tempfile::tempdir().unwrap();
        let program = std::path::Path::new("/Applications/PuppyOne.app/x");
        let works = crate::workspace::hosts::process::Autostart::new(home.path(), program);
        assert_eq!(start_at_login(&works, true), None);
        assert_eq!(start_at_login(&works, false), None);
        // Where the login entry cannot be written.
        let blocked = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(blocked.path().join("Library")).unwrap();
        std::fs::write(blocked.path().join("Library/LaunchAgents"), "not a folder").unwrap();
        let refused = crate::workspace::hosts::process::Autostart::new(blocked.path(), program);
        let failure = start_at_login(&refused, true).unwrap();
        assert_eq!(
            crate::localization::t(failure),
            "Unable to change this setting."
        );
    }

    /// The Host borrows the person only as far as they allow: it hears
    /// whether PuppyOne compute may bill them, and a model token is asked
    /// for as that person (their credential stays in the App) only while
    /// Payments is on, and only for the person still signed in.
    #[test]
    fn the_host_gets_a_model_token_for_the_signed_in_person_only_as_they_allow() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let (broker, _) =
            crate::cloud::auth::responding_account_fixture(Arc::new(move |request| {
                seen.lock()
                    .unwrap()
                    .push(format!("{} {}", request.method, request.path));
                Ok(json!({"token": "pmt1.person", "expires_at": 4_000_000_000u64}))
            }));
        let binding = broker.signed_in_binding().unwrap();
        let account: Account = Arc::new(Mutex::new(Some((broker, binding.clone()))));
        let payments = Arc::new(AtomicBool::new(false));
        let allowed = payments.clone();
        let handler = desktop(account.clone(), Arc::new(move || allowed.load(SeqCst)));
        let ask = |method: &str, params: Value| runtime().block_on(handler(method.into(), params));
        let user = json!({"user_id": binding.user});

        assert_eq!(ask("session", json!({})).unwrap()["payments"], false);
        assert!(ask("modelToken", user.clone()).is_err());
        assert!(asked.lock().unwrap().is_empty());

        payments.store(true, SeqCst);
        assert_eq!(ask("session", json!({})).unwrap()["payments"], true);
        assert_eq!(ask("modelToken", user.clone()).unwrap()["token"], "pmt1.person");
        assert_eq!(*asked.lock().unwrap(), vec!["POST /ai/model-tokens".to_owned()]);
        // Never for someone else, and never once signed out.
        assert!(ask("modelToken", json!({"user_id": "someone-else"})).is_err());
        *account.lock().unwrap() = None;
        assert!(ask("modelToken", user).is_err());
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    /// A status read answered after a newer status event never takes its
    /// place: "1 folder shared" stays, not "Not sharing" from before.
    #[gpui::test]
    fn a_status_event_newer_than_an_outstanding_read_stands(cx: &mut gpui::TestAppContext) {
        let link = cx.update(global);
        link.update(cx, |l, cx| {
            let since = l.status_events;
            l.event(
                "status",
                json!({"state": "online", "deviceId": "d", "paused": false,
                    "folders": [{"folderId": "notes", "name": "Notes", "writable": false,
                        "rootPath": "/n"}]}),
                cx,
            );
            l.read_status(
                since,
                HostStatus {
                    state: "off".into(),
                    ..Default::default()
                },
            );
            let status = l.status.as_ref().unwrap();
            assert_eq!(status.state, "online");
            assert_eq!(status.folders.len(), 1);
            // A read asked for after it applies.
            let now = l.status_events;
            l.read_status(
                now,
                HostStatus {
                    state: "offline".into(),
                    ..Default::default()
                },
            );
            assert_eq!(l.status.as_ref().unwrap().state, "offline");
        });
    }
}
