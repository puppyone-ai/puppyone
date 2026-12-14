//! Tests: the person's cloud computer in memory. The Cloud reports it (asleep
//! until opened, then running with its Host enrolled); its Host serves
//! Channel 1 over a real `russh` loopback and runs the CLIs signed in there,
//! refusing a turn of any other for its sign-in.
use super::store::ComputerAgentStore;
use crate::agent::contract::session_port::{
    DurableRun, DurableRunState, ProviderCapability, SessionPortError, SessionPortErrorCode,
    SessionSummary,
};
use crate::cloud::auth::model::ApiRequest;
use crate::workspace::cloud::agent_compute_api::Client;
use crate::workspace::cloud::services::{self, Error};
use puppyone_host::host::channel1::{
    HostAgentExecutor, HostExecutionContext, HostExecutionOutput,
};
use crate::workspace::hosts::remote::Hosts;
use puppyone_host::host::channel1::fake_with_agent_executor;
use crate::workspace::hosts::testing::DEVICE;
use gpui::{App, Entity};
use po_client::features::session_ports::cloud_computer::{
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
}

impl Cloud {
    fn new(running: bool) -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(running),
            opened: AtomicUsize::new(0),
            reads: AtomicUsize::new(0),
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
        Err(Error::Status(404))
    }
}

/// The cloud computer's Host: it offers only the CLIs signed in there, each
/// with one model; a turn answers with the Agent and prompt it ran.
pub(crate) struct CloudHost {
    signed_in: Mutex<Vec<String>>,
    /// The `(agent, prompt)` of every turn it ran.
    pub turns: Mutex<Vec<(String, String)>>,
    /// Number of inline image attachments received on each turn.
    pub turn_images: Mutex<Vec<usize>>,
    /// Pre-seeded sessions listed over Channel 1 (`list_sessions`).
    sessions: Mutex<Vec<SessionSummary>>,
    /// Pre-seeded runs served over Channel 1 (`get_runs` / `open_session`).
    runs: Mutex<HashMap<String, Vec<DurableRun>>>,
    /// Session IDs requested via `get_runs` (including unknown ones).
    pub opened_sessions: Mutex<Vec<String>>,
}

impl CloudHost {
    /// The model the Host offers for `agent`.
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

    /// Seeds a pre-existing session and its durable runs on the Host so
    /// `list_sessions` and `open_session` return them over Channel 1.
    pub fn seed_session(&self, summary: SessionSummary, runs: Vec<DurableRun>) {
        let id = summary.id.clone();
        self.sessions.lock().unwrap().push(summary);
        self.runs.lock().unwrap().insert(id, runs);
    }
}

impl HostAgentExecutor for CloudHost {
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

    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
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
        self.turns
            .lock()
            .unwrap()
            .push((agent.clone(), prompt.clone()));
        self.turn_images
            .lock()
            .unwrap()
            .push(ctx.turn.image_attachments().len());
        Ok(HostExecutionOutput {
            assistant_text: format!("{agent} ran {prompt}"),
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
    ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
        self.opened_sessions
            .lock()
            .unwrap()
            .push(session_id.to_owned());
        Ok(self.runs.lock().unwrap().get(session_id).cloned())
    }
}

/// The person's cloud computer and the access the window reaches it with.
pub(crate) struct Computer {
    pub cloud: Arc<Cloud>,
    pub host: Arc<CloudHost>,
    pub access: Access,
    _root: tempfile::TempDir,
}

/// A cloud computer, running or asleep, with `signed_in` CLIs signed in
/// there.
pub(crate) fn computer(running: bool, signed_in: &[&str]) -> Computer {
    let root_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(root_dir.path()).unwrap();
    let host = Arc::new(CloudHost {
        signed_in: Mutex::new(Vec::new()),
        turns: Mutex::default(),
        turn_images: Mutex::default(),
        sessions: Mutex::default(),
        runs: Mutex::default(),
        opened_sessions: Mutex::default(),
    });
    for agent in signed_in {
        host.sign_in(agent);
    }
    let cloud = Cloud::new(running);
    let access = Access {
        client: Client::new(cloud.clone()),
        hosts: Hosts::new(fake_with_agent_executor(root, host.clone())),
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
