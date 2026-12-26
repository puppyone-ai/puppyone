//! Tests: the person's cloud computer in memory. The Cloud reports it (asleep
//! until opened, then running with its Server enrolled); its Server serves
//! Channel 1 over a real `russh` loopback and runs the CLIs signed in there,
//! refusing a turn of any other for its sign-in.
use super::store::ComputerAgentStore;
use crate::agent::contract::session_port::{
    DurableRun, DurableRunState, ProviderCapability, SessionPortError, SessionPortErrorCode,
    SessionSummary,
};
use po_client::cloud_access::account::model::ApiRequest;
use po_client::cloud_access::computers::Client;
use po_client::cloud_access::services::{self, Error};
use puppyone_server::runtime::channel1::{
    ServerAgentExecutor, ServerExecutionContext, ServerExecutionOutput,
};
use po_client::server_access::connections::ServerConnections;
use puppyone_server::runtime::channel1::fake_with_agent_executor;
use po_server_runtime::testing::DEVICE;
use gpui::{App, Entity};
use po_client::server_access::agent::cloud_computer::{
    Access, agent_icon_key, agent_label, built_in_agent, cloud_agent, is_built_in_agent,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// The Cloud's answers about the person's cloud computer.
pub(crate) struct Cloud {
    running: AtomicBool,
    /// Times the computer was opened (woken).
    pub opened: AtomicUsize,
    /// Times its status was read.
    pub reads: AtomicUsize,
    /// Owner-readable records exist independently of the live Channel 1 session.
    history: Mutex<HashMap<String, History>>,
    pub history_reads: Mutex<Vec<String>>,
}

#[derive(Default)]
struct History {
    session: Value,
    events: Vec<Value>,
}

impl History {
    fn append(&mut self, run: &DurableRun) {
        let mut emit = |kind: &str, payload: Value| {
            self.events.push(json!({
                "sequence": self.events.len() + 1, "schema_version": 1,
                "kind": kind, "turn_id": run.id, "emitted_at": run.updated_at,
                "envelope": {"type": kind, "turnId": run.id, "payload": payload},
            }));
        };
        emit("turn.started", json!({"prompt": run.prompt, "submissionId": run.request_id}));
        if !run.assistant_text.is_empty() {
            emit("assistant.completed", json!({"text": run.assistant_text}));
        }
        for tool in &run.tools {
            emit("tool.started", json!(tool));
        }
        match run.state {
            DurableRunState::WaitingApproval => emit("approval.requested", json!({})),
            DurableRunState::Succeeded => emit("turn.completed", json!({"status": "completed"})),
            other => panic!("unsupported test history state: {other:?}"),
        }
        self.session["last_sequence"] = json!(self.events.len());
    }
}

impl Cloud {
    fn new(running: bool) -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(running),
            opened: AtomicUsize::new(0),
            reads: AtomicUsize::new(0),
            history: Mutex::default(),
            history_reads: Mutex::default(),
        })
    }

    fn computer(&self) -> Value {
        json!({"personal_agent": {
            "id": "wb-personal-1",
            "state": if self.running.load(Ordering::SeqCst) { "running" } else { "paused" },
            "host_device_id": DEVICE,
        }})
    }
}

impl services::Transport for Cloud {
    fn request(&self, request: ApiRequest) -> services::Result<Value> {
        if request.path.ends_with("/personal-agent/open") {
            self.opened.fetch_add(1, Ordering::SeqCst);
            self.running.store(true, Ordering::SeqCst);
            return Ok(self.computer());
        }
        if request.path.ends_with("/personal-agent") {
            self.reads.fetch_add(1, Ordering::SeqCst);
            return Ok(self.computer());
        }
        if request.path.ends_with("/chat-apps/sessions") {
            return Ok(json!({"sessions": [], "runs": []}));
        }
        let sessions = format!("/hosts/devices/{DEVICE}/chat-history/sessions");
        if request.path == sessions {
            let history = self.history.lock().unwrap();
            let records: Vec<_> = history.values().map(|row| &row.session).collect();
            return Ok(json!({"sessions": records}));
        }
        if let Some(id) = request.path.strip_prefix(&format!("{sessions}/"))
            .and_then(|path| path.strip_suffix("/events"))
        {
            self.history_reads.lock().unwrap().push(id.to_owned());
            let history = self.history.lock().unwrap();
            let row = history.get(id).ok_or(Error::Status(404))?;
            let after = request.query.iter().find(|(k, _)| k == "after")
                .map(|(_, value)| value.parse::<usize>().unwrap()).unwrap_or(0);
            let events = row.events.get(after..).unwrap_or_default();
            return Ok(json!({"session": row.session, "events": events, "last_sequence": row.events.len()}));
        }
        Err(Error::Status(404))
    }
}

/// The cloud computer's Server: it offers only the CLIs signed in there, each
/// with one model; a turn answers with the Agent and prompt it ran.
pub(crate) struct TestCloudServer {
    cloud: Arc<Cloud>,
    signed_in: Mutex<Vec<String>>,
    /// The `(agent, prompt)` of every turn it ran.
    pub turns: Mutex<Vec<(String, String)>>,
    /// Number of inline image attachments received on each turn.
    pub turn_images: Mutex<Vec<usize>>,
    /// Actual session selected by Channel 1, not the ID shown by the window.
    pub turn_sessions: Mutex<Vec<String>>,
    /// Pre-seeded sessions listed over Channel 1 (`list_sessions`).
    sessions: Mutex<Vec<SessionSummary>>,
    /// Pre-seeded runs served over Channel 1 (`get_runs` / `open_session`).
    runs: Mutex<HashMap<String, Vec<DurableRun>>>,
    /// Session IDs requested via `get_runs` (including unknown ones).
    pub opened_sessions: Mutex<Vec<String>>,
}

