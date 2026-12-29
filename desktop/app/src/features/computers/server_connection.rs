//! The App's half of sharing this computer's folders (`host-ipc.mjs`):
//! PuppyOne Server runs on its own and serves them; the App finds it (and
//! starts it on sign-in), lends it the signed-in
//! person for the few Cloud calls that need one, reconciles the owner's
//! personal paths, and shows its status. Changing what a folder
//! allows is done here, on this computer, never from another.
use super::server_process;
use gpui::*;
use po_client::application::computers::registration::{Account, Payments, callbacks, registration};
use po_client::application::computers::sharing::FolderChange;
use po_client::application::computers::presence::{AutomaticAccess, ConnectionProgress, PresenceStep};
use po_client::cloud_access::account::model::Binding;
pub use po_client::server_access::local::{LocalServerStatus, SharedFolder};
use po_client::server_access::{
    access::Execution,
    connections::runtime,
    local::{self, LocalCommand, LocalServer, LocalServerStatuses},
};
use serde_json::Value;
use std::{path::PathBuf, sync::Arc, time::Duration};

mod attached_devices;
pub struct LocalServerConnection {
    attachment_sync: attached_devices::SyncState,
    /// Display metadata shared by the registration request and local settings.
    pub(crate) name: String,
    screen_request: u64,
    peer: Option<LocalServer>,
    connecting: bool,
    announcing: bool,
    automatic: AutomaticAccess,
    /// The account the Server may borrow, as the App last saw it.
    account: Account,
    pub status: Option<LocalServerStatus>,
    /// Direction (true = written here) and time, transient and local only.
    pub(crate) recent_file: Option<(bool, std::time::Instant)>,
    /// Status events seen; a read answered after a newer event never
    /// overwrites it.
    status_events: u64,
    /// Shares and stops the Server reported, by root (`markWorkspaceShared`).
    pub marks: Vec<(PathBuf, Option<String>)>,
    /// The person last signed in here, once known.
    last_user: Option<Option<String>>,
    /// The sign-in the Server last heard of (including broker instance): another one
    /// changes whom its PuppyOne compute bills.
    lent: Option<Option<Binding>>,
    /// Whether this profile participates in automatic account discovery.
    automatic_presence: bool,
    /// The Server's state, beside the App's.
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
        attachment_sync: Default::default(),
        screen_request: 0,
        peer: None,
        connecting: false,
        announcing: false,
        automatic: AutomaticAccess::default(),
        automatic_presence: crate::platform::paths::automatic_server_presence(),
        account: Arc::default(),
        status: None,
        recent_file: None,
        status_events: 0,
        marks: Vec::new(),
        last_user: None,
        lent: None,
        statuses: Arc::default(),
        owner_syncing: false,
        owner_attempts: Default::default(),
        // Tests bring a Server of their own, never this user's.
        dir: if cfg!(test) {
            std::env::temp_dir().join(format!("puppyone-no-host-{}", std::process::id()))
        } else {
            server_process::state_dir(&crate::platform::paths::server_data_dir())
        },
    });
    cx.set_global(Service(link.clone()));
    link
}
pub fn read(cx: &App) -> Option<&LocalServerConnection> {
    cx.try_global::<Service>().map(|s| s.0.read(cx))
}

