//! Local Channel 1 adapter bridging [`super::agent_controller_state::AgentControllerState`]
//! into the unified [`crate::agent::contract::session_port::AgentSessionPort`]
//! contract and capability matrix.
#![allow(dead_code)]
use super::agent_controller_state::AgentControllerState;
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRun, DurableRunState, InlineAttachment, InputPart,
    MachineCapabilities, ProviderCapability, RunEvent, RunEventKind, SessionControlAction,
    SessionPortError, SessionSummary, SubmitTurn,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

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
                providers.push(ProviderCapability {
                    id: entry.descriptor.id.clone(),
                    display_name: entry.descriptor.display_name.clone(),
                    icon_key: entry.descriptor.icon_key.clone(),
                    models: Vec::new(),
                    modes: modes.clone(),
                });
            }
        } else if let Some(runtime) = &inspection.runtime {
            providers.push(ProviderCapability {
                id: runtime.id.clone(),
                display_name: runtime.display_name.clone(),
                icon_key: runtime.icon_key.clone(),
                models: Vec::new(),
                modes,
            });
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

/// Pluggable local execution backend invoked by [`LocalAgentSessionPort`].
pub trait LocalSessionBackend: Send + Sync {
    fn execute_turn(&self, payload: LocalTurnPayload) -> Result<String, SessionPortError>;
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

/// Local Channel 1 implementation of [`AgentSessionPort`] providing idempotent
/// `request_id` receipts, monotonic per-run event cursors, and uniform
/// [`DurableRun`] snapshots identical to Remote Host and Cloud.
pub struct LocalAgentSessionPort {
    capabilities: MachineCapabilities,
    backend: Arc<dyn LocalSessionBackend>,
    store: Mutex<LocalStore>,
}

impl LocalAgentSessionPort {
    pub fn new(capabilities: MachineCapabilities, backend: Arc<dyn LocalSessionBackend>) -> Self {
        Self {
            capabilities,
            backend,
            store: Mutex::default(),
        }
    }

    fn alloc_id(store: &mut LocalStore, prefix: &str) -> String {
        store.next_id += 1;
        format!("{prefix}-{}", store.next_id)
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

        let (run_id, session_id) = {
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

        let answer = self.backend.execute_turn(payload);
        let mut store = self.store.lock().unwrap();
        let updated = {
            let run = store
                .runs_by_id
                .get_mut(&run_id)
                .expect("run inserted before execution");
            match answer {
                Ok(text) => {
                    run.assistant_text = text.clone();
                    run.state = DurableRunState::Succeeded;
                    run.sequence = 2;
                    let snapshot = run.clone();
                    store.events_by_run.insert(
                        run_id.clone(),
                        vec![
                            RunEvent {
                                run_id: run_id.clone(),
                                seq: 1,
                                kind: RunEventKind::TextDelta { delta: text },
                            },
                            RunEvent {
                                run_id: run_id.clone(),
                                seq: 2,
                                kind: RunEventKind::Terminal {
                                    run: Box::new(snapshot.clone()),
                                },
                            },
                        ],
                    );
                    snapshot
                }
                Err(err) => {
                    run.state = DurableRunState::Failed;
                    run.error_code = Some(format!("{:?}", err.code));
                    run.sequence = 1;
                    let snapshot = run.clone();
                    store.events_by_run.insert(
                        run_id.clone(),
                        vec![RunEvent {
                            run_id: run_id.clone(),
                            seq: 1,
                            kind: RunEventKind::Terminal {
                                run: Box::new(snapshot.clone()),
                            },
                        }],
                    );
                    snapshot
                }
            }
        };
        let _ = session_id;
        Ok(updated)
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
        let store = self.store.lock().unwrap();
        if !store.runs_by_id.contains_key(run_id) {
            return Err(SessionPortError::not_found("Run not found."));
        }
        Ok(store
            .events_by_run
            .get(run_id)
            .map(|list| list.iter().filter(|e| e.seq > after_seq).cloned().collect())
            .unwrap_or_default())
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        match action {
            SessionControlAction::Stop => {
                self.backend.stop_run(run_id)?;
                let mut store = self.store.lock().unwrap();
                let run = store
                    .runs_by_id
                    .get_mut(run_id)
                    .ok_or_else(|| SessionPortError::not_found("Run not found."))?;
                run.stop_requested = true;
                if run.state.is_active() {
                    run.state = DurableRunState::Stopped;
                    run.sequence += 1;
                }
                Ok(run.clone())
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
mod tests {
    use super::*;
    use crate::agent::contract::dto::{
        Capabilities, Mode, RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection,
        RuntimeReadiness,
    };
    use crate::agent::contract::session_port::{
        AttachmentKind, MachineKind, SessionPortErrorCode,
    };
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
}