impl TestCloudServer {
    /// The model the Server offers for `agent`.
    pub fn model(agent: &str) -> String {
        format!("{agent}-model")
    }

    /// Someone signed `agent` in on the computer.
    pub fn sign_in(&self, agent: &str) {
        self.signed_in
            .lock()
            .unwrap()
            .push(cloud_agent(agent).unwrap());
    }

    /// Seeds a pre-existing session and its durable runs on the Server so
    /// `list_sessions` and `open_session` return them over Channel 1.
    pub fn seed_session(&self, summary: SessionSummary, runs: Vec<DurableRun>) {
        let id = summary.id.clone();
        let mut history = History {
            session: json!({"id": id, "title": summary.title, "provider_id": summary.provider_id,
                            "updated_at": summary.updated_at}),
            ..History::default()
        };
        for run in &runs {
            history.append(run);
        }
        self.cloud.history.lock().unwrap().insert(id.clone(), history);
        self.sessions.lock().unwrap().push(summary);
        self.runs.lock().unwrap().insert(id, runs);
    }
}

impl ServerAgentExecutor for TestCloudServer {
    fn providers(&self) -> Vec<ProviderCapability> {
        self.signed_in
            .lock()
            .unwrap()
            .iter()
            .map(|id| ProviderCapability {
                id: id.clone(),
                display_name: agent_label(id),
                icon_key: Some(agent_icon_key(id)),
                models: vec![Self::model(id)],
                ..ProviderCapability::default()
            })
            .collect()
    }

    fn execute(&self, ctx: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError> {
        let raw = ctx.turn.provider_id.as_deref().unwrap_or_default();
        let agent = if raw.is_empty() || is_built_in_agent(raw) {
            built_in_agent()
        } else {
            let cli = cloud_agent(raw).unwrap_or_default();
            if !self.signed_in.lock().unwrap().contains(&cli) {
                return Err(SessionPortError::new(
                    SessionPortErrorCode::Unauthorized,
                    format!("Sign in to {cli}, then try again."),
                    false,
                ));
            }
            cli
        };
        let prompt = ctx.turn.prompt_text();
        self.turn_sessions.lock().unwrap().push(ctx.session_id.clone());
        self.turns
            .lock()
            .unwrap()
            .push((agent.clone(), prompt.clone()));
        self.turn_images
            .lock()
            .unwrap()
            .push(ctx.turn.image_attachments().len());
        let assistant_text = format!("{agent} ran {prompt}");
        let mut history = self.cloud.history.lock().unwrap();
        let row = history.entry(ctx.session_id.clone()).or_insert_with(|| History {
            session: json!({"id": ctx.session_id, "provider_id": agent, "title": prompt}),
            ..History::default()
        });
        row.append(&DurableRun {
            id: ctx.run_id,
            request_id: ctx.turn.request_id,
            state: DurableRunState::Succeeded,
            prompt,
            assistant_text: assistant_text.clone(),
            ..DurableRun::default()
        });
        Ok(ServerExecutionOutput {
            assistant_text,
            tools: Vec::new(),
            state: DurableRunState::Succeeded,
            error_code: None,
        })
    }

    fn list_sessions(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        let seeded = self.sessions.lock().unwrap();
        if seeded.is_empty() {
            return Ok(None);
        }
        Ok(Some(seeded.iter().take(limit).cloned().collect()))
    }

    fn get_runs(
        &self,
        _folder_id: &str,
        _folder_root: Option<&std::path::Path>,
        session_id: &str,
    ) -> Result<Option<(Option<SessionSummary>, Vec<DurableRun>)>, SessionPortError> {
        self.opened_sessions
            .lock()
            .unwrap()
            .push(session_id.to_owned());
        let header = self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.id == session_id)
            .cloned();
        Ok(self
            .runs
            .lock()
            .unwrap()
            .get(session_id)
            .cloned()
            .map(|runs| (header, runs)))
    }
}

/// The person's cloud computer and the access the window reaches it with.
pub(crate) struct Computer {
    pub cloud: Arc<Cloud>,
    pub host: Arc<TestCloudServer>,
    pub access: Access,
    _root: tempfile::TempDir,
}

/// A cloud computer, running or asleep, with `signed_in` CLIs signed in
/// there.
pub(crate) fn computer(running: bool, signed_in: &[&str]) -> Computer {
    let root_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(root_dir.path()).unwrap();
    let cloud = Cloud::new(running);
    let host = Arc::new(TestCloudServer {
        cloud: cloud.clone(),
        signed_in: Mutex::new(Vec::new()),
        turns: Mutex::default(),
        turn_images: Mutex::default(),
        turn_sessions: Mutex::default(),
        sessions: Mutex::default(),
        runs: Mutex::default(),
        opened_sessions: Mutex::default(),
    });
    for agent in signed_in {
        host.sign_in(agent);
    }
    let access = Access {
        client: Client::new(cloud.clone()),
        servers: ServerConnections::new(fake_with_agent_executor(root, host.clone())),
    };
    Computer {
        cloud,
        host,
        access,
        _root: root_dir,
    }
}

/// `store` reaches `computer` instead of the signed-in account's.
pub(crate) fn install(store: &Entity<ComputerAgentStore>, computer: &Computer, cx: &mut App) {
    let access = computer.access.clone();
    store.update(cx, |s, _| {
        s.set_access_factory(Some(Arc::new(move || Some(access.clone()))))
    });
}
