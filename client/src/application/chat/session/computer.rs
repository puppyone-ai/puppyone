//! The Server remembers the selection. Only the submitting client holds the
//! short-lived CLI lease, account credentials and target connection.
use super::{UnifiedSessionController, UnifiedSessionState, client::ControllerCore};
use crate::agent::contract::session_port::{
    AgentSessionPort, ChatComputer, ChatComputerUpdate, ComputerIntent, ComputerReference,
    DurableRun, SessionPortError,
};
use crate::server_access::{
    apps::managed::{CheckAttachment, Lease},
    connections::{ServerConnections, runtime},
    execute::Target,
};
use std::sync::{Arc, atomic::Ordering};

pub struct ComputerSelection {
    pub intent: Option<ComputerIntent>,
    pub servers: Arc<ServerConnections>,
    pub access: Target,
    pub alias: String,
}

/// Cache one read per bound session. Invalidate in-flight reads when an
/// acknowledgement, a new port or a detach supersedes them.
#[derive(Default)]
pub(super) struct SavedComputer {
    generation: u64,
    session: Option<String>,
    selections: Vec<ChatComputer>,
    pending: bool,
    failed: bool,
}

impl ControllerCore {
    pub(super) fn remember_computer(&self, session: String, selections: Vec<ChatComputer>) {
        let mut saved = self.saved_computer.lock().unwrap();
        *saved = SavedComputer {
            generation: saved.generation + 1,
            session: Some(session),
            selections,
            ..Default::default()
        };
    }

    pub(super) fn invalidate_computer(&self) {
        let mut saved = self.saved_computer.lock().unwrap();
        *saved = SavedComputer {
            generation: saved.generation + 1,
            ..Default::default()
        };
    }
}

impl UnifiedSessionController {
    pub(super) fn restore_computer(
        &self,
        state: &mut UnifiedSessionState,
        port: Arc<dyn AgentSessionPort>,
    ) {
        if state.shared
            || !(state.capabilities.supports_chat_computer()
                || state.capabilities.supports_chat_computers())
        {
            return;
        }
        let Some(id) = state.session_id.as_ref() else {
            return;
        };
        if let Some(turn) = self.core.computer.lock().unwrap().as_ref() {
            state.active_computers = turn
                .leases
                .iter()
                .filter_map(|(c, _)| c.as_ref().map(|c| c.device.clone()))
                .collect();
        }
        let mut saved = self.core.saved_computer.lock().unwrap();
        if saved.session.as_ref() == Some(id) {
            state.chat_computers = saved.selections.clone();
            state.computer_pending = saved.pending;
            state.computer_failed = saved.failed;
            return;
        }
        state.computer_pending = true;
        *saved = SavedComputer {
            session: Some(id.clone()),
            pending: true,
            generation: saved.generation + 1,
            ..Default::default()
        };
        let generation = saved.generation;
        drop(saved);
        self.read_computer(
            port,
            id.clone(),
            generation,
            None,
            state.capabilities.supports_chat_computers(),
        );
    }

    fn read_computer(
        &self,
        port: Arc<dyn AgentSessionPort>,
        id: String,
        generation: u64,
        update: Option<ChatComputerUpdate>,
        multi: bool,
    ) {
        let core = self.core.clone();
        self.dispatch(move || {
            let result = if multi {
                port.chat_computers(id, update)
            } else {
                let remove = update.and_then(|u| u.expected.into_iter().next());
                port.chat_computer(id, remove)
                    .map(|c| c.into_iter().collect())
            };
            let mut saved = core.saved_computer.lock().unwrap();
            if saved.generation != generation || core.closed.load(Ordering::SeqCst) {
                return;
            }
            saved.pending = false;
            saved.failed = result.is_err();
            if let Ok(list) = result {
                saved.selections = list;
            }
            drop(saved);
            core.wake.notify();
        });
    }

    /// Mutations are independent of sending a message. Invalidate changed
    /// leases before the IPC round trip, even while a command is running.
    pub fn edit_chat_computers(&self, expected: &[ChatComputer], next: Vec<ChatComputer>) -> bool {
        let state = self.snapshot();
        let multi = state.capabilities.supports_chat_computers();
        if !state
            .capabilities
            .machine_kind
            .accepts_client_lease(state.shared)
            || state.submitting
            || !ChatComputer::valid_set(&next)
            || (!multi && (!next.is_empty() || expected.len() != 1))
        {
            return false;
        }
        let Some(id) = state.session_id else {
            return false;
        };
        let mut saved = self.core.saved_computer.lock().unwrap();
        if saved.pending
            || saved.failed
            || saved.session.as_ref() != Some(&id)
            || saved.selections != expected
        {
            return false;
        }
        if expected == next {
            return true;
        }
        saved.pending = true;
        saved.generation += 1;
        saved.selections = next.clone();
        let generation = saved.generation;
        drop(saved);
        if let Some(turn) = self.core.computer.lock().unwrap().as_mut() {
            turn.leases
                .retain(|(p, _)| p.as_ref().is_some_and(|c| next.contains(c)));
        }
        self.read_computer(
            self.core.current_port(),
            id,
            generation,
            Some(ChatComputerUpdate {
                expected: expected.to_vec(),
                next,
            }),
            multi,
        );
        self.core.wake.notify();
        true
    }

