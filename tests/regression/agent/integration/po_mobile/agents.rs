use super::*;
use po_contracts::agent::contract::session_port::{
    AgentSessionPort, InputPart, ProviderCapability, SessionPortError, SessionPortErrorCode,
    SubmitTurn,
};
use po_client::cloud_access::account::model::ApiRequest;
use po_client::server_access::connections::ServerConnections;
use po_client::cloud_access::services::{Error as ServiceError, Transport};
use po_server_runtime::testing::DEVICE;
use po_server_runtime::testing::agent_peer::{Agent as TestAgent, fake_with_agent};
use serde_json::{Value, json};
use std::sync::Condvar;
use std::time::Instant;

/// The Cloud: the computer runs, its Server enrolled.
struct Cloud;
impl Transport for Cloud {
    fn request(&self, request: ApiRequest) -> Result<Value, ServiceError> {
        if request.path.ends_with("/personal-agent")
            || request.path.ends_with("/personal-agent/open")
        {
            return Ok(json!({"personal_agent": {
                "id": "wb-1", "state": "running", "host_device_id": DEVICE,
            }}));
        }
        Err(ServiceError::Status(404))
    }
}

/// The computer's Host: Codex signed in there, the others not.
struct TestCloudServer;
impl TestAgent for TestCloudServer {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![ProviderCapability {
            id: "codex".into(),
            display_name: "Codex".into(),
            icon_key: Some("codex".into()),
            models: vec!["gpt-5.4".into(), "gpt-5.3-codex".into()],
            ..ProviderCapability::default()
        }]
    }
    fn reply(&self, turn: SubmitTurn) -> Result<String, SessionPortError> {
        let provider = turn.provider_id.as_deref().unwrap_or_default();
        if provider != "codex"
            && !po_client::application::computers::cloud::is_built_in_agent(provider)
        {
            return Err(SessionPortError::new(
                SessionPortErrorCode::Unauthorized,
                "not signed in",
                false,
            ));
        }
        Ok(format!("{provider} ran {}", turn.prompt_text()))
    }
}

struct RecordingEvents {
    changed: Mutex<Vec<String>>,
    cond: Condvar,
}

impl RecordingEvents {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            changed: Mutex::new(Vec::new()),
            cond: Condvar::new(),
        })
    }

    fn wait_until(&self, timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        let mut guard = self.changed.lock().unwrap();
        while !pred() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let (next, _) = self
                .cond
                .wait_timeout(guard, remaining.min(Duration::from_millis(50)))
                .unwrap();
            guard = next;
        }
        true
    }
}

impl AgentsEvents for RecordingEvents {
    fn changed(&self, computer_id: String) {
        self.changed.lock().unwrap().push(computer_id);
        self.cond.notify_all();
    }
}

fn target() -> MachineTarget {
    MachineTarget::cloud("proj-1".into(), "proj-1")
}

fn agents_on_a_computer() -> (Arc<MobileAgents>, Arc<RecordingEvents>, tempfile::TempDir) {
    po_provider_catalog::install();
    let root_dir = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(root_dir.path()).unwrap();
    let access = Access {
        client: computers::Client::new(Arc::new(Cloud)),
        servers: ServerConnections::new(fake_with_agent(root, Arc::new(TestCloudServer))),
    };
    let core = AgentsCore::new(Pace::FAST);
    core.set_access_provider(Arc::new(move |_| Some(access.clone())));
    let events = RecordingEvents::new();
    (MobileAgents::isolated(core, events.clone(), "proj-1"), events, root_dir)
}

#[test]
fn choosing_a_cli_reaches_its_computer_and_lists_the_servers_models() {
    let (agents, events, _root) = agents_on_a_computer();
    agents.select_agent(target(), Some("codex".into()), None, None);
    let ready = events.wait_until(Duration::from_secs(20), || {
        let info = agents.computer_info(target(), "Studio".into()).unwrap();
        info.clis.iter().any(|c| c.id == "codex" && c.logged_in)
    });
    assert!(ready, "Codex never became ready");

    let info = agents.computer_info(target(), "Studio".into()).unwrap();
    assert!(info.vm_running);
    assert!(!info.busy);
    assert_eq!(info.selected_cli.as_deref(), Some("codex"));
    assert!(info.status.is_none(), "a ready CLI has no status row");
    let ids: Vec<&str> = info.clis.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, vec!["codex", "claude", "copilot"]);
    let codex = info.clis.iter().find(|c| c.id == "codex").unwrap();
    assert_eq!(codex.models.len(), 2);
    assert_eq!(codex.selected_model.as_deref(), Some("gpt-5.4"));
    let claude = info.clis.iter().find(|c| c.id == "claude").unwrap();
    assert!(!claude.logged_in);

    // Choosing another model shows at once.
    agents.select_agent(
        target(),
        Some("codex".into()),
        Some("gpt-5.3-codex".into()),
        None,
    );
    let info = agents.computer_info(target(), "Studio".into()).unwrap();
    let codex = info.clis.iter().find(|c| c.id == "codex").unwrap();
    assert_eq!(codex.selected_model.as_deref(), Some("gpt-5.3-codex"));
    agents.leave();
}

