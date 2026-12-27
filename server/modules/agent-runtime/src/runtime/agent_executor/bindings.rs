//! Stable native-turn to Server-run identity for attached sessions and history.
use super::*;

/// Native IDs (e.g. "turn-1") are local to one provider session. Keep a
/// deterministic, unambiguous ID across history reads and Server restarts.
pub(super) fn recovered_run_id(folder: &str, session: &str, native: &str) -> String {
    let mut hash = blake3::Hasher::new();
    for part in [folder, session, native] {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    format!("history-{}", hash.finalize().to_hex())
}

#[derive(Clone, Debug)]
pub(super) struct BoundSession {
    pub(super) runtime_id: String,
    pub(super) instance_id: Option<String>,
    pub(super) root_path: String,
    pub(super) agent_session_id: String,
    pub(super) subscription_id: String,
}

#[derive(Clone, Debug)]
pub(super) struct BoundRun {
    pub(super) root_path: String,
    pub(super) agent_session_id: String,
    pub(super) subscription_id: String,
    pub(super) turn_id: String,
}

impl SessionFrameDispatcher {
    pub(super) fn restore_bindings(
        &self,
        folder_id: &str,
        bound: &BoundSession,
        control: &SessionControl,
        runs: &mut [DurableRun],
    ) {
        let mut run_map = self.bindings.lock().unwrap();
        let turn_to_server: HashMap<String, String> = run_map
            .iter()
            // Subscriptions are replaceable. The native turn belongs to the
            // original chat, even when the other owner channel reads history.
            .filter(|(_, b)| {
                b.root_path == bound.root_path && b.agent_session_id == bound.agent_session_id
            })
            .map(|(server_run_id, b)| (b.turn_id.clone(), server_run_id.clone()))
            .collect();
        for run in runs {
            if let Some(outcome) = confirmed_outcome(control, &run.id) {
                run.state = outcome;
            } else if control.execution.active_turn_id.as_deref() == Some(&run.id)
                && run.state.is_terminal()
            {
                run.state = DurableRunState::Running;
            }
            if control.execution.interrupt_unconfirmed == Some(true)
                && control.execution.active_turn_id.as_deref() == Some(&run.id)
                && run.state.is_active()
            {
                run.stop_requested = true;
                run.error_code = Some("interrupt_outcome_unknown".into());
            }
            if let Some(server_run_id) = turn_to_server.get(&run.id) {
                run.id = server_run_id.clone();
            } else {
                let native_id = run.id.clone();
                run.id = recovered_run_id(folder_id, &bound.agent_session_id, &native_id);
                if run.state.is_active() {
                    run_map.entry(run.id.clone()).or_insert_with(|| BoundRun {
                        root_path: bound.root_path.clone(),
                        agent_session_id: bound.agent_session_id.clone(),
                        subscription_id: bound.subscription_id.clone(),
                        turn_id: native_id,
                    });
                }
            }
        }
    }
}
