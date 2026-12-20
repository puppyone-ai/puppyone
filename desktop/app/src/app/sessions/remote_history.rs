//! Only the selected grant has a directory reader. Presence is not membership
//! and must never open connections to the rest of the grid.
use super::*;
use crate::agent::contract::session_port::{SessionPortError, SessionPortErrorCode};
use crate::app::cloud_authority::account_key;
use crate::features::session_ports::HostClient;
use crate::workspace::hosts::remote::Hosts;
use po_contracts::agent::contract::chat_directory::{ProjectDirectory, ProjectEdit};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

pub(super) struct RemoteHistory {
    pub device: String,
    folder: String,
    loading: bool,
    _task: Task<()>,
}

struct Target {
    device: String,
    folder: String,
    authority: String,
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
                        .is_some_and(|(host, _)| catalog.reachable(host, cx))
            })
    }
}

fn refresh(
    client: HostClient,
    edits: Vec<ProjectEdit>,
) -> Result<(ProjectDirectory, Option<watch::Receiver<()>>), SessionPortError> {
    let read_only = edits.is_empty();
    match client.projects(edits) {
        Ok((index, changes)) => Ok((index, Some(changes))),
        // Never silently acknowledge a write, or downgrade an authorization failure.
        Err(e) if e.code == SessionPortErrorCode::Unsupported && read_only => {
            let (sessions, _) = client.chat_directory()?;
            Ok((
                ProjectDirectory {
                    sessions,
                    ..Default::default()
                },
                None,
            ))
        }
        Err(e) => Err(e),
    }
}

impl Sessions {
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
        if !self.context().matches_remote(device, folder) || self.remote_history.is_some() {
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
        if view.folder.as_deref() != Some(folder) {
            *view = Default::default();
        }
        view.folder = Some(folder.to_owned());
        view.wake = Some(wake);
        let target = Target {
            device: device.to_owned(),
            folder: folder.to_owned(),
            authority,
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
                    .spawn(async move { refresh(client, edits) })
                    .await;
                let Ok(keep) = this.update(cx, |s, cx| {
                    cx.notify();
                    if !target.current(s, cx) {
                        s.remote_history = None;
                        return None;
                    }
                    if let Some(history) = &mut s.remote_history {
                        history.loading = false;
                    }
                    match result {
                        Ok((index, changes)) => {
                            s.library.merge_remote_history(
                                &target.device,
                                &target.folder,
                                &index.sessions,
                            );
                            if let Some(view) = s.projects.get_mut(&machine) {
                                if changes.is_some() {
                                    view.install(&machine, &mut s.library, index);
                                } else {
                                    *view = Default::default();
                                }
                            }
                            s.persist();
                            changes.map(Ok)
                        }
                        Err(e) if e.code == SessionPortErrorCode::PermissionDenied => {
                            s.projects.remove(&machine);
                            s.remote_history = None;
                            None
                        }
                        Err(e) => {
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
                    Some(Ok(mut changes)) => {
                        delay = 1;
                        let _ = futures_util::future::select(
                            Box::pin(rx.recv()),
                            Box::pin(changes.changed()),
                        )
                        .await;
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
            loading: true,
            _task: task,
        });
        cx.notify();
    }
}