#[test]
fn a_cli_not_signed_in_there_says_to_sign_in_from_a_computer() {
    let (agents, events, _root) = agents_on_a_computer();
    agents.select_agent(target(), Some("copilot".into()), None, None);
    let waiting = events.wait_until(Duration::from_secs(20), || {
        let info = agents.computer_info(target(), "Studio".into()).unwrap();
        info.status
            .as_ref()
            .is_some_and(|s| s.tone == AgentStatusTone::Waiting)
    });
    assert!(waiting, "no sign-in row");
    let status = agents
        .computer_info(target(), "Studio".into()).unwrap()
        .status
        .unwrap();
    assert_eq!(status.cli_id, "copilot");
    assert_eq!(
        status.hint.as_deref(),
        Some(
            tf(
                "cloud.computer.signInOnComputer",
                &[
                    ("agent", Arg::Text(agent_label("github-copilot"))),
                    ("computer", Arg::Text("Studio".into())),
                    ("account", Arg::Text(account_name("github-copilot"))),
                ],
            )
            .as_str()
        )
    );
    assert!(status.can_retry);

    // Retry asks the computer's Server again: still not signed in there.
    agents.retry(target(), "copilot".into());
    let asked = events.wait_until(Duration::from_secs(20), || {
        let info = agents.computer_info(target(), "Studio".into()).unwrap();
        !info.busy && info.status.is_some()
    });
    assert!(asked);
    agents.leave();
}

#[test]
fn a_chat_runs_on_the_computers_server_and_a_refused_turn_asks_for_the_sign_in() {
    let (agents, events, _root) = agents_on_a_computer();
    let choice = |agent: &str| AgentChoice {
        agent: agent.into(),
        model: None,
        effort: None,
    };
    let turn = |id: &str| SubmitTurn {
        request_id: id.into(),
        parts: vec![InputPart::Text {
            text: "hello".into(),
        }],
        ..SubmitTurn::default()
    };

    let codex = agents
        .core
        .computer_port("proj-1", choice("codex"))
        .unwrap();
    let run = codex.submit(turn("turn-1")).expect("Codex runs there");
    assert_eq!(run.provider_id.as_deref(), Some("codex"));

    let claude = agents
        .core
        .computer_port("proj-1", choice("claude"))
        .unwrap();
    let refused = claude
        .submit(turn("turn-2"))
        .expect_err("not signed in there");
    assert_eq!(refused.code, SessionPortErrorCode::Unauthorized);
    assert!(events.wait_until(Duration::from_secs(5), || {
        agents
            .core
            .agents
            .lock()
            .unwrap()
            .readiness("proj-1", "claude")
            == Readiness::NeedsSignIn
    }));
    agents.leave();
}

#[test]
fn a_chat_says_how_reaching_its_computer_goes() {
    let (agents, _events, _root) = agents_on_a_computer();
    let phases = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let heard = phases.clone();
    let port = agents
        .core
        .computer_port_with(
            "proj-1",
            AgentChoice {
                agent: "codex".into(),
                model: None,
                effort: None,
            },
            Arc::new(move |phase: Option<&str>| {
                heard.lock().unwrap().push(phase.map(str::to_owned))
            }),
        )
        .unwrap();
    port.submit(SubmitTurn {
        request_id: "turn-1".into(),
        parts: vec![InputPart::Text {
            text: "hello".into(),
        }],
        ..SubmitTurn::default()
    })
    .expect("Codex runs there");
    let phases = phases.lock().unwrap().clone();
    assert!(
        phases.contains(&Some(
            po_client::application::computers::cloud::SERVER_PHASE.to_owned()
        )),
        "got {phases:?}"
    );
    assert_eq!(phases.last(), Some(&None), "done reaching: got {phases:?}");
    agents.leave();
}

