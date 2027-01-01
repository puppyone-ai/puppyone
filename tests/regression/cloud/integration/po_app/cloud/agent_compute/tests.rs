//! A cloud computer's own CLIs in the window: the picker's rows and trigger,
//! the menu's card, the status row, and the store driving core against a
//! Cloud fake and the computer's Server on a real `russh` loopback.
use super::picker_rows::build_cloud_menu_notice;
use super::testing::{TestCloudServer, computer, install};
use super::*;
use crate::agent::contract::session_port::{
    AgentSessionPort, InputPart, ProviderCapability, SessionPortErrorCode, SubmitTurn,
};
use crate::features::cloud::hosted_installation;
use crate::localization::{Arg, tf};
use core::prelude::v1::test;
use gpui::{AppContext as _, Entity, TestAppContext};
use po_client::application::computers::cloud::{CloudComputerEndpoint, ComputerState};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

const PROJECT: &str = "proj-computer";

fn cloud_endpoint() -> CloudComputerEndpoint {
    CloudComputerEndpoint {
        device_id: "device-1".into(),
        folder_id: "folder-1".into(),
        name: "Cloud computer".into(),
    }
}

fn offered(id: &str) -> ProviderCapability {
    ProviderCapability {
        id: id.into(),
        display_name: id.into(),
        models: vec![TestCloudServer::model(id)],
        ..ProviderCapability::default()
    }
}

/// A store whose computer for [`PROJECT`] is reached, its Server offering
/// `signed_in`.
fn reached(signed_in: &[&str]) -> ComputerAgentStore {
    let mut store = ComputerAgentStore::default();
    store.seed_reached(
        PROJECT,
        cloud_endpoint(),
        signed_in.iter().map(|id| offered(id)).collect(),
    );
    store
}

fn store_on(cx: &mut TestAppContext) -> Entity<ComputerAgentStore> {
    cx.executor().allow_parking();
    cx.update(global_computer_agents)
}

