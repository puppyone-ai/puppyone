//! A chat with a CLI on the person's cloud computer, end to end in memory:
//! the Cloud answers the computer's status, its Server serves Channel 1 over a
//! real `russh` loopback, and the port wakes the computer, finds its Server and
//! runs the chosen Agent there.
use super::*;
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRunState, InputPart, ProviderCapability, RunSource, SessionPortError,
    SessionPortErrorCode, SubmitTurn,
};
use crate::cloud_access::account::model::ApiRequest;
use crate::cloud_access::computers::Client;
use crate::cloud_access::services::{self, Error};
use po_server_runtime::testing::agent_peer::{Agent as TestAgent, fake_with_agent};
use crate::server_access::connections::ServerConnections;
use po_server_runtime::testing::DEVICE;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, Once};

fn ensure_test_catalog() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        use crate::agent::contract::provider_catalog::{
            CloudCliMeta, ProviderBillingMode, ProviderCapabilities, ProviderId, ProviderSpec,
            register_provider,
        };
        use std::borrow::Cow;
        for spec in [
            ProviderSpec {
                id: ProviderId::new("puppyone-agent"),
                display_name: Cow::Borrowed("PuppyOne Agent"),
                icon_key: Cow::Borrowed("puppyone-agent"),
                billing: ProviderBillingMode::ManagedBilled,
                aliases: Cow::Borrowed(&[Cow::Borrowed("built-in-agent"), Cow::Borrowed("cloud-pi")]),
                capabilities: ProviderCapabilities {
                    chat: true,
                    cloud: true,
                    history_import: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            ProviderSpec {
                id: ProviderId::new("codex"),
                display_name: Cow::Borrowed("Codex"),
                icon_key: Cow::Borrowed("codex"),
                billing: ProviderBillingMode::BringOwn,
                aliases: Cow::Borrowed(&[Cow::Borrowed("Codex")]),
                capabilities: ProviderCapabilities {
                    chat: true,
                    terminal: true,
                    cloud: true,
                    ..Default::default()
                },
                cloud: Some(CloudCliMeta {
                    account_name: Cow::Borrowed("ChatGPT"),
                    plan_name: Cow::Borrowed("ChatGPT"),
                    prefers_device_code: false,
                    cloud_sort_order: 0,
                }),
                ..Default::default()
            },
            ProviderSpec {
                id: ProviderId::new("claude"),
                display_name: Cow::Borrowed("Claude Code"),
                icon_key: Cow::Borrowed("claude"),
                billing: ProviderBillingMode::BringOwn,
                aliases: Cow::Borrowed(&[Cow::Borrowed("claude-code")]),
                capabilities: ProviderCapabilities {
                    chat: true,
                    terminal: true,
                    cloud: true,
                    ..Default::default()
                },
                cloud: Some(CloudCliMeta {
                    account_name: Cow::Borrowed("Claude"),
                    plan_name: Cow::Borrowed("Claude"),
                    prefers_device_code: false,
                    cloud_sort_order: 1,
                }),
                ..Default::default()
            },
            ProviderSpec {
                id: ProviderId::new("github-copilot"),
                display_name: Cow::Borrowed("GitHub Copilot"),
                icon_key: Cow::Borrowed("github-copilot"),
                billing: ProviderBillingMode::BringOwn,
                aliases: Cow::Borrowed(&[Cow::Borrowed("copilot"), Cow::Borrowed("Copilot")]),
                capabilities: ProviderCapabilities {
                    cloud: true,
                    ..Default::default()
                },
                cloud: Some(CloudCliMeta {
                    account_name: Cow::Borrowed("GitHub"),
                    plan_name: Cow::Borrowed("GitHub Copilot"),
                    prefers_device_code: true,
                    cloud_sort_order: 2,
                }),
                ..Default::default()
            },
        ] {
            register_provider(spec);
        }
    });
}

/// The Cloud's answers about the person's cloud computer: asleep until it
/// is opened, then running; its Server enrolls after `enrolls_after` reads.
struct Cloud {
    running: Mutex<bool>,
    reads: Mutex<usize>,
    enrolls_after: Option<usize>,
    opened: Mutex<usize>,
}

