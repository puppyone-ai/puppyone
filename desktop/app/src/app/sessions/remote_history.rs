//! Only the selected grant has a directory reader. Presence is not membership
//! and must never open connections to the rest of the grid.
use super::*;
use crate::agent::contract::session_port::{SessionPortError, SessionPortErrorCode};
use crate::app::cloud_authority::account_key;
use crate::features::session_ports::AgentClient;
use po_client::server_access::connections::ServerConnections;
use std::sync::Arc;
use std::time::Duration;

pub(super) struct RemoteHistory {
    target: Arc<Target>,
    loading: bool,
    issue: Option<SessionPortError>,
    _task: Task<()>,
}

impl RemoteHistory {
    pub(super) fn unavailable(&self) -> bool {
        self.issue
            .as_ref()
            .is_some_and(|error| error.code == SessionPortErrorCode::Unavailable && error.retryable)
    }

    pub(super) fn matches(&self, device: &str, folder: &str) -> bool {
        self.device().eq_ignore_ascii_case(device)
            && self.target.folder.eq_ignore_ascii_case(folder)
    }

    pub(super) fn device(&self) -> &str {
        &self.target.device
    }
}

struct Target {
    device: String,
    registration: String,
    folder: String,
    authority: String,
    is_home: bool,
    servers: Arc<ServerConnections>,
}

impl Target {
    fn current(&self, s: &Sessions, cx: &App) -> bool {
        s.context().matches_remote(&self.device, &self.folder)
            && account_key(cx).as_ref() == Some(&self.authority)
            && crate::features::computers::current(cx).is_some_and(|catalog| {
                catalog
                    .servers()
                    .is_some_and(|h| Arc::ptr_eq(&h, &self.servers))
                    && catalog
                        .remote_agent_for(&self.device, Some(&self.folder))
                        .is_some_and(|(host, grant)| {
                            host.registration() == self.registration
                                && grant.is_home == self.is_home
                                && catalog.reachable(host, cx)
                        })
            })
    }
}

impl Sessions {
    /// Wake the existing reader, retaining its snapshot and any queued edits.
    pub(super) fn wake_remote_history(&self) {
        if let Some(wake) = self
            .projects
            .get(self.context().machine())
            .and_then(|v| v.wake.as_ref())
        {
            let _ = wake.try_send(());
        }
    }

    pub(in crate::app) fn visible_directory_issue(
        &self,
        machine: &Machine,
        cx: &App,
    ) -> Option<&str> {
        let message = self.directory_issue(machine)?;
        // A failed rename remains actionable even during a connection outage.
        if machine.is_remote()
            && self
                .rename_issue
                .as_ref()
                .is_none_or(|(target, _)| target != machine)
            && matches!(
                self.remote_access(cx),
                Some(RemoteAccess::Failed | RemoteAccess::Reconnecting)
            )
        {
            return None;
        }
        Some(message)
    }

    pub(in crate::app) fn directory_issue(&self, machine: &Machine) -> Option<&str> {
        if let Some((target, message)) = &self.rename_issue
            && target == machine
        {
            return Some(message);
        }
        if machine.is_local() {
            return self.directory.issue.as_deref();
        }
        let history = self.remote_history.as_ref()?;
        if machine.remote_id()? != history.device()
            || !self
                .context()
                .matches_remote(history.device(), &history.target.folder)
        {
            return None;
        }
        history.issue.as_ref().map(|e| e.message.as_str())
    }

    pub(super) fn directory_denied(&self, card: &Card) -> bool {
        // A timeout or a tab switch after a denial is not a new authorization.
        self.denied_directories
            .get(&card.machine)
            .is_some_and(|denied| {
                card.sessions
                    .iter()
                    .filter_map(|s| s.remote_folder.as_ref())
                    .any(|id| denied.contains(id))
            })
    }

    pub(in crate::app) fn loading_remote_card(&self, card: &Card) -> bool {
        let [session] = card.sessions.as_slice() else {
            return false;
        };
        if !card.machine.is_remote() || !self.matches_scope(card) {
            return false;
        }
        // The directory and the open chat restore independently. In
        // particular, a completed directory is not a completed restore.
        let opening = self.live.get(&session.id).is_some_and(|live| {
            live.seen.as_ref().is_none_or(|tab| {
                tab.status == Some(crate::features::agent_bench::ItemStatus::Starting)
            })
        });
        opening
            || self.remote_history.as_ref().is_some_and(|h| {
                // The reader retries automatically. A presence record still
                // has no title during backoff, even after the first attempt.
                (h.loading || (h.issue.is_some() && card.is_remote_placeholder()))
                    && self.context().matches_remote(h.device(), &h.target.folder)
            })
    }

    pub(super) fn detach_directory_if_needed(&mut self) {
        if self
            .remote_history
            .as_ref()
            .is_some_and(|h| !self.context().matches_remote(h.device(), &h.target.folder))
            && let Some(old) = self.remote_history.take()
            && let Some(view) = self.projects.get_mut(&Machine::remote(old.device()))
        {
            view.wake = None;
        }
    }