#[test]
fn debug_demo_agents_shows_menu_waking_and_sign_in_states() {
    let events = RecordingEvents::new();
    let menu = debug_demo_agents("menu".into(), "demo".into(), events.clone());
    let info = menu.computer_info(MachineTarget::cloud("demo".into(), "demo"), "Studio (Demo)".into()).unwrap();
    assert_eq!(info.selected_cli.as_deref(), Some("codex"));
    assert!(info.status.is_none());
    let codex = info.clis.iter().find(|c| c.id == "codex").unwrap();
    assert!(codex.logged_in);
    assert_eq!(codex.models.len(), 2);
    assert!(
        !info
            .clis
            .iter()
            .find(|c| c.id == "copilot")
            .unwrap()
            .logged_in
    );
    menu.leave();

    let waking = debug_demo_agents("waking".into(), "demo".into(), events.clone());
    let status = waking
        .computer_info(MachineTarget::cloud("demo".into(), "demo"), "Studio (Demo)".into()).unwrap()
        .status
        .expect("a waking row");
    assert_eq!(status.tone, AgentStatusTone::Busy);
    waking.leave();

    let needs = debug_demo_agents("needs".into(), "demo".into(), events);
    let status = needs
        .computer_info(MachineTarget::cloud("demo".into(), "demo"), "Studio (Demo)".into()).unwrap()
        .status
        .expect("a sign-in row");
    assert_eq!(status.tone, AgentStatusTone::Waiting);
    assert!(status.hint.is_some());
    needs.leave();
}

#[test]
fn built_in_agent_chat_runs_on_server_and_lists_sessions_without_hub() {
    use po_client::application::computers::cloud::built_in_agent;

    let (agents, events, _root) = agents_on_a_computer();
    let built_in = built_in_agent();
    let port = agents
        .core
        .computer_port(
            "proj-1",
            AgentChoice {
                agent: built_in.clone(),
                model: None,
                effort: None,
            },
        )
        .unwrap();
    let run = port
        .submit(SubmitTurn {
            request_id: "built-in-turn-1".into(),
            parts: vec![InputPart::Text {
                text: "check workspace".into(),
            }],
            ..SubmitTurn::default()
        })
        .expect("built-in Agent runs on the cloud computer Server");
    assert_eq!(run.provider_id.as_deref(), Some(built_in.as_str()));
    assert!(run.assistant_text.contains("check workspace"));

    // Probe refreshes chats from Server and projects built-in + CLI chats alike.
    agents.probe_status(target());
    assert!(events.wait_until(Duration::from_secs(20), || {
        !agents.core.chats("proj-1").is_empty()
    }));
    let infos: Vec<_> = agents
        .core
        .chats("proj-1")
        .iter()
        .filter_map(|chat| crate::places::server_session_info("proj-1", chat))
        .collect();
    assert!(
        infos
            .iter()
            .any(|s| s.id == run.session_id && s.agent_id == "puppy"),
        "Host session list must expose built-in Agent chats on mobile: {infos:?}"
    );
    agents.leave();
}

#[test]
fn sleeping_cloud_computer_lists_sessions_and_reads_transcript_without_waking() {
    use po_contracts::agent::contract::session_port::FollowedDisplay;
    po_provider_catalog::install();

    struct SleepingHistoryCloud {
        opened: Mutex<usize>,
    }
    impl Transport for SleepingHistoryCloud {
        fn request(&self, request: ApiRequest) -> Result<Value, ServiceError> {
            if request.path.ends_with("/personal-agent/open") {
                *self.opened.lock().unwrap() += 1;
                return Ok(json!({"personal_agent": {
                    "id": "wb-1", "state": "running", "host_device_id": DEVICE,
                }}));
            }
            if request.path.ends_with("/personal-agent") {
                return Ok(json!({"personal_agent": {
                    "id": "wb-1", "state": "paused", "host_device_id": DEVICE,
                }}));
            }
            if request.path == format!("/hosts/devices/{DEVICE}/chat-history/sessions") {
                return Ok(json!({
                    "sessions": [{
                        "id": "sess-mobile-sleep",
                        "workspace_root": "/workspace",
                        "provider_id": "codex",
                        "title": "Mobile sleeping chat",
                        "last_state": "completed",
                        "last_sequence": 2,
                        "created_at": "2026-12-11T00:00:00Z",
                        "updated_at": "2026-12-11T00:02:00Z"
                    }]
                }));
            }
            if request.path
                == format!("/hosts/devices/{DEVICE}/chat-history/sessions/sess-mobile-sleep/events")
            {
                return Ok(json!({
                    "session": {
                        "id": "sess-mobile-sleep",
                        "workspace_root": "/workspace",
                        "provider_id": "codex",
                        "title": "Mobile sleeping chat",
                        "last_state": "completed",
                        "last_sequence": 2,
                        "created_at": "2026-12-11T00:00:00Z",
                        "updated_at": "2026-12-11T00:02:00Z"
                    },
                    "events": [
                        {
                            "sequence": 1,
                            "schema_version": 1,
                            "kind": "turn.started",
                            "turn_id": "t1",
                            "emitted_at": "2026-12-11T00:00:01Z",
                            "envelope": {"type": "turn.started", "turnId": "t1", "payload": {"prompt": "Hello from phone"}}
                        },
                        {
                            "sequence": 2,
                            "schema_version": 1,
                            "kind": "assistant.completed",
                            "turn_id": "t1",
                            "item_id": "a1",
                            "emitted_at": "2026-12-11T00:00:02Z",
                            "envelope": {"type": "assistant.completed", "turnId": "t1", "itemId": "a1", "payload": {"text": "Sleeping reply from DB"}}
                        }
                    ],
                    "last_sequence": 2
                }));
            }
            Err(ServiceError::Status(404))
        }
    }

    let cloud = Arc::new(SleepingHistoryCloud {
        opened: Mutex::new(0),
    });
    let root_dir = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(root_dir.path()).unwrap();
    let access = Access {
        client: computers::Client::new(cloud.clone()),
        servers: ServerConnections::new(fake_with_agent(root, Arc::new(TestCloudServer))),
    };
    let core = AgentsCore::new(Pace::FAST);
    core.set_access_provider(Arc::new(move |_| Some(access.clone())));
    let events = RecordingEvents::new();
    let agents = MobileAgents::isolated(core, events.clone(), "proj-1");

    agents.probe_status(target());
    assert!(events.wait_until(Duration::from_secs(10), || {
        !agents.core.chats("proj-1").is_empty()
    }));
    assert_eq!(
        *cloud.opened.lock().unwrap(),
        0,
        "mobile probe must not wake"
    );
    let chats = agents.core.chats("proj-1");
    assert_eq!(chats[0].id, "sess-mobile-sleep");

    let port = agents
        .core
        .computer_port(
            "proj-1",
            AgentChoice {
                agent: "codex".into(),
                model: None,
                effort: None,
            },
        )
        .unwrap();
    let read = port.read_display(Some("sess-mobile-sleep"), 0).unwrap();
    let mut followed = FollowedDisplay::default();
    assert!(
        followed.apply(read),
        "mobile read_display must populate display"
    );
    let text = format!("{:?}", followed.display.display());
    assert!(text.contains("Hello from phone"));
    assert!(text.contains("Sleeping reply from DB"));
    assert_eq!(
        *cloud.opened.lock().unwrap(),
        0,
        "mobile read_display on sleeping cloud computer must not wake"
    );
    agents.leave();
}

