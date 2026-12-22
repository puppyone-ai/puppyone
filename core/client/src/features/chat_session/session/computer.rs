//! Authority belongs to a single submitted turn. Only the non-secret CLI
//! invocation goes to the Host, never the account or target connection.
use super::{UnifiedSessionState, client::ControllerCore};
use crate::agent::contract::session_port::{ComputerReference, DurableRun, SessionPortError};
use crate::workspace::hosts::{
    computer::cli::{CommandAccess, Lease},
    remote::{Hosts, runtime},
};
use std::sync::{Arc, atomic::Ordering};

pub struct ComputerSelection {
    pub hosts: Arc<Hosts>,
    pub access: CommandAccess,
    pub reads: Vec<(String, crate::workspace::hosts::computer::Target)>,
    pub alias: String,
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
        let reference = lease.reference.clone();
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
