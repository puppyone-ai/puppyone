//! A chat with a CLI on the person's cloud computer, end to end in memory:
//! the Cloud answers the computer's status, its Host serves Channel 1 over a
//! real `russh` loopback, and the port wakes the computer, finds its Host and
//! runs the chosen Agent there.
use super::*;
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRunState, InputPart, ProviderCapability, RunSource, SessionPortError,
    SessionPortErrorCode, SubmitTurn,
};
use crate::cloud::auth::model::ApiRequest;
use crate::workspace::cloud::agent_compute_api::Client;
use crate::workspace::cloud::services::{self, Error};
use crate::workspace::hosts::agent_session::{
    HostAgentExecutor, HostExecutionContext, HostExecutionOutput,
};
use crate::workspace::hosts::remote::Hosts;
use crate::workspace::hosts::testing::{DEVICE, fake_with_agent_executor};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The Cloud's answers about the person's cloud computer: asleep until it
/// is opened, then running; its Host enrolls after `enrolls_after` reads.
struct Cloud {
    running: Mutex<bool>,
    reads: Mutex<usize>,
    enrolls_after: Option<usize>,
    opened: Mutex<usize>,
}

impl Cloud {
    fn new(enrolls_after: Option<usize>) -> Arc<Self> {
        Arc::new(Self {
            running: Mutex::new(false),
            reads: Mutex::new(0),
            enrolls_after,
            opened: Mutex::new(0),
        })
    }

    fn computer(&self) -> Value {
        let reads = *self.reads.lock().unwrap();
        let host = self
            .enrolls_after
            .filter(|after| reads >= *after)
            .map(|_| DEVICE);
        json!({"personal_agent": {
            "id": "wb-personal-1",
            "state": if *self.running.lock().unwrap() { "running" } else { "paused" },
            "host_device_id": host,
        }})
    }
}

impl services::Transport for Cloud {
    fn request(&self, request: ApiRequest) -> services::Result<Value> {
        if request.path.ends_with("/personal-agent/open") {
            *self.opened.lock().unwrap() += 1;
            *self.running.lock().unwrap() = true;
            return Ok(self.computer());
        }
        if request.path.ends_with("/personal-agent") {
            *self.reads.lock().unwrap() += 1;
            return Ok(self.computer());
        }
        Err(Error::Status(404))
    }
}

/// The cloud computer's Host: Claude Code and Codex installed; each turn
/// answers with the Agent and model it ran.
#[derive(Default)]
struct CloudHost {
    turns: Mutex<Vec<SubmitTurn>>,
}

impl HostAgentExecutor for CloudHost {
    fn providers(&self) -> Vec<ProviderCapability> {
        ["claude", "codex"]
            .into_iter()
            .map(|id| ProviderCapability {
                id: id.into(),
                display_name: id.into(),
                models: vec![format!("{id}-model")],
                ..ProviderCapability::default()
            })
            .collect()
    }

    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        let answer = format!(
            "{} ran {:?}",
            ctx.turn.provider_id.clone().unwrap_or_default(),
            ctx.turn.prompt_text()
        );
        self.turns.lock().unwrap().push(ctx.turn);
        Ok(HostExecutionOutput {
            assistant_text: answer,
            tools: Vec::new(),
            state: DurableRunState::Succeeded,
            error_code: None,
        })
    }
}

fn port_on(
    cloud: &Arc<Cloud>,
    host: &Arc<CloudHost>,
    agent: &str,
) -> (CloudComputerSessionPort, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let hosts = Hosts::new(fake_with_agent_executor(root, host.clone()));
    let client = Client::new(cloud.clone());
    let reach: Reach = {
        let hosts = hosts.clone();
        Arc::new(move || reach(&client, &hosts, "proj-1", Pace::FAST))
    };
    let port = CloudComputerSessionPort::new(
        hosts,
        reach,
        AgentChoice {
            agent: agent.into(),
            model: None,
            effort: None,
        },
    );
    (port, temp)
}

fn say(text: &str) -> SubmitTurn {
    SubmitTurn {
        request_id: uuid::Uuid::new_v4().to_string(),
        parts: vec![InputPart::Text { text: text.into() }],
        ..SubmitTurn::default()
    }
}

/// Before the computer is reached the chat already offers the chosen Agent,
/// without waking anything; the first turn wakes the computer, waits for its
/// Host and runs that Agent there; the turn's answer comes back as the
/// session's display.
#[test]
fn a_cloud_computers_cli_runs_on_its_host() {
    let cloud = Cloud::new(Some(2));
    let host = Arc::new(CloudHost::default());
    let (port, _temp) = port_on(&cloud, &host, "codex");

    let offered = port.capabilities();
    assert_eq!(offered.providers.len(), 1);
    assert_eq!(offered.providers[0].id, "codex");
    assert_eq!(
        *cloud.opened.lock().unwrap(),
        0,
        "nothing is woken to show the chat"
    );

    let run = port.submit(say("Fix the build")).unwrap();
    assert_eq!(*cloud.opened.lock().unwrap(), 1);
    let turns = host.turns.lock().unwrap().clone();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].provider_id.as_deref(), Some("codex"));
    assert_eq!(turns[0].prompt_text(), "Fix the build");

    let answered = |port: &CloudComputerSessionPort| {
        port.get_runs(&run.session_id).unwrap().iter().any(|run| {
            run.state == DurableRunState::Succeeded
                && run.assistant_text.contains("codex ran \"Fix the build\"")
        })
    };
    for _ in 0..500 {
        if answered(&port) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(answered(&port));
    // Reached once: the Host now answers with what it has.
    assert!(
        port.capabilities()
            .providers
            .iter()
            .any(|p| p.id == "codex")
    );
    assert_eq!(port.list_sessions(10).unwrap().len(), 1);
    assert_eq!(*cloud.opened.lock().unwrap(), 1);
}

/// The chosen Agent is the one that runs, whatever the turn named, and a
/// model chosen for the chat goes with it.
#[test]
fn the_chat_runs_the_agent_it_was_opened_with() {
    let cloud = Cloud::new(Some(0));
    let host = Arc::new(CloudHost::default());
    let (port, _temp) = port_on(&cloud, &host, "claude");
    port.choose(Some("claude-model".into()), Some("high".into()));
    let mut turn = say("hi");
    turn.provider_id = Some("codex".into());
    port.submit(turn).unwrap();
    let turns = host.turns.lock().unwrap().clone();
    assert_eq!(turns[0].provider_id.as_deref(), Some("claude"));
    assert_eq!(turns[0].model_id.as_deref(), Some("claude-model"));
    assert_eq!(turns[0].effort.as_deref(), Some("high"));
}

/// A cloud computer set up before Agents ran on it has no Host: the turn
/// says so (a new cloud computer is the way), instead of waiting forever.
#[test]
fn a_cloud_computer_without_a_host_says_so() {
    let cloud = Cloud::new(None);
    let host = Arc::new(CloudHost::default());
    let (port, _temp) = port_on(&cloud, &host, "codex");
    let error = port.submit(say("hi")).unwrap_err();
    assert_eq!(error.code, SessionPortErrorCode::Unavailable);
    assert_eq!(
        error.message,
        crate::localization::t("cloud.computer.noHost")
    );
    assert!(host.turns.lock().unwrap().is_empty());
}
