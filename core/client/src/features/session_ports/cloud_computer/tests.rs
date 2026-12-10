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
use std::sync::{Arc, Mutex, Once};

fn ensure_test_catalog() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        use crate::agent::contract::provider_catalog::{
            CloudCliMeta, ProviderBillingMode, ProviderCapabilities, ProviderId, ProviderSpec,
            register_providers,
        };
        use std::borrow::Cow;
        register_providers(vec![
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
        ]);
    });
}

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
        // GitHub Copilot is installed but nobody signed it in here.
        if ctx.turn.provider_id.as_deref() == Some("copilot") {
            return Err(SessionPortError::new(
                SessionPortErrorCode::Unauthorized,
                "Sign in to GitHub Copilot, then try again.",
                false,
            ));
        }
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

fn access_on(cloud: &Arc<Cloud>, host: &Arc<CloudHost>) -> (Access, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let hosts = Hosts::new(fake_with_agent_executor(root, host.clone()));
    (
        Access {
            client: Client::new(cloud.clone()),
            hosts,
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
/// its Host found and asked which Agents it runs. The ones signed in there
/// are ready with their models; one it does not run needs signing in.
#[test]
fn choosing_a_cli_gets_its_computer_ready() {
    crate::localization::set_current("en");
    let cloud = Cloud::new(Some(1));
    let host = Arc::new(CloudHost::default());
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
/// Host (once the computer is reached); when that terminal ends, the Host is
/// asked again.
#[test]
fn a_cli_signs_in_in_a_terminal_on_its_computer() {
    crate::localization::set_current("en");
    let cloud = Cloud::new(Some(0));
    let host = Arc::new(CloudHost::default());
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
    assert_eq!(sign_in.host.device_id, DEVICE);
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
        access.hosts.clone(),
        {
            let access = access.clone();
            Arc::new(move || reach(&access.client, &access.hosts, "proj-1", Pace::FAST))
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
    let host = Arc::new(CloudHost::default());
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

/// A computer set up before Agents ran on it has no Host: the row says a new
/// cloud computer is the way, and choosing again does not wait again.
#[test]
fn a_computer_without_a_host_is_said_once() {
    crate::localization::set_current("en");
    let cloud = Cloud::new(None);
    let host = Arc::new(CloudHost::default());
    let (access, _temp) = access_on(&cloud, &host);
    let mut agents = ComputerAgents::new(Pace::FAST);
    let step = agents.select_agent("proj-1", Some("codex".into()), Some(access.clone()));
    drive(&mut agents, step, &access);
    assert_eq!(agents.readiness("proj-1", "codex"), Readiness::NoHost);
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
    let host = Arc::new(CloudHost::default());
    let (access, _temp) = access_on(&cloud, &host);
    let mut agents = ComputerAgents::new(Pace::FAST);
    let step = agents.probe_status("proj-1", Some(access.clone()));
    assert_eq!(step.jobs.len(), 1);
    drive(&mut agents, step, &access);
    assert_eq!(*cloud.opened.lock().unwrap(), 0);
    assert_eq!(
        agents.project("proj-1").unwrap().state,
        ComputerState::Asleep
    );
    assert!(agents.probe_status("proj-1", Some(access)).jobs.is_empty());
}

/// The built-in PuppyOne Agent runs directly on the cloud computer's Host
/// through `CloudComputerSessionPort`: no terminal sign-in is ever needed,
/// its capabilities report `MachineKind::Cloud`, and Host lists its saved
/// sessions for reopening.
#[test]
fn built_in_agent_runs_on_the_cloud_computers_host_without_cli_sign_in_and_lists_sessions() {
    use crate::agent::contract::session_port::MachineKind;

    let built_in = built_in_agent();
    assert!(is_built_in_agent(&built_in));
    assert!(is_built_in_agent("cloud-pi"));
    assert_eq!(cloud_computer_agent(&built_in), Some(built_in.clone()));
    assert_eq!(cloud_computer_agent("cloud-pi"), Some(built_in.clone()));

    let cloud = Cloud::new(Some(0));
    let host = Arc::new(CloudHost::default());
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
        let Access { client, hosts } = access.clone();
        Arc::new(move || reach(&client, &hosts, "proj-1", Pace::FAST))
    };
    let port = CloudComputerSessionPort::new(
        access.hosts.clone(),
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
        "expected Host to execute built-in agent, got: {}",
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
    let host = Arc::new(CloudHost::default());
    let (port, _temp) = port_on(&cloud, &host, &built_in_agent());
    let collab = port.capabilities().collaboration;
    assert!(!collab.team_visibility, "team_visibility must be false");
    assert!(!collab.takeover, "takeover must be false");
    assert!(!collab.multi_sender, "multi_sender must be false");
}

#[test]
fn cloud_computer_surfaces_per_model_reasoning_efforts_and_passes_selection_to_host() {
    use crate::agent::contract::session_port::{ProviderModelInfo, SessionControlKind};
    use crate::features::chat_session::domain::session_controls::AgentSessionControlId;

    #[derive(Default)]
    struct ReasoningCloudHost {
        turns: Mutex<Vec<SubmitTurn>>,
    }

    impl HostAgentExecutor for ReasoningCloudHost {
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

        fn execute(
            &self,
            ctx: HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            self.turns.lock().unwrap().push(ctx.turn);
            Ok(HostExecutionOutput {
                assistant_text: "done".into(),
                tools: vec![],
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }
    }

    let cloud = Cloud::new(Some(0));
    let host = Arc::new(ReasoningCloudHost::default());
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let hosts = Hosts::new(fake_with_agent_executor(root, host.clone()));
    let access = Access {
        client: Client::new(cloud.clone()),
        hosts: hosts.clone(),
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
        let hosts = hosts.clone();
        Arc::new(move || reach(&client, &hosts, "proj-1", Pace::FAST))
    };
    let port = CloudComputerSessionPort::new(hosts, reach_fn, choice);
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
fn probe_reads_backend_catalog_without_waking_and_prefers_host_capabilities() {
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
    let host = Arc::new(CloudHost::default());
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let access = Access {
        client: Client::new(cloud.clone()),
        hosts: Hosts::new(fake_with_agent_executor(root, host)),
    };
    let mut agents = ComputerAgents::new(Pace::FAST);

    // Sleeping computer: probe reads backend catalog without waking.
    let step = agents.probe_status("proj-1", Some(access.clone()));
    drive(&mut agents, step, &access);
    assert_eq!(*cloud.opened.lock().unwrap(), 0, "probe must not wake");
    let computer = agents.project("proj-1").unwrap();
    assert_eq!(computer.state, ComputerState::Asleep);
    assert_eq!(computer.cloud_cli_ids(), vec!["claude", "github-copilot"]);
    assert_eq!(computer.cli_label("claude"), "Claude Code (Cloud)");

    // Once Host reports capabilities, Host display_name / icon_key take precedence.
    agents.seed_reached(
        "proj-1",
        CloudComputerHost {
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
