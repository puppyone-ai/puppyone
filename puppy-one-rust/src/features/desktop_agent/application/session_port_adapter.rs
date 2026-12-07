//! Local Channel 1 adapter bridging [`super::agent_controller_state::AgentControllerState`]
//! into the unified [`crate::agent::contract::session_port::AgentSessionPort`]
//! contract and capability matrix.
#![allow(dead_code)]
use super::agent_controller_state::AgentControllerState;
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRun, DurableRunState, DurableToolCall, InlineAttachment, InputPart,
    MachineCapabilities, ProviderCapability, RunArtifact, RunEvent, RunEventKind,
    SessionControlAction, SessionPortError, SessionSummary, SubmitTurn,
};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const LOCAL_LONG_POLL_TIMEOUT: Duration = Duration::from_millis(250);

/// Validated local turn payload derived from a unified [`SubmitTurn`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalTurnPayload {
    pub request_id: String,
    pub session_id: Option<String>,
    pub provider_id: Option<String>,
    pub prompt: String,
    pub workspace_mentions: Vec<String>,
    pub inline_attachments: Vec<InlineAttachment>,
}

/// Derives unified [`MachineCapabilities`] from the local Agent controller's
/// runtime inspection snapshot — keeping all provider affordances data-driven.
pub fn derive_local_machine_capabilities(state: &AgentControllerState) -> MachineCapabilities {
    let mut providers = Vec::new();
    let mut supports_steer = false;
    let mut supports_questions = false;
    if let Some(inspection) = &state.inspection {
        if let Some(caps) = &inspection.capabilities {
            supports_steer = caps.steer;
            supports_questions = caps.structured_questions;
        }
        let modes: Vec<String> = inspection
            .modes
            .as_ref()
            .map(|list| list.iter().map(|m| m.id.clone()).collect())
            .unwrap_or_default();
        if let Some(catalog) = &inspection.runtimes {
            for entry in catalog {
                providers.push(ProviderCapability::from_catalog(
                    entry.descriptor.id.clone(),
                    entry.descriptor.display_name.clone(),
                    entry.descriptor.icon_key.clone(),
                    Vec::new(),
                    modes.clone(),
                ));
            }
        } else if let Some(runtime) = &inspection.runtime {
            providers.push(ProviderCapability::from_catalog(
                runtime.id.clone(),
                runtime.display_name.clone(),
                runtime.icon_key.clone(),
                Vec::new(),
                modes,
            ));
        }
    }
    MachineCapabilities::local(providers, supports_steer, supports_questions)
}

/// Validates and maps a unified [`SubmitTurn`] into a local submission payload
/// (prompt text + workspace mentions + staged inline attachments).
pub fn submit_turn_to_local_payload(
    turn: &SubmitTurn,
    capabilities: &MachineCapabilities,
) -> Result<LocalTurnPayload, SessionPortError> {
    turn.validate_for(capabilities)?;
    let prompt = turn.prompt_text();
    let workspace_mentions = turn
        .workspace_mentions()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let inline_attachments = turn
        .parts
        .iter()
        .filter_map(|part| match part {
            InputPart::Attachment(att) => Some(att.clone()),
            _ => None,
        })
        .collect();
    Ok(LocalTurnPayload {
        request_id: turn.request_id.clone(),
        session_id: turn.session_id.clone(),
        provider_id: turn.provider_id.clone(),
        prompt,
        workspace_mentions,
        inline_attachments,
    })
}

/// Execution mode reported by [`LocalSessionBackend::start_turn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalExecutionMode {
    /// Complete turn output was delivered synchronously into [`LocalRunSink`].
    Completed,
    /// Turn was accepted and is streaming live deltas asynchronously into [`LocalRunSink`].
    Streaming,
}

/// Thread-safe event sink handed to streaming [`LocalSessionBackend`] drivers.
#[derive(Clone)]
pub struct LocalRunSink {
    store: Arc<Mutex<LocalStore>>,
    signal: Arc<(Mutex<u64>, Condvar)>,
    run_id: String,
}

