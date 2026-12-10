//! Tests: the person's cloud computer in memory. The Cloud reports it (asleep
//! until opened, then running with its Host enrolled); its Host serves
//! Channel 1 over a real `russh` loopback and runs the CLIs signed in there,
//! refusing a turn of any other for its sign-in.
use super::store::ComputerAgentStore;
use crate::agent::contract::session_port::{
    DurableRunState, ProviderCapability, SessionPortError, SessionPortErrorCode,
};
use crate::cloud::auth::model::ApiRequest;
use crate::workspace::cloud::agent_compute_api::Client;
use crate::workspace::cloud::services::{self, Error};
use crate::workspace::hosts::agent_session::{
    HostAgentExecutor, HostExecutionContext, HostExecutionOutput,
};
use crate::workspace::hosts::remote::Hosts;
use crate::workspace::hosts::testing::{DEVICE, fake_with_agent_executor};
use gpui::{App, Entity};
use po_client::features::session_ports::cloud_computer::{
    Access, agent_icon_key, agent_label, cloud_agent,
};
use serde_json::{Value, json};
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
        let agent = ctx
            .turn
            .provider_id
            .as_deref()
            .and_then(cloud_agent)
            .unwrap_or_default();
        if !self.signed_in.lock().unwrap().contains(&agent) {
            return Err(SessionPortError::new(
                SessionPortErrorCode::Unauthorized,
                format!("Sign in to {agent}, then try again."),
                false,
            ));
        }
        let prompt = ctx.turn.prompt_text();
        self.turns
            .lock()
            .unwrap()
            .push((agent.clone(), prompt.clone()));
        Ok(HostExecutionOutput {
            assistant_text: format!("{agent} ran {prompt}"),
            tools: Vec::new(),
            state: DurableRunState::Succeeded,
            error_code: None,
        })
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
