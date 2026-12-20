//! Only the selected grant has a directory reader. Presence is not membership
//! and must never open connections to the rest of the grid.
use super::*;
use crate::agent::contract::session_port::{SessionPortError, SessionPortErrorCode};
use crate::app::cloud_authority::account_key;
use crate::features::session_ports::HostClient;
use crate::workspace::hosts::remote::Hosts;
use std::sync::Arc;
use std::time::Duration;

pub(super) struct RemoteHistory {
    pub device: String,
    folder: String,
    is_home: bool,
    loading: bool,
    issue: Option<SessionPortError>,
    _task: Task<()>,
}

struct Target {
    device: String,
    folder: String,
    authority: String,
    is_home: bool,
    hosts: Arc<Hosts>,
}

impl Target {
    fn current(&self, s: &Sessions, cx: &App) -> bool {
        s.context().matches_remote(&self.device, &self.folder)
            && account_key(cx).as_ref() == Some(&self.authority)
            && crate::features::hosts::current(cx).is_some_and(|catalog| {
                catalog
                    .hosts()
                    .is_some_and(|h| Arc::ptr_eq(&h, &self.hosts))
                    && catalog
                        .remote_agent_for(&self.device, Some(&self.folder))
                        .is_some_and(|(host, grant)| {
                            grant.is_home == self.is_home && catalog.reachable(host, cx)
                        })
            })
    }
}

impl Sessions {
    pub(in crate::app) fn directory_issue(&self, machine: &Machine) -> Option<&str> {
        if machine.is_local() {
            return self.directory.issue.as_deref();
        }
        let history = self.remote_history.as_ref()?;
        if machine.remote_id()? != history.device
            || !self
                .context()
                .matches_remote(&history.device, &history.folder)
        {
            return None;
        }
        history.issue.as_ref().map(|e| e.message.as_str())
    }

    pub(super) fn directory_denied(&self, card: &Card) -> bool {
        self.remote_history.as_ref().is_some_and(|history| {
            history.issue.as_ref().is_some_and(|e| {
                matches!(
                    e.code,
                    SessionPortErrorCode::PermissionDenied | SessionPortErrorCode::Unauthorized
                )
            }) && card.machine.remote_id() == Some(history.device.as_str())
                && card
                    .sessions
                    .iter()
                    .any(|s| s.remote_folder.as_deref() == Some(history.folder.as_str()))
        })
    }

    pub(in crate::app) fn loading_remote_card(&self, card: &Card) -> bool {
        self.remote_history
            .as_ref()
            .is_some_and(|h| h.loading && self.context().matches_remote(&h.device, &h.folder))
            && self.matches_scope(card)
            && card.is_remote_placeholder()
    }

    pub(super) fn detach_directory_if_needed(&mut self) {
        if self
            .remote_history
            .as_ref()
            .is_some_and(|h| !self.context().matches_remote(&h.device, &h.folder))
            && let Some(old) = self.remote_history.take()
            && let Some(view) = self.projects.get_mut(&Machine::remote(old.device))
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
        let Some((_, grant)) = crate::features::hosts::current(cx)
            .and_then(|c| c.remote_agent_for(device, Some(folder)))
        else {
            return;
        };
        let is_home = grant.is_home;
        if self
            .remote_history
            .as_ref()
            .is_some_and(|history| history.is_home == is_home)
        {
            return;
        }
        let Some(authority) = account_key(cx) else {
            return;
        };
        let Ok((hosts, name, _)) = AgentBenchLauncher::remote_host(device, folder, cx) else {
            return;
        };
        let machine = Machine::remote(device);
        let port = HostClient::remote_ssh(hosts.clone(), folder.to_owned(), name);
        let (wake, rx) = async_channel::bounded(1);
        let view = self.projects.entry(machine.clone()).or_default();
        if view.folder.as_deref() != Some(folder) || self.remote_history.is_some() {
            *view = Default::default();
        }
        view.folder = Some(folder.to_owned());
        view.wake = Some(wake);
        let target = Target {
            device: device.to_owned(),
            folder: folder.to_owned(),
            authority,
            is_home,
            hosts,
        };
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
                let result = cx
                    .background_executor()
                    .spawn(async move { client.projects_for_grant(is_home, edits) })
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
                            ) && let Some(view) = s.projects.get_mut(&machine)
                            {
                                view.clear_snapshot();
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
                        cx.background_executor()
                            .timer(Duration::from_secs(delay))
                            .await;
                        delay = (delay * 2).min(30);
                    }
                }
            }
        });
        self.remote_history = Some(RemoteHistory {
            device: device.to_owned(),
            folder: folder.to_owned(),
            is_home,
            loading: true,
            issue: None,
            _task: task,
        });
        cx.notify();
    }
}