/// Waits (real time: the Server answers over a loopback) until `done`.
fn settle(cx: &mut TestAppContext, what: &str, done: impl Fn(&mut TestAppContext) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn the_picker_lists_the_hosted_agent_then_every_cli_the_server_keeps() {
    let store = ComputerAgentStore::default();
    let ids: Vec<&str> = cloud_visible_installations(&store, PROJECT)
        .iter()
        .map(|i| i.id)
        .collect();
    assert_eq!(
        ids,
        vec![
            hosted_installation().id,
            "codex",
            "claude",
            "github-copilot"
        ]
    );
    assert_eq!(
        cloud_active_installation(&store, PROJECT).id,
        hosted_installation().id
    );

    // A server without personal cloud computers: the hosted Agent alone.
    let mut store = ComputerAgentStore::default();
    store.lab_set_state(PROJECT, ComputerState::Unsupported);
    let ids: Vec<&str> = cloud_visible_installations(&store, PROJECT)
        .iter()
        .map(|i| i.id)
        .collect();
    assert_eq!(ids, vec![hosted_installation().id]);
}

#[test]
fn the_trigger_names_the_cli_until_its_server_offers_its_models() {
    let mut store = ComputerAgentStore::default();
    let _ = store
        .agents_mut()
        .select_agent(PROJECT, Some("codex".into()), None);
    let (icon, label, _) = cloud_trigger_summary(&store, PROJECT);
    assert_eq!(icon.as_deref(), Some(agent_icon_key("codex").as_str()));
    assert_eq!(label, agent_label("codex"));
    // A restored chat shows its own model before the computer answers.
    let (_, label, _) = cloud_pinned_trigger_summary(&store, PROJECT, "codex", Some("gpt-5.4"));
    assert_eq!(label, "gpt-5.4");

    let mut store = reached(&["codex"]);
    let _ = store
        .agents_mut()
        .select_agent(PROJECT, Some("codex".into()), None);
    let (_, label, _) = cloud_trigger_summary(&store, PROJECT);
    assert_ne!(
        label,
        agent_label("codex"),
        "the Server's model names the trigger"
    );
}

#[test]
fn a_saved_cloud_chat_never_loses_its_id_or_falls_back_to_its_icon() {
    assert_eq!(
        retained_computer_chat(Some("codex"), "codex", Some("session-7")),
        Some(("codex".to_owned(), Some("session-7".to_owned())))
    );
    assert_eq!(
        retained_computer_chat(Some("codex"), "codex", Some("byo-session-1")),
        Some(("codex".to_owned(), Some("byo-session-1".to_owned())))
    );
    assert_eq!(
        retained_computer_chat(Some("removed"), "codex", Some("saved")),
        None
    );
    assert_eq!(
        retained_computer_chat(None, "copilot", None),
        Some(("github-copilot".to_owned(), None))
    );
    assert_eq!(
        retained_computer_chat(None, "puppyone-cloud-agent", None),
        None
    );
}

#[test]
fn the_menu_card_and_status_row_say_what_the_chosen_cli_waits_on() {
    let card = |store: ComputerAgentStore, selected: Option<&str>| {
        let mut cx = TestAppContext::single();
        let entity = cx.new(|_| store);
        cx.update(|cx| {
            build_cloud_menu_notice(PROJECT, "Cloud computer", selected, &entity, cx)
                .expect("a card")
        })
    };
    let row = |store: &ComputerAgentStore| {
        status_row_for(store, PROJECT, "codex", "Cloud computer", false)
    };

    // The hosted Agent: billed to PuppyOne credits, nothing to set up.
    assert_eq!(card(reached(&[]), None).selector, "cloud-hosted-notice");

    // Signed in there: the card says so; no status row.
    let store = reached(&["codex"]);
    assert!(row(&store).is_none());
    let notice = card(store, Some("codex"));
    assert_eq!(notice.selector, "cloud-computer-ready");
    assert_eq!(
        notice.heading.as_deref(),
        Some(
            tf(
                "cloud.agentCompute.billing.byo",
                &[("plan", Arg::Text(plan_name("codex")))]
            )
            .as_str()
        )
    );

    // Kept by the Server but not signed in there: the sign-in, in a terminal.
    let store = reached(&["claude"]);
    let status = row(&store).expect("a row");
    assert!(matches!(
        status.actions.as_slice(),
        [StatusAction::SignIn { .. }, StatusAction::CheckAgain]
    ));
    let notice = card(store, Some("codex"));
    assert_eq!(notice.selector, "cloud-computer-sign-in");
    assert!(notice.setup.is_some());

    // Its sign-in terminal is open.
    let mut store = reached(&["claude"]);
    let step = store.agents_mut().request_sign_in(PROJECT, "codex", None);
    assert_eq!(
        step.sign_in.map(|s| s.launcher).as_deref(),
        Some("codex --sign-in")
    );
    assert_eq!(
        row(&store).map(|r| r.actions),
        Some(vec![StatusAction::CheckAgain])
    );
    assert_eq!(
        card(store, Some("codex")).selector,
        "cloud-computer-signing-in"
    );

    // Waking: one busy line, no sign-in yet.
    let mut store = ComputerAgentStore::default();
    store.lab_set_state(PROJECT, ComputerState::Reaching);
    assert_eq!(row(&store).map(|r| r.tone), Some(StatusTone::Busy));
    assert_eq!(
        card(store, Some("codex")).selector,
        "cloud-computer-loading"
    );

    // A computer made before cloud computers ran a Server.
    let mut store = ComputerAgentStore::default();
    store.lab_set_state(PROJECT, ComputerState::NoServer);
    assert_eq!(
        row(&store).map(|r| (r.tone, r.actions)),
        Some((StatusTone::Failed, vec![StatusAction::CheckAgain]))
    );
    assert_eq!(
        card(store, Some("codex")).selector,
        "cloud-computer-no-host"
    );

    // It failed: Retry.
    let mut store = ComputerAgentStore::default();
    store.lab_set_state(PROJECT, ComputerState::Failed("boom".into()));
    assert_eq!(
        row(&store).map(|r| r.actions),
        Some(vec![StatusAction::Retry])
    );
    assert!(card(store, Some("codex")).is_error);
}

#[gpui::test]
fn choosing_a_cli_wakes_its_computer_and_offers_the_servers_models(cx: &mut TestAppContext) {
    let computer = computer(false, &["codex"]);
    let store = store_on(cx);
    cx.update(|cx| install(&store, &computer, cx));

    // Reading the computer wakes nothing.
    store.update(cx, |s, cx| s.probe_status(PROJECT, cx));
    settle(cx, "status read", |cx| {
        store.read_with(cx, |s, _| {
            s.project(PROJECT)
                .is_some_and(|p| matches!(&p.state, ComputerState::Observed(row) if row.power == po_client::application::computers::cloud::ComputeStatus::Asleep))
        })
    });
    assert_eq!(computer.cloud.opened.load(Ordering::SeqCst), 0);

    // Choosing Codex wakes it and asks its Server what it runs.
    store.update(cx, |s, cx| {
        s.select_agent(PROJECT, Some("codex".into()), cx)
    });
    settle(cx, "Codex ready", |cx| {
        store.read_with(cx, |s, _| s.readiness(PROJECT, "codex") == Readiness::Ready)
    });
    assert_eq!(computer.cloud.opened.load(Ordering::SeqCst), 1);
    let model = store.read_with(cx, |s, _| {
        s.project(PROJECT).unwrap().controls_for("codex", None)[0]
            .value
            .clone()
    });
    assert_eq!(model, Some(TestCloudServer::model("codex")));
    // Claude Code is kept there but nobody signed it in.
    assert_eq!(
        store.read_with(cx, |s, _| s.readiness(PROJECT, "claude")),
        Readiness::NeedsSignIn
    );
}

#[gpui::test]
fn a_cli_signs_in_in_a_terminal_on_its_computer(cx: &mut TestAppContext) {
    let computer = computer(true, &["codex"]);
    let store = store_on(cx);
    cx.update(|cx| install(&store, &computer, cx));
    let opened: Arc<Mutex<Vec<SignIn>>> = Arc::default();
    {
        let opened = opened.clone();
        cx.update(|cx| {
            cx.subscribe(&store, move |_, OpenSignIn(sign_in), _| {
                opened.lock().unwrap().push(sign_in.clone())
            })
            .detach()
        });
    }

    // Asked before the computer answers: the terminal opens once it does.
    store.update(cx, |s, cx| s.request_sign_in(PROJECT, "copilot", cx));
    settle(cx, "sign-in opened", |_| !opened.lock().unwrap().is_empty());
    let sign_in = opened.lock().unwrap()[0].clone();
    assert_eq!(sign_in.agent, "github-copilot");
    assert_eq!(sign_in.launcher, "github-copilot --sign-in");
    assert_eq!(sign_in.project, PROJECT);
    assert_eq!(
        store.read_with(cx, |s, _| s.readiness(PROJECT, "copilot")),
        Readiness::SigningIn
    );

    // The terminal ended without a sign-in: still needs one.
    store.update(cx, |s, cx| s.sign_in_ended(PROJECT, "github-copilot", cx));
    settle(cx, "asked again", |cx| {
        store.read_with(cx, |s, _| {
            s.readiness(PROJECT, "github-copilot") == Readiness::NeedsSignIn
        })
    });

    // Signed in there this time: ready, nothing else opens.
    store.update(cx, |s, cx| s.request_sign_in(PROJECT, "github-copilot", cx));
    cx.run_until_parked();
    computer.host.sign_in("github-copilot");
    store.update(cx, |s, cx| s.sign_in_ended(PROJECT, "github-copilot", cx));
    settle(cx, "signed in", |cx| {
        store.read_with(cx, |s, _| {
            s.readiness(PROJECT, "github-copilot") == Readiness::Ready
        })
    });
    assert_eq!(opened.lock().unwrap().len(), 2);
}

#[gpui::test]
fn replacing_the_picked_device_or_folder_does_not_redirect_a_turn(cx: &mut TestAppContext) {
    use po_server_runtime::testing::{DEVICE, FOLDER};

    let computer = computer(true, &["codex"]);
    let store = store_on(cx);
    cx.update(|cx| install(&store, &computer, cx));
    for (device, folder) in [(DEVICE, "old-folder"), ("old-device", FOLDER)] {
        let port = cx.update(|cx| {
            store.update(cx, |s, _| {
                s.seed_reached(
                    PROJECT,
                    CloudComputerEndpoint {
                        device_id: device.into(),
                        folder_id: folder.into(),
                        ..cloud_endpoint()
                    },
                    vec![offered("codex")],
                );
            });
            store::computer_port(
                &store,
                PROJECT,
                AgentChoice {
                    agent: "codex".into(),
                    ..Default::default()
                },
                cx,
            )
            .unwrap()
        });
        let turn = SubmitTurn {
            request_id: "turn-1".into(),
            parts: vec![InputPart::Text {
                text: "hello".into(),
            }],
            ..Default::default()
        };
        assert_eq!(
            port.submit(turn).unwrap_err().code,
            SessionPortErrorCode::Conflict
        );
    }
    assert!(computer.host.turns.lock().unwrap().is_empty());
}

#[gpui::test]
fn a_turn_the_server_refuses_asks_for_the_clis_sign_in(cx: &mut TestAppContext) {
    let computer = computer(true, &["codex"]);
    let store = store_on(cx);
    cx.update(|cx| install(&store, &computer, cx));
    let port = cx
        .update(|cx| {
            store::computer_port(
                &store,
                PROJECT,
                AgentChoice {
                    agent: "claude".into(),
                    model: None,
                    effort: None,
                },
                cx,
            )
        })
        .expect("a port");
    let turn = SubmitTurn {
        request_id: "turn-1".into(),
        parts: vec![InputPart::Text {
            text: "hello".into(),
        }],
        ..SubmitTurn::default()
    };
    let error = port.submit(turn).expect_err("not signed in there");
    assert_eq!(error.code, SessionPortErrorCode::Unauthorized);
    assert_eq!(
        error.message,
        tf(
            "cloud.computer.signInNeeded",
            &[("agent", Arg::Text(agent_label("claude")))]
        )
    );
    settle(cx, "the store heard", |cx| {
        store.read_with(cx, |s, _| {
            s.readiness(PROJECT, "claude") == Readiness::NeedsSignIn
        })
    });
    assert!(computer.host.turns.lock().unwrap().is_empty());
}

#[gpui::test]
fn signed_out_of_cloud_a_cli_chat_says_so(cx: &mut TestAppContext) {
    let store = store_on(cx);
    store.update(cx, |s, _| s.set_access_factory(Some(Arc::new(|| None))));
    let error = cx
        .update(|cx| {
            store::computer_port(
                &store,
                PROJECT,
                AgentChoice {
                    agent: "codex".into(),
                    model: None,
                    effort: None,
                },
                cx,
            )
        })
        .err();
    assert_eq!(
        error.as_deref(),
        Some(crate::localization::t(
            "cloud.agentCompute.error.signInCloudFirst"
        ))
    );
}