impl LocalRunSink {
    /// Appends one incremental Channel 1 event onto the local run and wakes
    /// any waiting `poll_events` call. Returns `false` if already terminal.
    pub fn emit(&self, kind: RunEventKind) -> bool {
        match kind {
            RunEventKind::Terminal { run } => return self.finish(run.state, run.error_code),
            RunEventKind::StateChanged { state, error_code } if state.is_terminal() => {
                return self.finish(state, error_code);
            }
            RunEventKind::Reset { .. } => return false,
            _ => {}
        }
        let emitted = {
            let mut store = self.store.lock().unwrap();
            let Some(run) = store.runs_by_id.get_mut(&self.run_id) else {
                return false;
            };
            if run.state.is_terminal() {
                return false;
            }
            match &kind {
                RunEventKind::TextDelta { delta } => {
                    if delta.is_empty() {
                        return false;
                    }
                    run.assistant_text.push_str(delta);
                }
                RunEventKind::ToolStarted { tool }
                | RunEventKind::ToolUpdated { tool }
                | RunEventKind::ToolCompleted { tool } => {
                    upsert_local_tool(&mut run.tools, tool.clone());
                }
                RunEventKind::QuestionsUpdated { questions } => {
                    run.questions = questions.clone();
                }
                RunEventKind::ArtifactPublished { artifact } => {
                    upsert_local_artifact(&mut run.artifacts, artifact.clone());
                }
                RunEventKind::StateChanged { state, error_code } => {
                    run.state = *state;
                    if error_code.is_some() {
                        run.error_code = error_code.clone();
                    }
                }
                RunEventKind::Reset { .. } | RunEventKind::Terminal { .. } => unreachable!(),
            }
            store.append_event(&self.run_id, kind);
            true
        };
        if emitted {
            notify_local_signal(&self.signal);
        }
        emitted
    }

    /// Marks the local run terminal, appends a `Terminal` event, and wakes waiters.
    pub fn finish(&self, state: DurableRunState, error_code: Option<String>) -> bool {
        if !state.is_terminal() {
            return self.emit(RunEventKind::StateChanged { state, error_code });
        }
        let finished = {
            let mut store = self.store.lock().unwrap();
            let Some(run) = store.runs_by_id.get_mut(&self.run_id) else {
                return false;
            };
            if run.state.is_terminal() {
                return false;
            }
            run.state = state;
            if error_code.is_some() {
                run.error_code = error_code;
            }
            let mut snapshot = run.clone();
            snapshot.sequence += 1;
            store.append_event(
                &self.run_id,
                RunEventKind::Terminal {
                    run: Box::new(snapshot),
                },
            );
            true
        };
        if finished {
            notify_local_signal(&self.signal);
        }
        finished
    }

    /// Marks the local run `Failed` with the structured error code and wakes waiters.
    pub fn fail(&self, err: SessionPortError) -> bool {
        self.finish(DurableRunState::Failed, Some(format!("{:?}", err.code)))
    }

    /// Returns `true` once the run has reached a terminal state.
    pub fn is_terminal(&self) -> bool {
        self.store
            .lock()
            .unwrap()
            .runs_by_id
            .get(&self.run_id)
            .is_none_or(|run| run.state.is_terminal())
    }
}

fn upsert_local_tool(tools: &mut Vec<DurableToolCall>, next: DurableToolCall) {
    if let Some(existing) = tools.iter_mut().find(|t| t.call_id == next.call_id) {
        *existing = next;
    } else {
        tools.push(next);
    }
}

fn upsert_local_artifact(artifacts: &mut Vec<RunArtifact>, next: RunArtifact) {
    if let Some(existing) = artifacts.iter_mut().find(|a| a.id == next.id) {
        *existing = next;
    } else {
        artifacts.push(next);
    }
}

fn notify_local_signal(signal: &(Mutex<u64>, Condvar)) {
    let (lock, cvar) = signal;
    let mut epoch = lock.lock().unwrap();
    *epoch = epoch.wrapping_add(1);
    cvar.notify_all();
}

/// Pluggable local execution backend invoked by [`LocalAgentSessionPort`].
pub trait LocalSessionBackend: Send + Sync {
    fn execute_turn(&self, payload: LocalTurnPayload) -> Result<String, SessionPortError>;