impl LocalServerConnection {
    /// The account changed: the Server borrows this one now. Signing out or
    /// another person stops sharing; a new session for the same person does not.
    pub fn sync_account(&mut self, cx: &mut Context<Self>) {
        if crate::features::cloud::account::establishing_login(cx) {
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
            self.automatic.retry_now();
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
        if (user.is_none() || !self.automatic.enabled()) && self.peer.is_some() {
            self.call(LocalCommand::StopSharing, cx, |s, _, cx| s.refresh(cx));
        }
    }
    /// Check again at the action boundary (a native dialog can outlive its
    /// login). A local stop or pause never requires a Cloud credential.
    pub(crate) fn may_share(&self, cx: &App) -> bool {
        if !crate::features::flags::personal_computers_available(cx) {
            return false;
        }
        let Some((_, binding)) = crate::features::cloud::account::broker_and_binding(cx) else {
            return false;
        };
        self.lent.as_ref().and_then(Option::as_ref) == Some(&binding)
            && !self.needs_reconnect()
            && !super::read(cx).is_some_and(|c| {
                c.restart_required || (c.reauth && c.authority.as_ref() == Some(&binding))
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
        // Pending credentials delay announcements, never a local opt-out.
        if enabled && crate::features::cloud::account::establishing_login(cx) {
            return;
        }
        self.sync_account(cx);
        if self.automatic.set_enabled(enabled) {
            self.call(LocalCommand::StopSharing, cx, |s, _, cx| s.refresh(cx));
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
        let attached = self.peer.as_ref().is_some_and(|p| !p.is_closed());
        let step = self
            .automatic
            .next_step(&binding, attached, self.status.as_ref());
        match step {
            PresenceStep::Wait => return,
            PresenceStep::Attach => {
                self.automatic.back_off(super::REFRESH);
                self.ensure(true, cx);
                return;
            }
            PresenceStep::Configure(_) | PresenceStep::Register => {}
        }
        let scope = self.lent.clone();
        self.announcing = true;
        cx.notify();
        if let PresenceStep::Configure(api) = step {
            self.call(
                LocalCommand::Configure(api.clone()),
                cx,
                move |s, reply, cx| {
                    s.announcing = false;
                    if scope == s.lent && s.automatic.enabled() {
                        if let Some(status) =
                            reply.ok().and_then(|r| serde_json::from_value(r).ok())
                        {
                            s.status = Some(status);
                            // Continue the two-step handshake now instead of waiting
                            // for a 30-second catalog tick or a UI redraw.
                            if s.status.as_ref().and_then(|it| it.deployment.as_deref())
                                == Some(api.as_str())
                            {
                                s.automatic.retry_now();
                                s.ensure_presence(true, cx);
                            } else {
                                s.automatic.back_off(super::REFRESH);
                            }
                        } else {
                            s.automatic.back_off(super::REFRESH);
                        }
                    }
                },
            );
            return;
        }
        let since = self.status_events;
        self.call(
            LocalCommand::EnsurePresence(registration(&binding, &self.name)),
            cx,
            move |s, reply, cx| {
                s.announcing = false;
                if scope != s.lent {
                    return;
                }
                if !s.automatic.enabled() {
                    // A preceding stop can race the IPC response. A late success
                    // must not restore the opt-out user's registration.
                    s.call(LocalCommand::StopSharing, cx, |s, _, cx| s.refresh(cx));
                    return;
                }
                if let Some(status) = reply
                    .ok()
                    .and_then(|r| serde_json::from_value::<LocalServerStatus>(r).ok())
                {
                    if status.home_pending || (status.state == "off" && !status.paused) {
                        s.automatic.back_off(super::REFRESH);
                    } else {
                        s.automatic.retry_now();
                    }
                    if since == s.status_events {
                        s.status = Some(status);
                    }
                    s.sync_owner_paths(cx);
                } else {
                    s.automatic.back_off(super::REFRESH);
                }
            },
        );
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
        if !crate::features::flags::personal_computers_available(cx) || self.announcing || !self.needs_reconnect() {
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
            LocalCommand::Reconnect(registration(&binding, &self.name)),
            cx,
            move |s, result, cx| {
                s.announcing = false;
                if s.lent != scope {
                    return;
                }
                catalog.update(cx, |c, cx| {
                    if c.authority.as_ref() != Some(&binding) {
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
                let _ = peer.send(LocalCommand::ModelsChanged).await;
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
        if self.statuses.disconnect() {
            super::agent_scope::shared_agent_scope(cx).sync_from_status(None);
        }

        // A computer that shares something restarts its Server when the App opens.
        let start = start || server_process::has_state(&self.dir);
        if !start {
            return;
        }
        // Temporary UI executables can only attach to the installed Server.
        let manage_server = !crate::features::ui_templates::developer_mode();
        self.sync_account(cx);
        self.connecting = true;
        cx.notify();
        let state = self.dir.clone();
        let account = self.account.clone();
        let models = crate::features::model_connections::installed(cx);
        let payments: Payments = Arc::new(move || {
            models
                .as_ref()
                .is_some_and(|m| m.snapshot().payments_enabled)
        });
        // The Server's events arrive on its runtime; the App reads them here.
        let (sender, received) = async_channel::unbounded::<(String, Value)>();
        let events = self.statuses.events(Arc::new(move |event, data| {
            let _ = sender.try_send((event, data));
        }));
        cx.spawn(async move |this, cx| {
            while let Ok((event, data)) = received.recv().await {
                if this.update(cx, |s, cx| s.event(&event, data, cx)).is_err() {
                    return;
                }
            }
            // The peer reader drops its event sink on disconnect. Invalidate
            // stale indicators even with no window polling the connection.
            let _ = this.update(cx, |link, cx| {
                if link.peer.as_ref().is_some_and(LocalServer::is_closed) {
                    link.recent_file = None;
                    cx.notify();
                }
            });
        })
        .detach();
        let task = cx.background_executor().spawn(async move {
            runtime().block_on(async move {
                let path = state;
                let connect = || {
                    LocalServer::connect(
                        &path,
                        callbacks(account.clone(), payments.clone()),
                        events.clone(),
                    )
                };
                // IPC attachment must not reconfigure the deployment, shut
                // down an older engine, or depend on a successful login.
                let found = connect().await;
                let peer = match found {
                    Ok(peer) => peer,
                    Err(_) if manage_server && !cfg!(test) => {
                        server_process::launch_background()?;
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
                let status = peer.send(LocalCommand::Status).await?;
                if !cfg!(test) {
                    local::verify_status(&status, &server_process::app_version(), |id| {
                        path.parent().is_some_and(|root| {
                            crate::platform::paths::verify_server_machine(root, id)
                        })
                    })?;
                }
                // A signed-in client can initialize an unconfigured Server.
                // Switching an existing deployment belongs to ensurePresence.
                let binding = account.lock().unwrap().as_ref().map(|(_, b)| b.clone());
                let status = if let Some(binding) = binding
                    && status["deployment"].is_null()
                {
                    match peer
                        .send(LocalCommand::Configure(
                            binding.environment.api().to_owned(),
                        ))
                        .await
                    {
                        Ok(answer) if answer.is_object() => answer,
                        _ => status,
                    }
                } else {
                    status
                };
                let _ = peer.send(LocalCommand::ModelsChanged).await;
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
                                let _ = peer.send(LocalCommand::ModelsChanged).await;
                            }
                        });
                    }
                    s.statuses.attach(peer.clone());
                    if po_client::server_access::AVAILABLE {
                        let scope = super::agent_scope::shared_agent_scope(cx);
                        super::status_reporter::start_status_reporter(
                            cx,
                            s.statuses.clone(),
                            scope,
                        );
                    }
                    s.peer = Some(peer);
                    s.automatic.retry_now();
                    s.status = serde_json::from_value(status).ok();
                    s.sync_owner_paths(cx);
                    super::agent_scope::shared_agent_scope(cx).sync_from_status(s.status.as_ref());
                    if s.automatic.enabled() {
                        s.ensure_presence(true, cx);
                    }
                } else {
                    s.automatic.back_off(super::REFRESH);
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn event(&mut self, event: &str, data: Value, cx: &mut Context<Self>) {
        match event {
            "remoteFileActivity" => {
                if let Some(write) = data.as_bool() {
                    let at = std::time::Instant::now();
                    self.recent_file = Some((write, at));
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(3)).await;
                        let _ = this.update(cx, |link, cx| {
                            if link.recent_file == Some((write, at)) {
                                link.recent_file = None;
                                cx.notify();
                            }
                        });
                    }).detach();
                }
            }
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
    /// Deliver a typed local command and report the result on this entity.
    fn call(
        &mut self,
        command: LocalCommand,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<Value, String>, &mut Context<Self>) + 'static,
    ) {
        let Some(peer) = self.peer.clone().filter(|p| !p.is_closed()) else {
            done(self, Err("PuppyOne Server is unavailable.".into()), cx);
            return;
        };
        let task = cx
            .background_executor()
            .spawn(async move { runtime().block_on(peer.send(command)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                done(s, result, cx);
                cx.notify();
            });
        })
        .detach();
    }
    /// Reads the Server's status again (with its folders).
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
        self.call(LocalCommand::Status, cx, move |s, result, cx| {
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
                && self.automatic.enabled()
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
        let login = self.lent.clone();
        self.call(
            LocalCommand::RegisterIdentity(computer),
            cx,
            move |s, owner, cx| {
                if s.lent != login || !s.may_share(cx) {
                    return done(
                        s,
                        Err(crate::localization::t("hosts.folder.denied").into()),
                        cx,
                    );
                }
                let owner = match owner {
                    Ok(owner) => owner,
                    Err(error) => return done(s, Err(error), cx),
                };
                let Ok(owner) =
                    serde_json::from_value::<po_client::server_access::identity::Owner>(owner)
                else {
                    return done(s, Err("Invalid local Server identity.".into()), cx);
                };
                s.call(
                    LocalCommand::RegisterFolder {
                        device_id: owner.device_id.clone(),
                        root: root.clone(),
                        name,
                        writable,
                    },
                    cx,
                    move |s, registered, cx| {
                        if s.lent != login || !s.may_share(cx) {
                            return done(
                                s,
                                Err(crate::localization::t("hosts.folder.denied").into()),
                                cx,
                            );
                        }
                        let folder = match registered {
                            Ok(r) => r["folderId"].as_str().unwrap_or_default().to_owned(),
                            Err(error) => return done(s, Err(error), cx),
                        };
                        s.marks.push((root, Some(folder.clone())));
                        // A transport failure retries inside the Server.
                        s.call(LocalCommand::Connect(owner), cx, |s, _, cx| s.refresh(cx));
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
            LocalCommand::RemoveFolder {
                device_id: device.clone(),
                folder_id: folder,
            },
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
            LocalCommand::RemoveFolder {
                device_id: device,
                folder_id: folder,
            },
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

    fn authorized_session(&self, cx: &App) -> Option<Binding> {
        if !self.may_share(cx) {
            return None;
        }
        self.account
            .lock()
            .unwrap()
            .as_ref()
            .map(|(_, binding)| binding.clone())
    }

    fn can_apply(&self, change: &FolderChange, cx: &App) -> bool {
        self.status
            .as_ref()
            .is_some_and(|status| change.applies_to(status, self.authorized_session(cx).as_ref()))
    }

    fn apply_local_change(
        &mut self,
        change: FolderChange,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<(), String>, &mut Context<Self>) + 'static,
    ) {
        let denied = || Err(crate::localization::t("hosts.folder.denied").into());
        if !self.can_apply(&change, cx) {
            return done(self, denied(), cx);
        }
        let (first, next) = change.commands();
        self.call(first, cx, move |s, result, cx| {
            let Some(command) = next else {
                return done(s, result.map(|_| ()), cx);
            };
            if let Err(error) = result {
                return done(s, Err(error), cx);
            }
            if !s.can_apply(&change, cx) {
                s.refresh(cx);
                return done(s, denied(), cx);
            }
            s.call(command, cx, move |s, result, cx| {
                s.refresh(cx);
                done(s, result.map(|_| ()), cx);
            });
        });
    }

    /// Schedule the operations in the order selected by Application. Keep
    /// each result on the originating window and recheck before local grants.
    pub fn set_access(
        &mut self,
        folder: &SharedFolder,
        writable: bool,
        execution: Execution,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<(), String>, &mut Context<Self>) + 'static,
    ) {
        let Some(status) = self.status.as_ref() else {
            return done(
                self,
                Err("This folder is not shared from this computer.".into()),
                cx,
            );
        };
        let authorized = self.authorized_session(cx);
        let Some(change) =
            FolderChange::prepare(status, folder, writable, execution, authorized.as_ref())
        else {
            return done(
                self,
                Err(crate::localization::t("hosts.folder.denied").into()),
                cx,
            );
        };
        let account = self.account.lock().unwrap().clone();
        let publish = change.clone();
        if change.cloud_first() {
            let task = cx
                .background_executor()
                .spawn(async move { publish.publish(account) });
            cx.spawn(async move |this, cx| {
                let agreed = task.await;
                let _ = this.update(cx, |s, cx| match agreed {
                    Ok(()) => s.apply_local_change(change, cx, done),
                    Err(error) => done(s, Err(error), cx),
                });
            })
            .detach();
        } else {
            // Even if the local Server went away, revoke on Cloud as well.
            self.apply_local_change(change, cx, move |_, local, cx| {
                let task = cx
                    .background_executor()
                    .spawn(async move { publish.publish(account) });
                cx.spawn(async move |this, cx| {
                    let told = task.await;
                    let _ = this.update(cx, |s, cx| done(s, local.and(told), cx));
                })
                .detach();
            });
        }
    }
    /// Only a known profile layout may supply a stable device ID before IPC.
    pub(super) fn profile_root(&self) -> Option<PathBuf> {
        let root = self.dir.parent()?;
        (server_process::state_dir(root) == self.dir).then(|| root.to_owned())
    }

    /// Tests: a Server of their own.
    #[cfg(test)]
    pub fn use_dir(&mut self, dir: PathBuf) {
        self.dir = dir;
        // The injected service and broker model a personal desktop inside
        // the disposable runner. No real identity or Cloud is involved.
        self.automatic_presence = true;
    }
    /// Bind an explicit stop to the current peer. A replacement Server
    /// must never inherit a previous process's shutdown request.
    pub(crate) fn shutdown_on_quit(cx: &App) -> Option<Subscription> {
        let peer = read(cx)?.peer.clone().filter(|p| !p.is_closed())?;
        Some(cx.on_app_quit(move |_| {
            // GPUI gives returned futures just 200 ms. Send the request in
            // the synchronous phase, bounded like the existing update path.
            runtime().block_on(async {
                let _ = tokio::time::timeout(
                    Duration::from_secs(1),
                    peer.send(LocalCommand::Shutdown),
                )
                .await;
            });
            async {}
        }))
    }

    /// Do not display a dead peer's last online status or its old grants.
    pub(crate) fn live_status(&self) -> Option<&LocalServerStatus> {
        self.peer.as_ref().filter(|p| !p.is_closed())?;
        self.status.as_ref()
    }

    pub fn sharing(&self) -> Option<LocalServerStatus> {
        let disconnected = self.peer.as_ref().is_some_and(LocalServer::is_closed);
        if !disconnected && self.status.is_some() {
            return self.status.clone();
        }
        (!self.connecting).then(|| LocalServerStatus {
            state: "off".into(),
            ..Default::default()
        })
    }

    pub fn progress(&self, status: Option<&LocalServerStatus>) -> Option<ConnectionProgress> {
        self.lent.as_ref()?.as_ref()?;
        if !self.automatic_presence {
            return None;
        }
        self.automatic
            .progress(status, self.connecting || self.announcing)
    }

    pub fn retry_connection(&mut self, cx: &mut Context<Self>) {
        if self.automatic.enabled() {
            self.automatic.retry_now();
            self.ensure_presence(true, cx);
        }
    }

    /// This installation's login entry, where the OS supports it.
    pub fn autostart() -> Option<server_process::Autostart> {
        server_process::autostart()
    }

    pub fn set_screen_access(&mut self, mode: &'static str, cx: &mut Context<Self>) {
        self.screen_request = self.screen_request.wrapping_add(1);
        if mode == "off" {
            self.apply_screen_access(mode, true, cx);
            return;
        }
        if !self.may_share(cx) || !crate::features::flags::personal_screen_offered(cx) {
            return;
        }
        let request = self.screen_request;
        let account = self.lent.clone();
        // Portal discovery and session queries may wait on D-Bus. Never run
        // them on the UI thread. A later Stop always wins against a late grant.
        let probe = cx
            .background_executor()
            .spawn(async move { server_process::request_screen_permission(mode == "control") });
        cx.spawn(async move |this, cx| {
            let granted = probe.await;
            let _ = this.update(cx, |s, cx| {
                if request == s.screen_request && s.lent == account
                    && s.may_share(cx) && crate::features::flags::personal_screen_offered(cx)
                {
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
        self.call(LocalCommand::ScreenAccess(mode), cx, move |s, res, cx| {
            error(res.is_err().then_some("hosts.screen.permission"), cx);
            s.refresh(cx);
        });
    }
    pub fn set_computer_execution(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if enabled && !self.may_share(cx) {
            return;
        }
        self.call(
            LocalCommand::SetComputerExecution(enabled),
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
        self.call(LocalCommand::Pause(paused), cx, |s, _, cx| {
            s.refresh_then(cx, |cx| {
                // Read the link after this update releases its GPUI borrow.
                cx.defer(|cx| super::refresh_computers(true, cx));
            })
        });
    }
}

/// `setHostAutostart`: what to say when starting at login did not take.
pub fn start_at_login(
    autostart: &server_process::Autostart,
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
