//! The Host remembers the selection. Only the submitting client holds the
//! short-lived CLI lease, account credentials and target connection.
use super::{UnifiedSessionController, UnifiedSessionState, client::ControllerCore};
use crate::agent::contract::session_port::{
    AgentSessionPort, ChatComputer, ComputerIntent, ComputerReference, DurableRun, SessionPortError,
};
use crate::workspace::hosts::{
    computer::cli::{CommandAccess, Lease},
    remote::{Hosts, runtime},
};
use std::sync::{Arc, atomic::Ordering};

pub struct ComputerSelection {
    pub intent: Option<ComputerIntent>,
    pub hosts: Arc<Hosts>,
    pub access: CommandAccess,
    pub reads: Vec<(String, crate::workspace::hosts::computer::Target)>,
    pub alias: String,
}

/// Cache one read per bound session. Invalidate in-flight reads when an
/// acknowledgement, a new port or a detach supersedes them.
#[derive(Default)]
pub(super) struct SavedComputer {
    generation: u64,
    session: Option<String>,
    selection: Option<ChatComputer>,
    pending: bool,
    failed: bool,
}

impl ControllerCore {
    pub(super) fn remember_computer(&self, session: String, selection: ChatComputer) {
        let mut saved = self.saved_computer.lock().unwrap();
        *saved = SavedComputer {
            generation: saved.generation + 1,
            session: Some(session),
            selection: Some(selection),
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
        if state.shared || !state.capabilities.supports_chat_computer() {
            return;
        }
        let Some(id) = state.session_id.as_ref() else {
            return;
        };
        let mut saved = self.core.saved_computer.lock().unwrap();
        if saved.session.as_ref() == Some(id) {
            state.chat_computer = saved.selection.clone();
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
        self.read_computer(port, id.clone(), generation, None);
    }

    fn read_computer(
        &self,
        port: Arc<dyn AgentSessionPort>,
        id: String,
        generation: u64,
        remove: Option<ChatComputer>,
    ) {
        let core = self.core.clone();
        self.dispatch(move || {
            let result = port.chat_computer(id, remove);
            let mut saved = core.saved_computer.lock().unwrap();
            if saved.generation != generation || core.closed.load(Ordering::SeqCst) {
                return;
            }
            saved.pending = false;
            saved.failed = result.is_err();
            saved.selection = result.ok().flatten();
            drop(saved);
            core.wake.notify();
        });
    }

    pub fn remove_chat_computer(&self, expected: &ChatComputer) {
        let state = self.snapshot();
        if state.shared || state.submitting || state.running() {
            return;
        }
        let Some(id) = state.session_id else { return };
        let mut saved = self.core.saved_computer.lock().unwrap();
        if saved.pending
            || saved.session.as_ref() != Some(&id)
            || saved.selection.as_ref() != Some(expected)
        {
            return;
        }
        saved.pending = true;
        saved.generation += 1;
        let generation = saved.generation;
        drop(saved);
        self.read_computer(
            self.core.current_port(),
            id,
            generation,
            Some(expected.clone()),
        );
        self.core.wake.notify();
    }

    pub fn reload_chat_computer(&self) {
        self.core.invalidate_computer();
        self.core.wake.notify();
    }
}

pub(super) struct ComputerTurn {
    request: String,
    run: Option<String>,
    _lease: Lease,
}

impl ControllerCore {
    /// Called on the submission worker, before the port can start the provider.
    pub(super) fn open_computer(
        &self,
        id: &str,
        selection: ComputerSelection,
    ) -> Result<ComputerReference, SessionPortError> {
        let lease = runtime()
            .block_on(Lease::open_with_files(
                selection.hosts,
                selection.access,
                selection.alias,
                selection.reads,
            ))
            .map_err(|_| {
                SessionPortError::unavailable(crate::localization::t("agent.computer.unavailable"))
            })?;
        let mut reference = lease.reference.clone();
        reference.intent = selection.intent.map(Box::new);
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
            _lease: lease,
        });
        Ok(reference)
    }

    pub(super) fn computer_receipt(&self, id: &str, run: Option<&DurableRun>) {
        let mut active = self.computer.lock().unwrap();
        if let Some(turn) = active.as_mut().filter(|t| t.request == id) {
            if let Some(run) = run.filter(|r| r.state.is_active()) {
                turn.run = Some(run.id.clone());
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
                state.stopping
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