    /// Non-blocking streaming turn execution. Default bridges synchronous
    /// [`Self::execute_turn`] into `sink`.
    fn start_turn(
        &self,
        _run_id: &str,
        payload: LocalTurnPayload,
        sink: LocalRunSink,
    ) -> Result<LocalExecutionMode, SessionPortError> {
        match self.execute_turn(payload) {
            Ok(text) => {
                if !text.is_empty() {
                    sink.emit(RunEventKind::TextDelta { delta: text });
                }
                sink.finish(DurableRunState::Succeeded, None);
            }
            Err(err) => {
                sink.fail(err);
            }
        }
        Ok(LocalExecutionMode::Completed)
    }

    fn stop_run(&self, run_id: &str) -> Result<(), SessionPortError>;
}

#[derive(Default)]
struct LocalStore {
    sessions: HashMap<String, SessionSummary>,
    runs_by_session: HashMap<String, Vec<String>>,
    runs_by_id: HashMap<String, DurableRun>,
    runs_by_request: HashMap<String, String>,
    events_by_run: HashMap<String, Vec<RunEvent>>,
    next_id: u64,
}

impl LocalStore {
    fn append_event(&mut self, run_id: &str, kind: RunEventKind) -> u64 {
        let seq = {
            let run = self
                .runs_by_id
                .get_mut(run_id)
                .expect("local run must exist when appending event");
            run.sequence += 1;
            run.sequence
        };
        self.events_by_run
            .entry(run_id.to_owned())
            .or_default()
            .push(RunEvent {
                run_id: run_id.to_owned(),
                seq,
                kind,
            });
        seq
    }
}

/// Local Channel 1 implementation of [`AgentSessionPort`] providing idempotent
/// `request_id` receipts, event-driven `Condvar` long-poll event cursors, and
/// uniform [`DurableRun`] snapshots identical to Remote Host and Cloud.
pub struct LocalAgentSessionPort {
    capabilities: MachineCapabilities,
    backend: Arc<dyn LocalSessionBackend>,
    store: Arc<Mutex<LocalStore>>,
    signal: Arc<(Mutex<u64>, Condvar)>,
}

impl LocalAgentSessionPort {
    pub fn new(capabilities: MachineCapabilities, backend: Arc<dyn LocalSessionBackend>) -> Self {
        Self {
            capabilities,
            backend,
            store: Arc::new(Mutex::default()),
            signal: Arc::new((Mutex::new(0), Condvar::new())),
        }
    }

    fn alloc_id(store: &mut LocalStore, prefix: &str) -> String {
        store.next_id += 1;
        format!("{prefix}-{}", store.next_id)
    }

    fn sink_for(&self, run_id: &str) -> LocalRunSink {
        LocalRunSink {
            store: self.store.clone(),
            signal: self.signal.clone(),
            run_id: run_id.to_owned(),
        }
    }
}