    pub fn revoke_computer_access(&self) {
        self.core.revoke_computer();
    }

    pub fn reload_chat_computer(&self) {
        self.core.invalidate_computer();
        self.core.wake.notify();
    }
}

/// A CLI request can arrive before the submission receipt, or after
/// somebody changed the selection from another window. Use the session
/// confirmed by the receipt and fail closed on any Server read error.
fn live_check(
    port: Arc<dyn AgentSessionPort>,
    receipt: tokio::sync::watch::Receiver<Option<String>>,
    expected: Option<ChatComputer>,
) -> CheckAttachment {
    Arc::new(move || {
        let (port, mut receipt, expected) = (port.clone(), receipt.clone(), expected.clone());
        Box::pin(async move {
            let id = receipt
                .wait_for(Option::is_some)
                .await
                .ok()
                .and_then(|id| id.clone());
            let Some(id) = id else { return false };
            tokio::task::spawn_blocking(move || {
                port.chat_computers(id, None)
                    .is_ok_and(|set| match expected {
                        Some(c) => set.contains(&c),
                        None => set.is_empty(),
                    })
            })
            .await
            .unwrap_or(false)
        })
    })
}

pub(super) struct ComputerTurn {
    request: String,
    run: Option<String>,
    leases: Vec<(Option<ChatComputer>, Lease)>,
    session: tokio::sync::watch::Sender<Option<String>>,
}

impl ControllerCore {
    /// Called on the submission worker, before the port can start the provider.
    pub(super) fn open_computers(
        &self,
        id: &str,
        selections: Vec<ComputerSelection>,
        directory: Option<crate::server_access::apps::managed::Directory>,
        port: Arc<dyn AgentSessionPort>,
        multi: bool,
    ) -> Result<Vec<ComputerReference>, SessionPortError> {
        let (session, receipt) = tokio::sync::watch::channel(None::<String>);
        let mut leases = Vec::new();
        let mut references = Vec::new();
        if let Some(directory) = directory {
            if !multi || !selections.is_empty() {
                return Err(SessionPortError::conflict("Incompatible computer scopes."));
            }
            let check = live_check(port.clone(), receipt.clone(), None);
            let lease = runtime()
                .block_on(Lease::directory(directory, check))
                .map_err(|_| SessionPortError::unavailable("Computer directory unavailable."))?;
            references.push(lease.reference.clone());
            leases.push((None, lease));
        }
        for selection in selections {
            let pinned = selection.intent.as_ref().map(|i| i.selection.clone());
            let check = pinned
                .clone()
                .filter(|_| multi)
                .map(|expected| live_check(port.clone(), receipt.clone(), Some(expected)));
            let lease = runtime()
                .block_on(Lease::open_checked(
                    selection.servers,
                    selection.access,
                    selection.alias,
                    check,
                ))
                .map_err(|_| {
                    SessionPortError::unavailable(crate::localization::t(
                        "agent.computer.unavailable",
                    ))
                })?;
            let mut reference = lease.reference.clone();
            reference.intent = selection.intent.map(Box::new);
            leases.push((pinned, lease));
            references.push(reference);
        }
        let state = self.state.lock().unwrap();
        let mut active = self.computer.lock().unwrap();
        if self.closed.load(Ordering::SeqCst) || state.pending_request_id.as_deref() != Some(id) {
            return Err(SessionPortError::conflict(
                "The submitting chat has changed.",
            ));
        }
        *active = Some(ComputerTurn {
            request: id.to_owned(),
            run: None,
            leases,
            session,
        });
        Ok(references)
    }

    pub(super) fn computer_receipt(&self, id: &str, run: Option<&DurableRun>) {
        let mut active = self.computer.lock().unwrap();
        if let Some(turn) = active.as_mut().filter(|t| t.request == id) {
            if let Some(run) = run.filter(|r| r.state.is_active()) {
                turn.run = Some(run.id.clone());
                turn.session.send_replace(Some(run.session_id.clone()));
            } else {
                *active = None;
            }
        }
    }

    pub(super) fn reconcile_computer(&self, state: &UnifiedSessionState) {
        let mut active = self.computer.lock().unwrap();
        if active
            .as_ref()
            .and_then(|t| t.run.as_ref())
            .is_some_and(|id| {
                !state
                    .capabilities
                    .machine_kind
                    .accepts_client_lease(state.shared)
                    || state.stopping
                    || !state.running()
                    || state
                        .active_run_id
                        .as_ref()
                        .is_some_and(|other| other != id)
            })
        {
            *active = None;
        }
    }

    pub(super) fn revoke_computer(&self) {
        self.computer.lock().unwrap().take();
    }
}