    pub(in crate::app) fn load_remote_history(
        &mut self,
        device: &str,
        folder: &str,
        cx: &mut Context<Self>,
    ) {
        self.detach_directory_if_needed();
        if !self.context().matches_remote(device, folder) {
            return;
        }
        let Some((host, grant)) = crate::features::computers::current(cx)
            .and_then(|c| c.remote_agent_for(device, Some(folder)))
        else {
            return;
        };
        let is_home = grant.is_home;
        let directory = po_client::application::chat::directory::DirectoryGrant::for_share(
            is_home, host.path_label(grant),
        );
        let registration = host.registration().to_owned();
        if self
            .remote_history
            .as_ref()
            .is_some_and(|history| history.target.current(self, cx))
        {
            return;
        }
        let Some(authority) = account_key(cx) else {
            return;
        };
        let Ok((servers, name, _)) = AgentBenchLauncher::remote_computer(device, folder, cx) else {
            return;
        };
        self.import_titles(&Machine::remote(device), cx);
        let machine = Machine::remote(device);
        let port = AgentClient::remote_ssh(servers.clone(), folder.to_owned(), name);
        let (wake, rx) = async_channel::bounded(1);
        let view = self.projects.entry(machine.clone()).or_default();
        if view.folder.as_deref() != Some(folder) || self.remote_history.is_some() {
            *view = Default::default();
        }
        view.folder = Some(folder.to_owned());
        view.wake = Some(wake);
        let reader = Arc::new(Target {
            device: device.to_owned(),
            registration,
            folder: folder.to_owned(),
            authority,
            is_home,
            servers,
        });
        let target = reader.clone();
        let task = cx.spawn(async move |this, cx| {
            let mut delay = 1;
            loop {
                let Ok(Some(edits)) = this.update(cx, |s, cx| {
                    if !target.current(s, cx) {
                        s.remote_history = None;
                        cx.notify();
                        return None;
                    }
                    s.projects
                        .get_mut(&machine)
                        .map(|v| std::mem::take(&mut v.pending))
                }) else {
                    break;
                };
                let client = port.clone();
                let grant = directory.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { grant.subscribe(&client, edits) })
                    .await;
                let Ok(keep) = this.update(cx, |s, cx| {
                    cx.notify();
                    if !target.current(s, cx) {
                        s.remote_history = None;
                        return None;
                    }
                    if let Some(history) = &mut s.remote_history {
                        history.loading = false;
                        history.issue = result.as_ref().err().cloned();
                    }
                    match result {
                        Ok((index, changes)) => {
                            let single = index.is_single_folder();
                            if let Some(denied) = s.denied_directories.get_mut(&machine) {
                                denied.remove(&target.folder);
                            }
                            s.library.merge_remote_history(
                                &target.device,
                                &target.folder,
                                &index.sessions,
                            );
                            if let Some(view) = s.projects.get_mut(&machine) {
                                if single {
                                    // The existing grant heading owns these rows. No
                                    // computer-wide spaces or edit privileges here.
                                    view.clear_snapshot();
                                } else {
                                    view.install(&machine, &mut s.library, index);
                                }
                            }
                            s.persist();
                            Some(Ok((changes, single)))
                        }
                        Err(e) => {
                            if matches!(
                                e.code,
                                SessionPortErrorCode::PermissionDenied
                                    | SessionPortErrorCode::Unauthorized
                            ) {
                                s.denied_directories
                                    .entry(machine.clone())
                                    .or_default()
                                    .insert(target.folder.clone());
                                if let Some(view) = s.projects.get_mut(&machine) {
                                    view.clear_snapshot();
                                    if is_home {
                                        // Remove cached Server space labels from all layouts.
                                        view.install(&machine, &mut s.library, Default::default());
                                        s.persist();
                                    }
                                }
                            }
                            po_platform::diagnosticln!(
                                "Remote chat directory unavailable: {:?}",
                                e.code
                            );
                            Some(Err(()))
                        }
                    }
                }) else {
                    break;
                };
                match keep {
                    None => break,
                    Some(Ok((mut changes, single))) => {
                        delay = 1;
                        // Exact grants never subscribe to another workspace's clock.
                        // Recheck only the selected folder; disconnects wake both modes.
                        if single {
                            let _ = futures_util::future::select(
                                Box::pin(cx.background_executor().timer(Duration::from_secs(30))),
                                Box::pin(changes.changed()),
                            )
                            .await;
                        } else {
                            let _ = futures_util::future::select(
                                Box::pin(rx.recv()),
                                Box::pin(changes.changed()),
                            )
                            .await;
                        }
                    }
                    Some(Err(())) => {
                        let _ = futures_util::future::select(
                            Box::pin(cx.background_executor().timer(Duration::from_secs(delay))),
                            Box::pin(rx.recv()),
                        )
                        .await;
                        delay = (delay * 2).min(30);
                    }
                }
            }
        });
        self.remote_history = Some(RemoteHistory {
            target: reader,
            loading: true,
            issue: None,
            _task: task,
        });
        cx.notify();
    }
}