impl AgentSessionPort for LocalAgentSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        self.capabilities.clone()
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        let store = self.store.lock().unwrap();
        let mut sessions: Vec<SessionSummary> = store.sessions.values().cloned().collect();
        sessions.sort_by(|a, b| b.id.cmp(&a.id));
        if limit > 0 {
            sessions.truncate(limit);
        }
        Ok(sessions)
    }

    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        let store = self.store.lock().unwrap();
        let ids = store
            .runs_by_session
            .get(session_id)
            .cloned()
            .unwrap_or_default();
        Ok(ids
            .into_iter()
            .filter_map(|id| store.runs_by_id.get(&id).cloned())
            .collect())
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        let payload = submit_turn_to_local_payload(&turn, &self.capabilities)?;
        {
            let store = self.store.lock().unwrap();
            if let Some(existing_id) = store.runs_by_request.get(&payload.request_id)
                && let Some(existing) = store.runs_by_id.get(existing_id)
            {
                if existing.prompt != payload.prompt {
                    return Err(SessionPortError::conflict(
                        "Request ID already used with a different prompt.",
                    ));
                }
                return Ok(existing.clone());
            }
        }

        let (run_id, _session_id) = {
            let mut store = self.store.lock().unwrap();
            let session_id = payload
                .session_id
                .clone()
                .unwrap_or_else(|| Self::alloc_id(&mut store, "local-session"));
            let run_id = Self::alloc_id(&mut store, "local-run");
            store
                .sessions
                .entry(session_id.clone())
                .or_insert_with(|| SessionSummary {
                    id: session_id.clone(),
                    title: Some(payload.prompt.chars().take(80).collect()),
                    provider_id: payload.provider_id.clone(),
                    ..SessionSummary::default()
                });
            let initial = DurableRun {
                id: run_id.clone(),
                session_id: session_id.clone(),
                request_id: payload.request_id.clone(),
                provider_id: payload.provider_id.clone(),
                prompt: payload.prompt.clone(),
                attachments: payload.inline_attachments.clone(),
                state: DurableRunState::Running,
                sequence: 0,
                ..DurableRun::default()
            };
            store
                .runs_by_request
                .insert(payload.request_id.clone(), run_id.clone());
            store
                .runs_by_session
                .entry(session_id.clone())
                .or_default()
                .push(run_id.clone());
            store.runs_by_id.insert(run_id.clone(), initial);
            (run_id, session_id)
        };

        let sink = self.sink_for(&run_id);
        if let Err(err) = self.backend.start_turn(&run_id, payload, sink.clone()) {
            sink.fail(err);
        }

        let store = self.store.lock().unwrap();
        Ok(store
            .runs_by_id
            .get(&run_id)
            .cloned()
            .expect("local run present after start_turn"))
    }

    fn receipt(&self, request_id: &str) -> Result<Option<DurableRun>, SessionPortError> {
        let store = self.store.lock().unwrap();
        Ok(store
            .runs_by_request
            .get(request_id)
            .and_then(|id| store.runs_by_id.get(id))
            .cloned())
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        let deadline = Instant::now() + LOCAL_LONG_POLL_TIMEOUT;
        loop {
            let observed_epoch = *self.signal.0.lock().unwrap();
            let should_wait = {
                let store = self.store.lock().unwrap();
                let Some(run) = store.runs_by_id.get(run_id) else {
                    return Err(SessionPortError::not_found("Run not found."));
                };
                let events: Vec<RunEvent> = store
                    .events_by_run
                    .get(run_id)
                    .map(|list| list.iter().filter(|e| e.seq > after_seq).cloned().collect())
                    .unwrap_or_default();
                if !events.is_empty()
                    || run.state.is_terminal()
                    || run.state == DurableRunState::WaitingApproval
                {
                    return Ok(events);
                }
                true
            };
            let _ = should_wait;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(Vec::new());
            }
            let (lock, cvar) = &*self.signal;
            let guard = lock.lock().unwrap();
            if *guard == observed_epoch {
                let _ = cvar.wait_timeout(guard, remaining).unwrap();
            }
        }
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        match action {
            SessionControlAction::Stop => {
                self.backend.stop_run(run_id)?;
                let run = {
                    let mut store = self.store.lock().unwrap();
                    let run = store
                        .runs_by_id
                        .get_mut(run_id)
                        .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                    run.stop_requested = true;
                    if run.state.is_active() {
                        run.state = DurableRunState::Stopped;
                        let mut snap = run.clone();
                        snap.sequence += 1;
                        store.append_event(
                            run_id,
                            RunEventKind::Terminal {
                                run: Box::new(snap),
                            },
                        );
                    }
                    store.runs_by_id.get(run_id).cloned().unwrap()
                };
                notify_local_signal(&self.signal);
                Ok(run)
            }
            SessionControlAction::SetVisibility { .. } | SessionControlAction::Takeover => {
                Err(SessionPortError::unsupported(
                    "Local sessions do not support team channel visibility or takeover.",
                ))
            }
            _ => {
                let store = self.store.lock().unwrap();
                store
                    .runs_by_id
                    .get(run_id)
                    .cloned()
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))
            }
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::contract::dto::{
        Capabilities, Mode, RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection,
        RuntimeReadiness,
    };
    use crate::agent::contract::session_port::{AttachmentKind, MachineKind, SessionPortErrorCode};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct EchoBackend {
        calls: AtomicUsize,
    }

    impl LocalSessionBackend for EchoBackend {
        fn execute_turn(&self, payload: LocalTurnPayload) -> Result<String, SessionPortError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(format!(
                "echo:{} (mentions={}, attachments={})",
                payload.prompt,
                payload.workspace_mentions.len(),
                payload.inline_attachments.len()
            ))
        }
        fn stop_run(&self, _: &str) -> Result<(), SessionPortError> {
            Ok(())
        }
    }

    #[test]
    fn local_capabilities_derive_from_inspection_with_multi_provider_support() {
        let mut state = AgentControllerState::default();
        state.inspection = Some(RuntimeInspection {
            runtimes: Some(vec![
                RuntimeCatalogEntry {
                    descriptor: RuntimeDescriptor {
                        id: "provider-a".into(),
                        display_name: "Provider A".into(),
                        ..Default::default()
                    },
                    readiness: RuntimeReadiness::default(),
                },
                RuntimeCatalogEntry {
                    descriptor: RuntimeDescriptor {
                        id: "provider-b".into(),
                        display_name: "Provider B".into(),
                        ..Default::default()
                    },
                    readiness: RuntimeReadiness::default(),
                },
            ]),
            modes: Some(vec![Mode {
                id: "agent".into(),
                display_name: "Agent".into(),
                ..Default::default()
            }]),
            capabilities: Some(Capabilities {
                steer: true,
                structured_questions: true,
                ..Default::default()
            }),
            ..Default::default()
        });

        let caps = derive_local_machine_capabilities(&state);
        assert_eq!(caps.machine_kind, MachineKind::Local);
        assert!(caps.supports_provider_picker());
        assert!(caps.supports_steer);
        assert!(caps.supports_questions);
        assert!(caps.attachments.images);
        assert!(caps.attachments.files);
        assert!(!caps.collaboration.team_visibility);
    }

    #[test]
    fn local_session_port_submits_text_mentions_and_images_idempotently() {
        let backend = Arc::new(EchoBackend {
            calls: AtomicUsize::new(0),
        });
        let caps = MachineCapabilities::local(vec![], true, false);
        let port = LocalAgentSessionPort::new(caps, backend.clone());

        let turn = SubmitTurn {
            request_id: "req-local-1".into(),
            parts: vec![
                InputPart::Text {
                    text: "Review".into(),
                },
                InputPart::WorkspaceMention {
                    relative_path: "src/lib.rs".into(),
                    display_name: Some("lib.rs".into()),
                },
                InputPart::Attachment(InlineAttachment {
                    kind: AttachmentKind::Image,
                    name: "ui.png".into(),
                    mime_type: "image/png".into(),
                    data_base64: "iVBORw0KGgo=".into(),
                }),
            ],
            ..Default::default()
        };

        let first = port.submit(turn.clone()).expect("first submit");
        let second = port.submit(turn).expect("idempotent retry");
        assert_eq!(first.id, second.id);
        assert_eq!(backend.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            first.assistant_text,
            "echo:Review @src/lib.rs (mentions=1, attachments=1)"
        );

        let events = port.poll_events(&first.id, 0).expect("events");
        assert_eq!(events.len(), 2);
        assert_eq!(port.poll_events(&first.id, 1).unwrap().len(), 1);

        let err = port
            .control(&first.id, SessionControlAction::Takeover)
            .unwrap_err();
        assert_eq!(err.code, SessionPortErrorCode::Unsupported);
    }

    #[test]
    fn local_session_port_streams_incremental_deltas_and_supports_mid_stream_stop() {
        use crate::agent::contract::session_port::apply_run_event;
        use std::sync::atomic::AtomicBool;

        struct StreamingLocalBackend {
            gate: Arc<(Mutex<usize>, Condvar)>,
            stopped: Arc<AtomicBool>,
        }

        impl LocalSessionBackend for StreamingLocalBackend {
            fn execute_turn(&self, _: LocalTurnPayload) -> Result<String, SessionPortError> {
                unreachable!("uses start_turn")
            }

            fn start_turn(
                &self,
                _run_id: &str,
                payload: LocalTurnPayload,
                sink: LocalRunSink,
            ) -> Result<LocalExecutionMode, SessionPortError> {
                let gate = self.gate.clone();
                let stopped = self.stopped.clone();
                std::thread::spawn(move || {
                    if payload.prompt.contains("stop-me") {
                        sink.emit(RunEventKind::TextDelta {
                            delta: "Working...".into(),
                        });
                        while !stopped.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        sink.emit(RunEventKind::TextDelta {
                            delta: "STALE".into(),
                        });
                        sink.finish(DurableRunState::Succeeded, None);
                        return;
                    }
                    let wait = |target: usize| {
                        let (lock, cvar) = &*gate;
                        let mut g = lock.lock().unwrap();
                        while *g < target {
                            g = cvar.wait(g).unwrap();
                        }
                    };
                    wait(1);
                    sink.emit(RunEventKind::TextDelta {
                        delta: "Local ".into(),
                    });
                    wait(2);
                    sink.emit(RunEventKind::TextDelta {
                        delta: "stream!".into(),
                    });
                    sink.finish(DurableRunState::Succeeded, None);
                });
                Ok(LocalExecutionMode::Streaming)
            }

            fn stop_run(&self, _: &str) -> Result<(), SessionPortError> {
                self.stopped.store(true, Ordering::SeqCst);
                Ok(())
            }
        }

        let gate = Arc::new((Mutex::new(0usize), Condvar::new()));
        let stopped = Arc::new(AtomicBool::new(false));
        let backend = Arc::new(StreamingLocalBackend {
            gate: gate.clone(),
            stopped,
        });
        let port = Arc::new(LocalAgentSessionPort::new(
            MachineCapabilities::local(vec![], true, false),
            backend,
        ));

        let mut replica = port
            .submit(SubmitTurn {
                request_id: "req-local-stream-1".into(),
                parts: vec![InputPart::Text {
                    text: "Stream locally".into(),
                }],
                ..Default::default()
            })
            .expect("non-blocking submit");
        assert_eq!(replica.state, DurableRunState::Running);
        assert_eq!(replica.sequence, 0);

        let port1 = port.clone();
        let rid1 = replica.id.clone();
        let waiter1 = std::thread::spawn(move || port1.poll_events(&rid1, 0));
        std::thread::sleep(Duration::from_millis(20));
        {
            let (lock, cvar) = &*gate;
            *lock.lock().unwrap() = 1;
            cvar.notify_all();
        }
        let batch1 = waiter1.join().unwrap().expect("batch 1");
        for ev in &batch1 {
            apply_run_event(&mut replica, ev);
        }
        assert_eq!(replica.assistant_text, "Local ");
        assert_eq!(replica.state, DurableRunState::Running);

        {
            let (lock, cvar) = &*gate;
            *lock.lock().unwrap() = 2;
            cvar.notify_all();
        }
        while !replica.state.is_terminal() {
            let batch = port
                .poll_events(&replica.id, replica.sequence)
                .expect("tail poll");
            for ev in &batch {
                apply_run_event(&mut replica, ev);
            }
        }
        assert_eq!(replica.assistant_text, "Local stream!");
        assert_eq!(replica.state, DurableRunState::Succeeded);

        // Mid-stream Stop transitions immediately and ignores late worker writes.
        let run2 = port
            .submit(SubmitTurn {
                request_id: "req-local-stop-1".into(),
                parts: vec![InputPart::Text {
                    text: "stop-me".into(),
                }],
                ..Default::default()
            })
            .expect("submit interruptible");
        let first = port.poll_events(&run2.id, 0).expect("initial delta");
        let cursor = first.last().unwrap().seq;
        let stopped_run = port
            .control(&run2.id, SessionControlAction::Stop)
            .expect("stop");
        assert_eq!(stopped_run.state, DurableRunState::Stopped);
        let tail = port.poll_events(&run2.id, cursor).expect("terminal event");
        assert!(matches!(
            tail.last().map(|e| &e.kind),
            Some(RunEventKind::Terminal { run }) if run.state == DurableRunState::Stopped
        ));
        std::thread::sleep(Duration::from_millis(30));
        let runs = port.get_runs(&run2.session_id).expect("get_runs");
        assert!(!runs[0].assistant_text.contains("STALE"));
    }
}
