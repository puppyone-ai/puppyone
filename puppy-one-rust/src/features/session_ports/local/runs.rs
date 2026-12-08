//! The turns sent through this computer's port as runs, each with its
//! events read from the engine's display as it changes — the one vocabulary
//! every machine speaks ([`RunEvent`]), so the port can be followed by
//! sequence like any other.
use crate::agent::contract::dto::AgentProjection;
use crate::agent::contract::session_port::{
    DurableRun, DurableRunState, IncrementalRunProjector, RunEvent, RunEventKind, apply_run_event,
};

struct LoggedRun {
    run: DurableRun,
    events: Vec<RunEvent>,
    /// Reads the turn from the display until it settles.
    projector: Option<IncrementalRunProjector>,
    /// The engine's turn this run became.
    turn_id: Option<String>,
}

impl LoggedRun {
    fn append(&mut self, kind: RunEventKind) {
        let event = RunEvent {
            run_id: self.run.id.clone(),
            seq: self.run.sequence + 1,
            kind,
        };
        apply_run_event(&mut self.run, &event);
        self.events.push(event);
    }

    fn finish(&mut self, state: DurableRunState) {
        if self.run.state.is_terminal() {
            return;
        }
        let mut run = self.run.clone();
        run.state = state;
        run.sequence += 1;
        if state == DurableRunState::Failed {
            run.error_code = Some("local_runtime_failed".into());
        }
        self.append(RunEventKind::Terminal { run: Box::new(run) });
        self.projector = None;
    }
}

/// Every run sent through the port, oldest first.
#[derive(Default)]
pub(super) struct RunLog {
    runs: Vec<LoggedRun>,
}

impl RunLog {
    /// The run sent with `request_id`.
    pub fn receipt(&self, request_id: &str) -> Option<DurableRun> {
        self.runs
            .iter()
            .find(|r| r.run.request_id == request_id)
            .map(|r| r.run.clone())
    }

    /// Starts following `run`, a turn sent while the display showed
    /// `baseline`.
    pub fn start(&mut self, run: DurableRun, baseline: &AgentProjection) {
        self.runs.push(LoggedRun {
            run,
            events: Vec::new(),
            projector: Some(IncrementalRunProjector::for_next_turn(baseline)),
            turn_id: None,
        });
    }

    /// The events of `run_id` after `after_seq`; `None` for a run never
    /// sent here.
    pub fn events(&self, run_id: &str, after_seq: u64) -> Option<Vec<RunEvent>> {
        let logged = self.runs.iter().find(|r| r.run.id == run_id)?;
        Some(
            logged
                .events
                .iter()
                .filter(|e| e.seq > after_seq)
                .cloned()
                .collect(),
        )
    }

    /// Reads every unsettled run's turn from the engine's display.
    pub fn observe(&mut self, projection: &AgentProjection, session_id: Option<&str>) {
        for logged in self.runs.iter_mut() {
            if logged.run.session_id.is_empty()
                && let Some(session_id) = session_id
            {
                logged.run.session_id = session_id.to_owned();
            }
            let Some(projector) = logged.projector.as_mut() else {
                continue;
            };
            let step = projector.observe(projection);
            let bound = projector.turn_id().map(str::to_owned);
            if logged.turn_id.is_none()
                && let Some(turn_id) = bound
            {
                logged.turn_id = Some(turn_id);
                if logged.run.state == DurableRunState::Queued {
                    logged.append(RunEventKind::StateChanged {
                        state: DurableRunState::Running,
                        error_code: None,
                    });
                }
            }
            for kind in step.events {
                logged.append(kind);
            }
            if let Some(state) = step.terminal {
                logged.finish(state);
            }
        }
    }

    /// The engine refused the turn `request_id`: it ends without running.
    pub fn refuse(&mut self, request_id: &str) {
        if let Some(logged) = self
            .runs
            .iter_mut()
            .find(|r| r.run.request_id == request_id && r.turn_id.is_none())
        {
            logged.finish(DurableRunState::Failed);
        }
    }

    /// Stop was asked for every unsettled run.
    pub fn stop_requested(&mut self) {
        for logged in self.runs.iter_mut().filter(|r| r.projector.is_some()) {
            logged.run.stop_requested = true;
        }
    }

    /// `runs`, the session's turns read from the display, with each turn
    /// sent here shown as its run, followed by runs still waiting for
    /// their turn.
    pub fn merge(&self, runs: Vec<DurableRun>, session_id: Option<&str>) -> Vec<DurableRun> {
        let mut merged: Vec<DurableRun> = runs
            .into_iter()
            .map(|turn| {
                self.runs
                    .iter()
                    .find(|r| r.turn_id.as_deref() == Some(turn.id.as_str()))
                    .map(|r| r.run.clone())
                    .unwrap_or(turn)
            })
            .collect();
        merged.extend(
            self.runs
                .iter()
                .filter(|r| r.turn_id.is_none())
                .filter(|r| session_id.is_none_or(|id| r.run.session_id == id))
                .map(|r| r.run.clone()),
        );
        merged
    }
}