#[test]
fn a_retry_is_bound_to_the_selected_cli_and_only_none_selects_the_hosted_agent() {
    let (agents, events, _root) = agents_on_a_computer();

    let wait_for_change = |events: &RecordingEvents, before: usize| -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut guard = events.changed.lock().unwrap();
        while guard.iter().filter(|id| id.as_str() == "proj-1").count() <= before {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let (next, _) = events
                .cond
                .wait_timeout(guard, remaining.min(Duration::from_millis(50)))
                .unwrap();
            guard = next;
        }
        true
    };
    let count = |events: &RecordingEvents| -> usize {
        events
            .changed
            .lock()
            .unwrap()
            .iter()
            .filter(|id| id.as_str() == "proj-1")
            .count()
    };

    agents.select_agent(target(), Some("claude".into()), None, None);
    assert!(events.wait_until(Duration::from_secs(10), || {
        let info = agents.computer_info(target(), "Studio".into()).unwrap();
        !info.busy
            && info
                .status
                .as_ref()
                .is_some_and(|s| s.tone == AgentStatusTone::Waiting)
    }));
    let before = count(&events);
    assert!(agents.retry(target(), "claude".into()));
    assert!(wait_for_change(&events, before));
    assert!(events.wait_until(Duration::from_secs(10), || {
        let info = agents.computer_info(target(), "Studio".into()).unwrap();
        !info.busy
            && info
                .status
                .as_ref()
                .is_some_and(|s| s.tone == AgentStatusTone::Waiting)
    }));

    let previous = agents.computer_info(target(), "Studio".into()).unwrap();
    assert!(previous.status.as_ref().unwrap().can_retry);
    assert!(!agents.select_agent(target(), Some("unknown-cli".into()), None, None));
    agents.retry(target(), "unknown-cli".into());
    assert_eq!(agents.computer_info(target(), "Studio".into()).unwrap(), previous);

    // A late Retry for Claude must not refresh the newly selected Codex.
    agents.select_agent(target(), Some("codex".into()), None, None);
    let ready = agents.computer_info(target(), "Studio".into()).unwrap();
    assert_eq!(ready.selected_cli.as_deref(), Some("codex"));
    assert!(ready.status.is_none());
    assert!(!agents.retry(target(), "claude".into()));
    assert!(!agents.retry(target(), "codex".into()));
    assert_eq!(agents.computer_info(target(), "Studio".into()).unwrap(), ready);

    // Selecting None switches back to the hosted PuppyOne Agent.
    agents.select_agent(target(), None, None, None);
    let info = agents.computer_info(target(), "Studio".into()).unwrap();
    assert_eq!(info.selected_cli, None);
    assert!(info.status.is_none());

    agents.leave();
}