impl Cloud {
    fn new(enrolls_after: Option<usize>) -> Arc<Self> {
        ensure_test_catalog();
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

/// The cloud computer's Host: Claude Code and Codex signed in, GitHub Copilot
/// not; each turn answers with the Agent and model it ran.
#[derive(Default)]
struct TestCloudServer {
    probes: Mutex<usize>,
    turns: Mutex<Vec<SubmitTurn>>,
}

impl TestAgent for TestCloudServer {
    fn providers(&self) -> Vec<ProviderCapability> {
        *self.probes.lock().unwrap() += 1;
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

    fn reply(&self, turn: SubmitTurn) -> Result<String, SessionPortError> {
        // GitHub Copilot is installed but nobody signed it in here.
        if turn.provider_id.as_deref() == Some("copilot") {
            return Err(SessionPortError::new(
                SessionPortErrorCode::Unauthorized,
                "Sign in to GitHub Copilot, then try again.",
                false,
            ));
        }
        let answer = format!(
            "{} ran {:?}",
            turn.provider_id.clone().unwrap_or_default(),
            turn.prompt_text()
        );
        self.turns.lock().unwrap().push(turn);
        Ok(answer)
    }
}

/// A cloud computer's Server, listed as the Cloud lists one: addressed by its
/// project, enrolled under [`DEVICE`].
fn cloud_server(
    root: std::path::PathBuf,
    host: Arc<dyn TestAgent>,
) -> Arc<po_server_runtime::testing::Fake> {
    let fake = fake_with_agent(root, host);
    *fake.address.lock().unwrap() = Some(format!("vm:{}", uuid::Uuid::from_u128(1)));
    fake
}

fn port_on(
    cloud: &Arc<Cloud>,
    host: &Arc<TestCloudServer>,
    agent: &str,
) -> (CloudComputerSessionPort, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let servers = ServerConnections::new(cloud_server(root, host.clone()));
    let client = Client::new(cloud.clone());
    let reach: Reach = {
        let servers = servers.clone();
        Arc::new(move || reach(&client, &servers, "proj-1", Pace::FAST))
    };
    let port = CloudComputerSessionPort::new(
        servers,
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
/// Server and runs that Agent there; the turn's answer comes back as the
/// session's display.
#[test]
fn a_cloud_computers_cli_runs_on_its_server() {
    let cloud = Cloud::new(Some(2));
    let host = Arc::new(TestCloudServer::default());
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
    assert_eq!(*host.probes.lock().unwrap(), 0, "a first cloud turn must not run inventory");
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
    // Reaching the Server preserves the selected product without inventory discovery.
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
    let host = Arc::new(TestCloudServer::default());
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

#[test]
fn a_cloud_follow_up_is_verified_against_the_woken_server_before_sending() {
    let cloud = Cloud::new(Some(0));
    let host = Arc::new(TestCloudServer::default());
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let servers = ServerConnections::new(cloud_server(root, host.clone()));
    let reach_host: Reach = {
        let client = Client::new(cloud);
        let servers = servers.clone();
        Arc::new(move || reach(&client, &servers, "proj-1", Pace::FAST))
    };
    let reopen = |agent: &str| {
        CloudComputerSessionPort::new(
            servers.clone(),
            reach_host.clone(),
            AgentChoice {
                agent: agent.into(),
                ..Default::default()
            },
        )
    };
    let run = reopen("codex").submit(say("original")).unwrap();
    let next = || SubmitTurn {
        session_id: Some(run.session_id.clone()),
        ..say("next")
    };
    let wrong = reopen("claude");
    assert_eq!(
        wrong.submit(next()).unwrap_err().code,
        SessionPortErrorCode::Conflict
    );
    let state = wrong.status(Some(&run.session_id));
    assert!(state.diagnostic.is_some_and(|d| d.blocking && d.retryable));
    assert_eq!(
        wrong.retry().unwrap_err().code,
        SessionPortErrorCode::Conflict
    );
    assert_eq!(host.turns.lock().unwrap().len(), 1);
    let original = reopen("codex");
    let receipt = original.submit(next()).unwrap();
    assert_eq!(receipt.session_id, run.session_id);
    assert_eq!(receipt.provider_id.as_deref(), Some("codex"));
    assert_eq!(host.turns.lock().unwrap().len(), 2);
}

/// A cloud computer set up before Agents ran on it has no Server: the turn
/// says so (a new cloud computer is the way), instead of waiting forever.
#[test]
fn a_cloud_computer_without_a_server_says_so() {
    let cloud = Cloud::new(None);
    let host = Arc::new(TestCloudServer::default());
    let (port, _temp) = port_on(&cloud, &host, "codex");
    let error = port.submit(say("hi")).unwrap_err();
    assert_eq!(error.code, SessionPortErrorCode::Unavailable);
    assert_eq!(
        error.message,
        crate::localization::t("cloud.computer.noHost")
    );
    assert!(host.turns.lock().unwrap().is_empty());
}

fn access_on(cloud: &Arc<Cloud>, host: &Arc<TestCloudServer>) -> (Access, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let servers = ServerConnections::new(cloud_server(root, host.clone()));
    (
        Access {
            client: Client::new(cloud.clone()),
            servers,
        },
        temp,
    )
}

/// Runs a step's jobs (and the ones they ask for) the way an app does, off
/// its UI thread; hands back the sign-in it asks to open, if any.
fn drive(agents: &mut ComputerAgents, step: Step, access: &Access) -> Option<SignIn> {
    let mut sign_in = step.sign_in;
    for job in step.jobs {
        let done = std::thread::spawn(move || job.run()).join().unwrap();
        let next = agents.finish(done, Some(access.clone()));
        sign_in = drive(agents, next, access).or(sign_in);
    }
    sign_in
}

/// Choosing one of the computer's CLIs gets the computer ready: it is woken,
/// its Server found and asked which Agents it runs. The ones signed in there
/// are ready with their models; one it does not run needs signing in.
#[test]
fn choosing_a_cli_gets_its_computer_ready() {
    crate::localization::set_current("en");
    let cloud = Cloud::new(Some(1));
    let host = Arc::new(TestCloudServer::default());
    let (access, _temp) = access_on(&cloud, &host);
    let mut agents = ComputerAgents::new(Pace::FAST);

    let step = agents.select_agent("proj-1", Some("codex".into()), Some(access.clone()));
    assert_eq!(agents.readiness("proj-1", "codex"), Readiness::Preparing);
    let row = status_row(&agents, "proj-1", "Studio", true).unwrap();
    assert_eq!(row.tone, StatusTone::Busy);
    assert_eq!(row.text, "Getting Codex ready on Studio");
    assert_eq!(
        row.hint.as_deref(),
        Some("Your message sends when it's ready")
    );

    assert_eq!(drive(&mut agents, step, &access), None);
    assert_eq!(*cloud.opened.lock().unwrap(), 1);
    assert_eq!(agents.readiness("proj-1", "codex"), Readiness::Ready);
    assert_eq!(
        agents.readiness("proj-1", "copilot"),
        Readiness::NeedsSignIn
    );
    assert_eq!(status_row(&agents, "proj-1", "Studio", false), None);
    let choice = agents.active_selection("proj-1").unwrap();
    assert_eq!(choice.agent, "codex");
    assert_eq!(choice.model.as_deref(), Some("codex-model"));

    // Its chats live on its Host: none yet.
    assert!(agents.project("proj-1").unwrap().chats.is_empty());
    // Once reached, choosing another of its CLIs wakes nothing again.
    let step = agents.select_agent("proj-1", Some("claude".into()), Some(access.clone()));
    assert!(step.jobs.is_empty());
    // The hosted PuppyOne Agent needs nothing of the computer.
    let step = agents.select_agent("proj-1", None, Some(access));
    assert!(step.jobs.is_empty());
    assert_eq!(status_row(&agents, "proj-1", "Studio", false), None);
}

/// Signing a CLI in opens its own sign-in in a terminal on the computer's
/// Server (once the computer is reached); when that terminal ends, the Server is
/// asked again.
#[test]
fn a_cli_signs_in_in_a_terminal_on_its_computer() {
    crate::localization::set_current("en");
    let cloud = Cloud::new(Some(0));
    let host = Arc::new(TestCloudServer::default());
    let (access, _temp) = access_on(&cloud, &host);
    let mut agents = ComputerAgents::new(Pace::FAST);

    let step = agents.request_sign_in("proj-1", "copilot", Some(access.clone()));
    assert_eq!(
        step.sign_in, None,
        "nothing to open before the computer answers"
    );
    let row = status_row_for(&agents, "proj-1", "copilot", "Studio", false).unwrap();
    assert_eq!(
        row.hint.as_deref(),
        Some("Sign-in opens in a terminal when it’s ready")
    );

    let sign_in = drive(&mut agents, step, &access).expect("the sign-in opens");
    assert_eq!(sign_in.agent, "github-copilot");
    assert_eq!(sign_in.launcher, "github-copilot --sign-in");
    assert!(sign_in.endpoint.device_id.starts_with("vm:"));
    assert_eq!(agents.readiness("proj-1", "copilot"), Readiness::SigningIn);
    let row = status_row_for(&agents, "proj-1", "copilot", "Studio", false).unwrap();
    assert_eq!(row.tone, StatusTone::Waiting);
    assert_eq!(row.actions, vec![StatusAction::CheckAgain]);

    // Asked again once reached: the terminal opens at once.
    let again = agents.request_sign_in("proj-1", "copilot", Some(access.clone()));
    assert!(again.jobs.is_empty());
    assert_eq!(
        again.sign_in.map(|s| s.launcher).as_deref(),
        Some("github-copilot --sign-in")
    );

    let step = agents.sign_in_ended("proj-1", "copilot", Some(access.clone()));
    assert_eq!(agents.readiness("proj-1", "copilot"), Readiness::Preparing);
    assert_eq!(drive(&mut agents, step, &access), None);
    assert_eq!(agents.readiness("proj-1", "codex"), Readiness::Ready);
    // A chat run there since is listed the next time the computer answers.
    let port = CloudComputerSessionPort::new(
        access.servers.clone(),
        {
            let access = access.clone();
            Arc::new(move || reach(&access.client, &access.servers, "proj-1", Pace::FAST))
        },
        AgentChoice {
            agent: "codex".into(),
            model: None,
            effort: None,
        },
    );
    let run = port.submit(say("hello")).unwrap();
    let step = agents.check_again("proj-1", Some(access.clone()));
    drive(&mut agents, step, &access);
    let chats = &agents.project("proj-1").unwrap().chats;
    assert!(chats.iter().any(|c| c.id == run.session_id), "{chats:?}");
}

/// A turn of a CLI nobody signed in on the computer comes back refused by
/// its Host: the chat says so and the apps offer the sign-in there.
#[test]
fn a_turn_of_a_cli_not_signed_in_asks_for_its_sign_in() {
    crate::localization::set_current("en");
    let cloud = Cloud::new(Some(0));
    let host = Arc::new(TestCloudServer::default());
    let (port, _temp) = port_on(&cloud, &host, "copilot");
    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let port = port.on_signed_out({
        let told = told.clone();
        Arc::new(move |agent: &str| told.lock().unwrap().push(agent.to_owned()))
    });
    let error = port.submit(say("hi")).unwrap_err();
    assert_eq!(error.code, SessionPortErrorCode::Unauthorized);
    assert_eq!(
        error.message,
        "GitHub Copilot isn’t signed in on this cloud computer yet. Sign in there, then send again."
    );
    assert_eq!(*told.lock().unwrap(), vec!["copilot".to_owned()]);

    let mut agents = ComputerAgents::new(Pace::FAST);
    let _ = agents.select_agent("proj-1", Some("copilot".into()), None);
    agents.signed_out("proj-1", "copilot");
    let row = status_row(&agents, "proj-1", "Studio", false).unwrap();
    assert_eq!(
        row.text,
        "Sign in to GitHub once to use GitHub Copilot on Studio"
    );
    assert_eq!(
        row.actions,
        vec![
            StatusAction::SignIn {
                label: "Sign in to GitHub".into()
            },
            StatusAction::CheckAgain
        ]
    );
}

/// A computer set up before Agents ran on it has no Server: the row says a new
/// cloud computer is the way, and choosing again does not wait again.
#[test]
fn a_computer_without_a_server_is_said_once() {
    crate::localization::set_current("en");
    let cloud = Cloud::new(None);
    let host = Arc::new(TestCloudServer::default());
    let (access, _temp) = access_on(&cloud, &host);
    let mut agents = ComputerAgents::new(Pace::FAST);
    let step = agents.select_agent("proj-1", Some("codex".into()), Some(access.clone()));
    drive(&mut agents, step, &access);
    assert_eq!(agents.readiness("proj-1", "codex"), Readiness::NoServer);
    let row = status_row(&agents, "proj-1", "Studio", false).unwrap();
    assert_eq!(row.tone, StatusTone::Failed);
    assert_eq!(row.text, crate::localization::t("cloud.computer.noHost"));
    let step = agents.select_agent("proj-1", Some("claude".into()), Some(access.clone()));
    assert!(step.jobs.is_empty());
    // Check again asks once more (a new computer may have enrolled since).
    let step = agents.check_again("proj-1", Some(access));
    assert_eq!(step.jobs.len(), 1);
}

/// Opening the picker reads whether the computer runs, without waking it:
/// an asleep computer stays asleep until a CLI is chosen.
#[test]
fn reading_the_computer_wakes_nothing() {
    let cloud = Cloud::new(Some(0));
    let host = Arc::new(TestCloudServer::default());
    let (access, _temp) = access_on(&cloud, &host);
    let mut agents = ComputerAgents::new(Pace::FAST);
    let step = agents.probe_status("proj-1", Some(access.clone()));
    assert_eq!(step.jobs.len(), 1);
    drive(&mut agents, step, &access);
    assert_eq!(*cloud.opened.lock().unwrap(), 0);
    assert!(matches!(&agents.project("proj-1").unwrap().state,
        ComputerState::Observed(row) if row.power == ComputeStatus::Asleep));
    assert!(agents.probe_status("proj-1", Some(access)).jobs.is_empty());
}

#[test]
fn history_and_discovery_agree_without_ever_opening_compute() {
    struct Fixture(Value);
    impl services::Transport for Fixture {
        fn request(&self, request: ApiRequest) -> services::Result<Value> {
            assert_eq!(request.method.as_str(), "GET", "{}", request.path);
            if request.path.ends_with("/personal-agent") {
                return Ok(json!({"personal_agent": self.0}));
            }
            assert!(request.path.ends_with("/catalog"));
            Ok(json!({"agents":[]}))
        }
    }
    let cloud = Cloud::new(None);
    let (mut access, _temp) = access_on(&cloud, &Arc::new(TestCloudServer::default()));
    for (row, power, code) in [
        (Value::Null, ComputeStatus::NotCreated, None),
        (
            json!({"id":"w","state":"paused"}),
            ComputeStatus::Asleep,
            None,
        ),
        (
            json!({"id":"w","state":"paused","operation":{"error":"workbench_hours_exhausted"}}),
            ComputeStatus::Asleep,
            Some("workspace-hours-exhausted"),
        ),
        (
            json!({"id":"w","state":"retained","operation":{"error":"workbench_plan_required"}}),
            ComputeStatus::Retained,
            Some("workspace-plan-required"),
        ),
        (
            json!({"id":"w","state":"resuming","operation":{"pending":true,"phase":"connecting"}}),
            ComputeStatus::Waking,
            None,
        ),
        (
            json!({"id":"w","state":"running","host_workbench_id":"other"}),
            ComputeStatus::Running,
            None,
        ),
        (
            json!({"id":"w","state":"pausing"}),
            ComputeStatus::Pausing,
            None,
        ),
        (
            json!({"id":"w","state":"resuming","operation":{"pending":true,"deadline":"2001-01-01T00:00:00Z"}}),
            ComputeStatus::Unknown,
            Some("workspace-start-timeout"),
        ),
        (
            json!({"id":"w","state":"starting","operation":{"error":"workbench_billing_pending","retryable":true}}),
            ComputeStatus::Unknown,
            Some("workspace-billing-pending"),
        ),
        (
            json!({"id":"w","state":"running","project_id":"wrong"}),
            ComputeStatus::Unknown,
            Some("workspace-open-failed"),
        ),
    ] {
        access.client = Client::new(Arc::new(Fixture(row)));
        let history = list_sessions(&access.client, "proj-1");
        assert_eq!(history.compute, power);
        assert_eq!(history.observation.failure.map(|f| f.code), code);
        let mut agents = ComputerAgents::new(Pace::FAST);
        let step = agents.probe_status("proj-1", Some(access.clone()));
        drive(&mut agents, step, &access);
        assert_eq!(
            agents.project("proj-1").unwrap().state,
            ComputerState::Observed(history.observation)
        );
    }
}

#[test]
fn pending_operations_get_only_bounded_status_reads_and_stop_on_removal() {
    struct Pending(Mutex<usize>);
    impl services::Transport for Pending {
        fn request(&self, request: ApiRequest) -> services::Result<Value> {
            assert_eq!(request.method.as_str(), "GET");
            if request.path.ends_with("/catalog") {
                return Ok(json!({"agents":[]}));
            }
            assert!(request.path.ends_with("/personal-agent"));
            let mut reads = self.0.lock().unwrap();
            *reads += 1;
            let row = if *reads == 2 {
                json!({"id":"wb","state":"running"})
            } else {
                json!({"id":"wb","state":"resuming","generation":"v2",
                    "operation":{"id":"op-1","pending":true,"phase":"starting"}})
            };
            Ok(json!({"personal_agent":row}))
        }
    }
    let (mut access, _temp) = access_on(&Cloud::new(None), &Arc::new(TestCloudServer::default()));
    let pending = Arc::new(Pending(Mutex::new(0)));
    access.client = Client::new(pending.clone());
    let mut agents = ComputerAgents::new(Pace::FAST);
    let probe = |agents: &mut ComputerAgents, project: &str| {
        let first = agents
            .probe_status(project, Some(access.clone()))
            .jobs
            .remove(0);
        assert!(!agents.project(project).unwrap().is_reaching());
        agents.finish(first.run(), Some(access.clone()))
    };
    let watch = probe(&mut agents, "p").observe.unwrap();
    assert!(
        matches!(&agents.project("p").unwrap().state, ComputerState::Observed(row)
        if row.operation_id.as_deref() == Some("op-1") && row.generation.as_deref() == Some("v2"))
    );
    let job = agents.observe(watch, Some(access.clone())).jobs.remove(0);
    assert!(
        agents
            .finish(job.run(), Some(access.clone()))
            .observe
            .is_none()
    );
    let observed = agents.project("p");
    assert_eq!(
        resolve_presence(WorkspaceState::Idle, observed, Some(false), false),
        Presence::Running
    );
    assert_eq!(
        resolve_presence(WorkspaceState::Idle, observed, Some(true), false),
        Presence::Online
    );
    let stale = probe(&mut agents, "old").observe.unwrap();
    agents.forget("old");
    assert!(agents.observe(stale, Some(access.clone())).jobs.is_empty());
    let mut timed_out = ComputerAgents::new(Pace {
        wake_timeout: std::time::Duration::ZERO,
        ..Pace::FAST
    });
    assert!(probe(&mut timed_out, "q").observe.is_none());
    assert_eq!(
        timed_out.project("q").unwrap().state,
        ComputerState::Unknown
    );
    assert_eq!(*pending.0.lock().unwrap(), 4);
}

#[test]
fn explicit_refusal_is_not_a_missing_server_and_billing_requires_authority() {
    struct Refused;
    impl services::Transport for Refused {
        fn request(&self, request: ApiRequest) -> services::Result<Value> {
            assert!(request.path.ends_with("/personal-agent/open"));
            Err(Error::Detailed {
                status: 402,
                code: Some("workbench_hours_exhausted"),
                stage: None,
                retryable: Some(false),
                request_id: None,
            })
        }
    }
    let (mut access, _temp) = access_on(&Cloud::new(None), &Arc::new(TestCloudServer::default()));
    access.client = Client::new(Arc::new(Refused));
    let mut agents = ComputerAgents::new(Pace::FAST);
    let step = agents.reach("p", Some(access.clone()));
    drive(&mut agents, step, &access);
    let c = agents.project("p");
    assert!(matches!(c.unwrap().state, ComputerState::Failed(_)));
    assert_eq!(
        resolve_presence(WorkspaceState::Idle, c, None, true),
        Presence::Hours
    );
    assert_eq!(
        resolve_presence(WorkspaceState::Idle, c, None, false),
        Presence::Restricted
    );
    assert_eq!(
        resolve_presence(WorkspaceState::Live, c, None, false),
        Presence::Partial
    );
    for (code, expected) in [
        ("workspace-billing-pending", Presence::BillingCheck),
        ("workspace-billing-unavailable", Presence::BillingProblem),
        ("workspace-plan-required", Presence::Plan),
    ] {
        let failed = WorkspaceState::Failed(code);
        assert_eq!(resolve_presence(failed, None, None, true), expected);
        assert_eq!(
            resolve_presence(failed, None, None, false),
            Presence::Restricted
        );
    }
}

#[test]
fn old_probe_cannot_win_after_a_project_is_removed_and_added_back() {
    let cloud = Cloud::new(None);
    let (access, _temp) = access_on(&cloud, &Arc::new(TestCloudServer::default()));
    let mut agents = ComputerAgents::new(Pace::FAST);
    let old = agents
        .probe_status("p", Some(access.clone()))
        .jobs
        .remove(0)
        .run();
    agents.forget("p");
    let new = agents.probe_status("p", Some(access.clone()));
    assert!(agents.finish(old, Some(access.clone())).jobs.is_empty());
    assert_eq!(agents.project("p").unwrap().state, ComputerState::Checking);
    drive(&mut agents, new, &access);
    assert!(matches!(
        agents.project("p").unwrap().state,
        ComputerState::Observed(_)
    ));
}

#[test]
fn inspecting_a_running_agent_does_not_open_it_or_its_linked_host() {
    let cloud = Cloud::new(Some(0));
    *cloud.running.lock().unwrap() = true;
    let (access, _temp) = access_on(&cloud, &Arc::new(TestCloudServer::default()));
    let mut agents = ComputerAgents::new(Pace::FAST);
    let step = agents.probe_status("proj-1", Some(access.clone()));
    drive(&mut agents, step, &access);
    assert_eq!(*cloud.opened.lock().unwrap(), 0);
}

/// The built-in PuppyOne Agent runs directly on the cloud computer's Server
/// through `CloudComputerSessionPort`: no terminal sign-in is ever needed,
/// its capabilities report `MachineKind::Cloud`, and Server lists its saved
/// sessions for reopening.
#[test]
fn built_in_agent_runs_on_the_cloud_computers_server_without_cli_sign_in_and_lists_sessions() {
    use crate::agent::contract::session_port::MachineKind;
    ensure_test_catalog();

    let built_in = built_in_agent();
    assert!(is_built_in_agent(&built_in));
    assert!(is_built_in_agent("cloud-pi"));
    assert_eq!(cloud_computer_agent(&built_in), Some(built_in.clone()));
    assert_eq!(cloud_computer_agent("cloud-pi"), Some(built_in.clone()));

    let cloud = Cloud::new(Some(0));
    let host = Arc::new(TestCloudServer::default());
    let (access, _temp) = access_on(&cloud, &host);

    // Built-in Agent never triggers CLI terminal sign-in and is Ready once reached.
    let mut agents = ComputerAgents::new(Pace::FAST);
    let step = agents.request_sign_in("proj-1", &built_in, Some(access.clone()));
    assert!(step.jobs.is_empty() && step.sign_in.is_none());
    let step = agents.reach("proj-1", Some(access.clone()));
    drive(&mut agents, step, &access);
    assert_eq!(agents.readiness("proj-1", &built_in), Readiness::Ready);
    assert_eq!(
        agents.project("proj-1").unwrap().effective_choice().agent,
        built_in
    );

    let reach_fn: Reach = {
        let Access { client, servers } = access.clone();
        Arc::new(move || reach(&client, &servers, "proj-1", Pace::FAST))
    };
    let port = CloudComputerSessionPort::new(
        access.servers.clone(),
        reach_fn,
        AgentChoice {
            agent: built_in.clone(),
            model: None,
            effort: None,
        },
    );
    assert_eq!(port.capabilities().machine_kind, MachineKind::Cloud);
    let run = port.submit(say("summarize readme")).unwrap();
    assert_eq!(run.state, DurableRunState::Succeeded);
    assert!(
        run.assistant_text.contains(&built_in),
        "expected Server to execute built-in agent, got: {}",
        run.assistant_text
    );
    let listed = port.list_sessions(20).unwrap();
    assert!(
        listed.iter().any(|s| s.id == run.session_id),
        "Host must list the built-in Agent session: {listed:?}"
    );
}

/// Decision D: cloud computer chats belong strictly to the device owner, so
/// `CloudComputerSessionPort` advertises neither team visibility nor takeover
/// nor multi-sender collaboration controls.
#[test]
fn cloud_computer_port_disables_team_visibility_takeover_and_multi_sender() {
    let cloud = Cloud::new(Some(0));
    let host = Arc::new(TestCloudServer::default());
    let (port, _temp) = port_on(&cloud, &host, &built_in_agent());
    let collab = port.capabilities().collaboration;
    assert!(!collab.team_visibility, "team_visibility must be false");
    assert!(!collab.takeover, "takeover must be false");
    assert!(!collab.multi_sender, "multi_sender must be false");
}

#[test]
fn cloud_computer_surfaces_per_model_reasoning_efforts_and_passes_selection_to_server() {
    use crate::agent::contract::session_port::{ProviderModelInfo, SessionControlKind};
    use crate::application::chat::domain::session_controls::AgentSessionControlId;

    #[derive(Default)]
    struct ReasoningCloudServer {
        turns: Mutex<Vec<SubmitTurn>>,
    }

    impl TestAgent for ReasoningCloudServer {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability::from_catalog_with_models(
                "codex",
                "Codex",
                Some("codex".into()),
                vec![ProviderModelInfo {
                    id: "gpt-5.4".into(),
                    display_name: Some("GPT-5.4".into()),
                    is_default: true,
                    reasoning_efforts: vec!["low".into(), "medium".into(), "high".into()],
                    default_reasoning_effort: Some("medium".into()),
                    ..Default::default()
                }],
                vec!["agent".into()],
            )]
        }

        fn reply(&self, turn: SubmitTurn) -> Result<String, SessionPortError> {
            self.turns.lock().unwrap().push(turn);
            Ok("done".into())
        }
    }

    let cloud = Cloud::new(Some(0));
    let host = Arc::new(ReasoningCloudServer::default());
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let servers = ServerConnections::new(cloud_server(root, host.clone()));
    let access = Access {
        client: Client::new(cloud.clone()),
        servers: servers.clone(),
    };
    let mut agents = ComputerAgents::new(Pace::FAST);
    let step = agents.select_agent("proj-1", Some("codex".into()), Some(access.clone()));
    drive(&mut agents, step, &access);

    let computer = agents.project("proj-1").unwrap();
    let controls = computer.controls_for("codex", None);
    let model_ctrl = controls
        .iter()
        .find(|c| c.id == AgentSessionControlId::Model)
        .expect("model control");
    assert_eq!(model_ctrl.value.as_deref(), Some("gpt-5.4"));
    assert_eq!(model_ctrl.options[0].efforts, vec!["low", "medium", "high"]);
    assert_eq!(
        model_ctrl.options[0].default_effort.as_deref(),
        Some("medium")
    );

    let effort_ctrl = controls
        .iter()
        .find(|c| c.id == AgentSessionControlId::Effort)
        .expect("effort control surfaced from ProviderModelInfo");
    assert_eq!(effort_ctrl.value.as_deref(), Some("medium"));
    assert_eq!(
        effort_ctrl
            .options
            .iter()
            .map(|o| o.value.as_str())
            .collect::<Vec<_>>(),
        vec!["low", "medium", "high"]
    );

    // Selecting "high" updates both ComputerAgents and CloudComputerSessionPort status + submit.
    agents.select_control_for(
        "proj-1",
        "codex",
        AgentSessionControlId::Effort,
        "high".into(),
    );
    let choice = agents.active_selection("proj-1").unwrap();
    assert_eq!(choice.effort.as_deref(), Some("high"));

    let client = Client::new(cloud);
    let reach_fn: Reach = {
        let servers = servers.clone();
        Arc::new(move || reach(&client, &servers, "proj-1", Pace::FAST))
    };
    let port = CloudComputerSessionPort::new(servers, reach_fn, choice)
        .with_offered(agents.project("proj-1").unwrap().offered.clone());
    let run = port.submit(say("Analyze architecture")).unwrap();
    assert_eq!(run.state, DurableRunState::Succeeded);
    let status = port.status(Some(&run.session_id));
    let status_effort = status
        .controls
        .iter()
        .find(|c| c.kind == SessionControlKind::Effort)
        .expect("CloudComputerSessionPort::status surfaces effort control");
    assert_eq!(status_effort.selected.as_deref(), Some("high"));
    assert_eq!(
        host.turns.lock().unwrap()[0].effort.as_deref(),
        Some("high")
    );
}

#[test]
fn probe_reads_backend_catalog_without_waking_and_prefers_server_capabilities() {
    ensure_test_catalog();

    struct CatalogCloud {
        opened: Mutex<usize>,
    }
    impl services::Transport for CatalogCloud {
        fn request(&self, request: ApiRequest) -> services::Result<Value> {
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
            if request.path.ends_with("/agent-compute/catalog") {
                return Ok(json!({
                    "schema_version": 1,
                    "agents": [
                        {"id": "claude", "name": "Claude Code (Cloud)", "tier": 1},
                        {"id": "copilot", "name": "GitHub Copilot", "tier": 2}
                    ]
                }));
            }
            Err(Error::Status(404))
        }
    }

    let cloud = Arc::new(CatalogCloud {
        opened: Mutex::new(0),
    });
    let host = Arc::new(TestCloudServer::default());
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let access = Access {
        client: Client::new(cloud.clone()),
        servers: ServerConnections::new(cloud_server(root, host)),
    };
    let mut agents = ComputerAgents::new(Pace::FAST);

    // Sleeping computer: probe reads backend catalog without waking.
    let step = agents.probe_status("proj-1", Some(access.clone()));
    drive(&mut agents, step, &access);
    assert_eq!(*cloud.opened.lock().unwrap(), 0, "probe must not wake");
    let computer = agents.project("proj-1").unwrap();
    assert!(
        matches!(&computer.state, ComputerState::Observed(row) if row.power == ComputeStatus::Asleep)
    );
    assert_eq!(computer.cloud_cli_ids(), vec!["claude", "github-copilot"]);
    assert_eq!(computer.cli_label("claude"), "Claude Code (Cloud)");

    // Once Server reports capabilities, Server display_name / icon_key take precedence.
    agents.seed_reached(
        "proj-1",
        CloudComputerEndpoint {
            device_id: DEVICE.into(),
            folder_id: "folder-1".into(),
            name: "Studio".into(),
        },
        vec![ProviderCapability {
            id: "claude".into(),
            display_name: "Claude From Host".into(),
            icon_key: Some("claude-host-icon".into()),
            ..ProviderCapability::default()
        }],
    );
    let computer = agents.project("proj-1").unwrap();
    assert_eq!(computer.cli_label("claude"), "Claude From Host");
    assert_eq!(computer.cli_icon_key("claude"), "claude-host-icon");
}

#[test]
fn sleeping_cloud_computer_lists_sessions_and_reads_history_without_waking() {
    use crate::agent::contract::session_port::{DisplayRead, FollowedDisplay};
    ensure_test_catalog();

    struct HistoryCloud {
        opened: Mutex<usize>,
        events: Mutex<Vec<Value>>,
        last_state: Mutex<String>,
        forbidden: Mutex<bool>,
        event_after_queries: Mutex<Vec<String>>,
    }

    impl services::Transport for HistoryCloud {
        fn request(&self, request: ApiRequest) -> services::Result<Value> {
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
            if *self.forbidden.lock().unwrap() {
                return Err(Error::Status(403));
            }
            if request.path == format!("/hosts/devices/{DEVICE}/chat-history/sessions") {
                let events = self.events.lock().unwrap();
                let last_seq = events
                    .iter()
                    .filter_map(|e| e["sequence"].as_u64())
                    .max()
                    .unwrap_or(0);
                return Ok(json!({
                    "sessions": [{
                        "id": "sess-sleep-1",
                        "workspace_root": "/workspace",
                        "provider_id": "puppyone-agent",
                        "title": "Nightly audit",
                        "last_state": *self.last_state.lock().unwrap(),
                        "last_sequence": last_seq,
                        "created_at": "2026-12-11T00:00:00Z",
                        "updated_at": "2026-12-11T00:10:00Z"
                    }]
                }));
            }
            if request.path
                == format!("/hosts/devices/{DEVICE}/chat-history/sessions/sess-sleep-1/events")
            {
                let after: u64 = request
                    .query
                    .iter()
                    .find(|(k, _)| k == "after")
                    .and_then(|(_, v)| v.parse().ok())
                    .unwrap_or(0);
                self.event_after_queries
                    .lock()
                    .unwrap()
                    .push(after.to_string());
                let events = self.events.lock().unwrap();
                let last_seq = events
                    .iter()
                    .filter_map(|e| e["sequence"].as_u64())
                    .max()
                    .unwrap_or(0);
                let filtered: Vec<Value> = events
                    .iter()
                    .filter(|e| e["sequence"].as_u64().unwrap_or(0) > after)
                    .cloned()
                    .collect();
                return Ok(json!({
                    "session": {
                        "id": "sess-sleep-1",
                        "workspace_root": "/workspace",
                        "provider_id": "puppyone-agent",
                        "title": "Nightly audit",
                        "last_state": *self.last_state.lock().unwrap(),
                        "last_sequence": last_seq,
                        "created_at": "2026-12-11T00:00:00Z",
                        "updated_at": "2026-12-11T00:10:00Z"
                    },
                    "events": filtered,
                    "last_sequence": last_seq
                }));
            }
            Err(Error::Status(404))
        }
    }

    let cloud = Arc::new(HistoryCloud {
        opened: Mutex::new(0),
        events: Mutex::new(vec![
            json!({
                "sequence": 1,
                "schema_version": 1,
                "kind": "turn.started",
                "turn_id": "turn-1",
                "emitted_at": "2026-12-11T00:00:01Z",
                "envelope": {"type": "turn.started", "turnId": "turn-1", "payload": {"prompt": "Check sleeping logs"}}
            }),
            json!({
                "sequence": 2,
                "schema_version": 1,
                "kind": "tool.completed",
                "turn_id": "turn-1",
                "item_id": "call-1",
                "emitted_at": "2026-12-11T00:00:02Z",
                "envelope": {"type": "tool.completed", "turnId": "turn-1", "itemId": "call-1", "payload": {"name": "read_file", "callId": "call-1", "state": "completed", "outputText": "all good"}}
            }),
            json!({
                "sequence": 3,
                "schema_version": 1,
                "kind": "assistant.delta",
                "turn_id": "turn-1",
                "item_id": "asst-1",
                "emitted_at": "2026-12-11T00:00:03Z",
                "envelope": {"type": "assistant.delta", "turnId": "turn-1", "itemId": "asst-1", "payload": {"delta": "Part 1 "}}
            }),
        ]),
        last_state: Mutex::new("running".into()),
        forbidden: Mutex::new(false),
        event_after_queries: Mutex::new(Vec::new()),
    });

    let host = Arc::new(TestCloudServer::default());
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let servers = ServerConnections::new(cloud_server(root, host));
    let client = Client::new(cloud.clone());
    let access = Access {
        client: client.clone(),
        servers: servers.clone(),
    };

    // 1. ComputerAgents::probe_status loads session list from DB without waking.
    let mut agents = ComputerAgents::new(Pace::FAST);
    let step = agents.probe_status("proj-1", Some(access.clone()));
    drive(&mut agents, step, &access);
    assert_eq!(*cloud.opened.lock().unwrap(), 0, "probe must not wake");
    let computer = agents.project("proj-1").unwrap();
    assert!(
        matches!(&computer.state, ComputerState::Observed(row) if row.power == ComputeStatus::Asleep)
    );
    assert_eq!(computer.server_device_id.as_deref(), Some(DEVICE));
    assert_eq!(computer.chats.len(), 1);
    assert_eq!(computer.chats[0].id, "sess-sleep-1");
    assert_eq!(computer.chats[0].title.as_deref(), Some("Nightly audit"));

    // 2. CloudComputerSessionPort lists sessions and reads display without waking.
    let reach_fn: Reach = {
        let client = client.clone();
        let servers = servers.clone();
        Arc::new(move || reach(&client, &servers, "proj-1", Pace::FAST))
    };
    let port = CloudComputerSessionPort::new(
        servers,
        reach_fn,
        AgentChoice {
            agent: built_in_agent(),
            model: None,
            effort: None,
        },
    )
    .with_cloud_history(client, "proj-1".into(), computer.server_device_id.clone());

    let listed = port.list_sessions(20).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "sess-sleep-1");
    assert_eq!(*cloud.opened.lock().unwrap(), 0, "list_sessions must not wake");

    let mut followed = FollowedDisplay::default();
    let first_read = port.read_display(Some("sess-sleep-1"), 0).unwrap();
    assert!(followed.apply(first_read), "first read must populate display");
    let rev1 = followed.revision;
    let text1 = format!("{:?}", followed.display.display());
    assert!(text1.contains("Check sleeping logs"), "prompt missing: {text1}");
    assert!(text1.contains("Part 1 "), "assistant delta missing: {text1}");
    assert!(text1.contains("read_file"), "tool call missing: {text1}");
    assert_eq!(*cloud.opened.lock().unwrap(), 0, "read_display must not wake");

    // 3. Live turn appends incremental events; next read_display polls with after=3 without waking.
    cloud.events.lock().unwrap().push(json!({
        "sequence": 4,
        "schema_version": 1,
        "kind": "assistant.delta",
        "turn_id": "turn-1",
        "item_id": "asst-1",
        "emitted_at": "2026-12-11T00:00:04Z",
        "envelope": {"type": "assistant.delta", "turnId": "turn-1", "itemId": "asst-1", "payload": {"delta": "and Part 2."}}
    }));
    cloud.events.lock().unwrap().push(json!({
        "sequence": 5,
        "schema_version": 1,
        "kind": "turn.completed",
        "turn_id": "turn-1",
        "emitted_at": "2026-12-11T00:00:05Z",
        "envelope": {"type": "turn.completed", "turnId": "turn-1", "payload": {"status": "completed"}}
    }));
    *cloud.last_state.lock().unwrap() = "completed".into();

    let second_read = port.read_display(Some("sess-sleep-1"), rev1).unwrap();
    assert!(
        !matches!(second_read, DisplayRead::Unchanged),
        "incremental events must advance display"
    );
    assert!(followed.apply(second_read), "incremental read must apply cleanly");
    let updated_json = format!("{:?}", followed.display.display());
    assert!(
        updated_json.contains("Part 1 and Part 2."),
        "incremental delta must append cleanly without drop/duplication: {updated_json}"
    );
    assert_eq!(
        *cloud.event_after_queries.lock().unwrap(),
        vec!["0".to_owned(), "3".to_owned()],
        "must poll strictly incrementally using cursor after=3"
    );
    assert_eq!(*cloud.opened.lock().unwrap(), 0, "incremental poll must not wake");

    // A foreground refresh resumes a settled transcript at its cursor,
    // not at zero, without starting a continuous poll.
    assert!(port.invalidate_history("sess-sleep-1"));
    for _ in 0..2 {
        assert!(matches!(port.read_display(Some("sess-sleep-1"), followed.revision).unwrap(), DisplayRead::Unchanged));
    }
    assert_eq!(*cloud.event_after_queries.lock().unwrap(), ["0", "3", "5"]);

    // Missing or deleted history is never a reason to start compute.
    assert!(port.read_display(Some("deleted"), 0).is_err());
    assert_eq!(*cloud.opened.lock().unwrap(), 0);

    // Even when the new account has an identically named job outstanding,
    // a pre-logout answer cannot populate its directory.
    let late = agents.probe_status("p2", Some(access.clone())).jobs.remove(0).run();
    agents.clear_all();
    let _new = agents.probe_status("p2", Some(access.clone()));
    let _ = agents.finish(late, Some(access.clone()));
    assert!(agents.project("p2").unwrap().chats.is_empty());
    assert_eq!(agents.project("p2").unwrap().state, ComputerState::Checking);

    // 4. Forbidden/revoked device fails closed without waking.
    *cloud.forbidden.lock().unwrap() = true;
    let denied = port.read_display(Some("sess-other"), 0).unwrap_err();
    assert_eq!(denied.code, SessionPortErrorCode::PermissionDenied);
    assert_eq!(*cloud.opened.lock().unwrap(), 0, "403 must not fall back to waking");
}

#[test]
fn message_completion_without_text_survives_cloud_replay_and_late_status() {
    use crate::cloud_access::computers::{
        ServerChatEventRecord, ServerChatEventsPage, ServerChatSessionRecord,
    };
    let mut history = history::CloudHistoryFold::default();
    let mut apply = |seq, kind: &str, item: &str, payload: Value| {
        history.apply_page(&ServerChatEventsPage {
            session: ServerChatSessionRecord {
                id: "thread".into(),
                ..Default::default()
            },
            events: vec![ServerChatEventRecord {
                sequence: seq,
                kind: kind.into(),
                turn_id: Some("turn".into()),
                item_id: Some(item.into()),
                envelope: json!({ "payload": payload }),
                ..Default::default()
            }],
            last_sequence: seq,
        });
        history.runs().remove(0)
    };
    let first = apply(1, "assistant.delta", "a", json!({"delta":"first"}));
    assert!(first.reply_streaming());
    let sealed = apply(2, "assistant.completed", "a", json!({}));
    assert!(sealed.state.is_active() && !sealed.reply_streaming());
    assert_eq!(sealed.assistant_text, "first");
    assert!(apply(3, "assistant.delta", "b", json!({"delta":"next"})).reply_streaming());
    assert!(apply(4, "assistant.completed", "a", json!({})).reply_streaming());
    let done = apply(5, "turn.completed", "b", json!({}));
    assert!(!done.reply_streaming());
    assert_eq!(
        apply(6, "approval.requested", "late", json!({})).state,
        DurableRunState::Succeeded
    );
}

/// A cloud computer's recorded turn that failed keeps why, in the words its
/// events carry: the end's own words, else the last error the Agent
/// reported in it. A turn that recovered from an error and ended well
/// keeps none.
#[test]
fn a_cloud_computers_failed_turn_keeps_its_reason() {
    use crate::cloud_access::computers::{
        ServerChatEventRecord, ServerChatEventsPage, ServerChatSessionRecord,
    };
    let event = |sequence: u64, kind: &str, turn: &str, payload: Value| ServerChatEventRecord {
        sequence,
        kind: kind.into(),
        turn_id: Some(turn.into()),
        envelope: json!({ "type": kind, "turnId": turn, "payload": payload }),
        ..ServerChatEventRecord::default()
    };
    let page = ServerChatEventsPage {
        session: ServerChatSessionRecord {
            id: "s".into(),
            provider_id: "codex".into(),
            ..ServerChatSessionRecord::default()
        },
        events: vec![
            event(1, "turn.started", "t-1", json!({ "prompt": "one" })),
            event(2, "provider.error", "t-1", json!({ "message": "Rate limit reached." })),
            event(3, "turn.failed", "t-1", json!({ "status": "failed" })),
            event(4, "turn.started", "t-2", json!({ "prompt": "two" })),
            event(
                5,
                "turn.failed",
                "t-2",
                json!({ "status": "failed", "error": { "message": "The model is unavailable." } }),
            ),
            event(6, "turn.started", "t-3", json!({ "prompt": "three" })),
            event(7, "provider.error", "t-3", json!({ "message": "Reconnecting…" })),
            event(8, "turn.completed", "t-3", json!({ "status": "completed" })),
        ],
        last_sequence: 8,
    };
    let mut fold = history::CloudHistoryFold::default();
    fold.apply_page(&page);
    let reasons: Vec<(DurableRunState, Option<String>)> = fold
        .runs()
        .into_iter()
        .map(|run| (run.state, run.error_message))
        .collect();
    assert_eq!(
        reasons,
        vec![
            (DurableRunState::Failed, Some("Rate limit reached.".into())),
            (DurableRunState::Failed, Some("The model is unavailable.".into())),
            (DurableRunState::Succeeded, None),
        ]
    );
}

#[test]
fn reached_catalog_is_scoped_by_machine_and_path_and_keeps_an_unavailable_choice() {
    use crate::agent::contract::session_port::{
        AgentAvailability, AgentListing, MachineCapabilities,
    };
    ensure_test_catalog();
    let mut agents = ComputerAgents::new(Pace::FAST);
    let host = CloudComputerEndpoint {
        device_id: DEVICE.into(),
        folder_id: "workspace".into(),
        name: "Studio".into(),
    };
    agents.seed_reached("p", host.clone(), vec![]);
    let _ = agents.select_agent("p", Some("claude".into()), None);
    let mut caps = MachineCapabilities::cloud_computer(vec![]);
    caps.agent_list = Some(vec![AgentListing {
        id: "claude".into(),
        display_name: "Claude Code".into(),
        icon_key: None,
        availability: AgentAvailability::SignInRequired,
        can_sign_in: true,
    }]);
    let other = CloudComputerEndpoint {
        folder_id: "other".into(),
        ..host.clone()
    };
    assert!(!agents.update_catalog("p", &other, Ok(caps.clone())));
    assert!(agents.update_catalog("p", &host, Ok(caps.clone())));
    assert_eq!(agents.readiness("p", "claude"), Readiness::NeedsSignIn);
    assert_eq!(agents.project("p").unwrap().cloud_cli_ids(), vec!["claude"]);
    caps.agent_list.as_mut().unwrap()[0].can_sign_in = false;
    assert!(agents.update_catalog("p", &host, Ok(caps.clone())));
    assert!(matches!(
        agents.readiness("p", "claude"),
        Readiness::Failed(_)
    ));
    assert!(
        agents
            .request_sign_in("p", "claude", None)
            .sign_in
            .is_none()
    );
    assert!(agents.project("p").unwrap().cloud_cli_ids().is_empty());
    for state in [
        AgentAvailability::Detected,
        AgentAvailability::NotInstalled,
        AgentAvailability::Ready, // Missing the matching runnable provider.
        AgentAvailability::Unavailable,
    ] {
        caps.agent_list.as_mut().unwrap()[0].availability = state;
        assert!(agents.update_catalog("p", &host, Ok(caps.clone())));
        assert!(
            agents.project("p").unwrap().cloud_cli_ids().is_empty(),
            "{state:?}"
        );
    }
    caps.agent_list = Some(vec![]);
    assert!(agents.update_catalog("p", &host, Ok(caps.clone())));
    assert!(matches!(
        agents.readiness("p", "claude"),
        Readiness::Failed(_)
    ));
    let _ = agents.select_agent("p", Some("unknown".into()), None);
    assert_eq!(agents.selected_agent("p").as_deref(), Some("claude"));
    agents.clear_all();
    assert!(!agents.update_catalog("p", &host, Ok(caps)));
}

#[test]
fn cloud_history_keeps_named_metadata_and_reasoning_out_of_tool_counts() {
    use crate::cloud_access::computers::{
        ServerChatEventRecord, ServerChatEventsPage, ServerChatSessionRecord,
    };
    let event = |sequence, kind: &str, payload: Value| ServerChatEventRecord {
        sequence,
        kind: kind.into(),
        turn_id: Some("t".into()),
        envelope: json!({"type":kind,"turnId":"t","itemId":"k","payload":payload}),
        ..Default::default()
    };
    let mut history = history::CloudHistoryFold::default();
    history.apply_page(&ServerChatEventsPage {
        session: ServerChatSessionRecord {
            id: "chat".into(),
            ..Default::default()
        },
        events: vec![
            event(1, "turn.started", json!({"prompt":"check"})),
            event(
                2,
                "item.started",
                json!({"name":"Metadata","kind":"reasoning"}),
            ),
            event(
                3,
                "reasoning.summary.delta",
                json!({"boundary":true,"delta":"","text":"hidden"}),
            ),
            event(
                4,
                "tool.started",
                json!({"kind":"command","tool":"bash","input":{"command":"pwd"}}),
            ),
            event(5, "tool.completed", json!({"status":"interrupted"})),
            event(6, "turn.completed", json!({})),
        ],
        last_sequence: 6,
    });
    let runs = history.runs();
    assert_eq!(runs[0].activities.len(), 1);
    assert!(runs[0].activities[0].activity.detail.text("text").is_none());
    assert_eq!(runs[0].tools.len(), 1);
    assert_eq!(runs[0].tools[0].state, "interrupted");
    assert_eq!(runs[0].tools[0].origin.as_ref().unwrap().kind, "command");
}

/// The Built-in Agent names every message of a turn alike: a reopened chat
/// still shows each one, whole, with the tools where they ran.
#[test]
fn a_turns_messages_stay_whole_when_the_agent_names_them_alike() {
    let mut fold = history::CloudHistoryFold::default();
    let event = |sequence: u64, kind: &str, item: &str, payload: Value| {
        json!({"sequence": sequence, "kind": kind, "turn_id": "t", "item_id": item,
            "envelope": {"type": kind, "payload": payload}, "emitted_at": ""})
    };
    let page = json!({
        "session": {"id": "s", "provider_id": "puppyone-agent"},
        "last_sequence": 9,
        "events": [
            event(1, "turn.started", "", json!({"prompt": "Go"})),
            event(2, "assistant.delta", "a", json!({"delta": "Opening."})),
            event(3, "assistant.completed", "a", json!({"text": "Opening."})),
            event(4, "assistant.completed", "a", json!({"text": "Opening."})),
            event(5, "tool.started", "c1", json!({"tool": "computer"})),
            event(6, "tool.completed", "c1", json!({"tool": "computer"})),
            event(7, "assistant.completed", "a", json!({"text": "Typing."})),
            event(8, "assistant.delta", "a", json!({"delta": "Do"})),
            event(9, "assistant.delta", "a", json!({"delta": "ne."})),
        ],
    });
    assert!(fold.apply_page(&serde_json::from_value(page).unwrap()));
    let run = &fold.runs()[0];
    assert_eq!(run.assistant_text, "Opening.\n\nTyping.\n\nDone.");
    assert_eq!(run.tools[0].text_offset, Some("Opening.".len() as u64));
}

#[test]
fn wake_is_bounded_by_cloud_deadline_and_pinned_to_one_generation() {
    struct Script(Mutex<std::collections::VecDeque<Value>>);
    impl services::Transport for Script {
        fn request(&self, _: ApiRequest) -> services::Result<Value> {
            let row = self.0.lock().unwrap().pop_front().expect("unexpected poll");
            Ok(json!({"personal_agent":row}))
        }
    }
    let run = |rows: Vec<Value>| {
        let client = Client::new(Arc::new(Script(Mutex::new(rows.into()))));
        open_and_wait_until_running_detailed(&client, "p", Pace::FAST, |_| {})
    };
    let expired = json!({"id":"wb","state":"resuming","operation":{
        "pending":true,"phase":"checking_files","deadline":"2020-01-01T00:00:00Z"}});
    assert!(matches!(run(vec![expired]), Err(WakeError::TimedOut { .. })));
    let wrong_project = json!({"id":"wb","state":"running","project_id":"q"});
    assert!(matches!(run(vec![wrong_project]), Err(WakeError::Api(_))));
    let first = json!({"id":"wb","state":"resuming","generation":"a"});
    for stale in [
        json!({"id":"wb","state":"running","generation":"b"}),
        json!({"id":"other","state":"running","generation":"a"}),
        Value::Null,
    ] {
        assert!(matches!(run(vec![first.clone(), stale]), Err(WakeError::Operation(_))));
    }
    let queued = json!({"id":"wb","state":"retired","generation":"old","operation":{"pending":true}});
    assert!(run(vec![queued, first.clone(), json!({"id":"wb","state":"running","generation":"a"})]).is_ok());
    let legacy = json!({"id":"wb","state":"running"});
    assert_eq!(run(vec![first, legacy]).unwrap().generation.as_deref(), Some("a"));
}
