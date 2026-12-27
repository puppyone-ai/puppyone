use super::*;
use crate::agent::contract::{
    dto::DraftReference,
    local_installation::Installation,
    runtime::Runtime,
    session_port::{
        DurableRun, DurableRunState, InputPart, MachineCapabilities, ProviderCapability,
        SessionCommand, SessionPortError, SessionSummary, SubmitTurn,
    },
};
use crate::features::{desktop_agent::AgentChats, settings::AgentRoutePreference};
use po_client::server_access::agent_session::{
    Channel1Handler,
    protocol::{AgentSessionRequest as Request, AgentSessionResponse as Response},
};
use gpui::{TestAppContext, VisualTestContext};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

const RUNTIMES: [&str; 3] = ["codex", "claude", "cursor"];

#[derive(Default)]
struct TestAgentService(Mutex<Vec<SubmitTurn>>);

impl Channel1Handler for TestAgentService {
    fn handle_with_root(
        &self,
        _: &str,
        _: Option<PathBuf>,
        request: Request,
    ) -> Result<Response, SessionPortError> {
        match request {
            Request::Capabilities { runtime_id, .. } => {
                // Before a draft picks an agent, the client asks for the whole catalog.
                let providers = RUNTIMES
                    .into_iter()
                    .filter(|id| runtime_id.as_deref().is_none_or(|wanted| wanted == *id))
                    .map(|id| ProviderCapability {
                        id: id.into(),
                        display_name: id.into(),
                        models: if id == "claude" {
                            vec!["Sonnet".into(), "Opus".into()]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    })
                    .collect();
                Ok(Response::Capabilities {
                    capabilities: MachineCapabilities::local(providers, true, true),
                })
            }
            Request::ResolveWorkspaceReferences { .. } => Ok(Response::References {
                references: vec![DraftReference {
                    id: "canvas".into(),
                    display_name: "canvas.rs".into(),
                    relative_path: Some("canvas.rs".into()),
                    ..Default::default()
                }],
            }),
            Request::Submit { turn } => {
                let run = DurableRun {
                    id: "run".into(),
                    session_id: "claude-session".into(),
                    request_id: turn.request_id.clone(),
                    provider_id: turn.provider_id.clone(),
                    prompt: turn.prompt_text(),
                    state: DurableRunState::Succeeded,
                    ..Default::default()
                };
                self.0.lock().unwrap().push(turn);
                Ok(Response::Run { run })
            }
            Request::GetRuns { session_id } if session_id == "claude-session" => {
                let turns = self.0.lock().unwrap();
                Ok(Response::Runs {
                    session: turns.first().map(|created| SessionSummary {
                        id: session_id,
                        provider_id: created.provider_id.clone(),
                        ..Default::default()
                    }),
                    runs: vec![],
                })
            }
            _ => Err(SessionPortError::unsupported("unexpected request")),
        }
    }
}

#[test]
fn creative_agent_service_lists_agents_before_a_runtime_is_selected() {
    let request = Request::Capabilities {
        runtime_id: None,
        refresh: false,
        catalog: None,
    };
    let response = TestAgentService::default()
        .handle_with_root("", None, request)
        .unwrap();
    let Response::Capabilities { capabilities } = response else {
        panic!("expected a provider catalog");
    };
    let ids: Vec<_> = capabilities
        .providers
        .iter()
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(ids, RUNTIMES);
}

#[track_caller]
fn wait(w: &mut VisualTestContext, condition: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..400 {
        w.run_until_parked();
        if condition(w) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("Creative chat did not settle");
}

fn click(w: &mut VisualTestContext, selector: &'static str) {
    w.run_until_parked();
    let pos = w
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
        .center();
    w.simulate_click(pos, Default::default());
    w.run_until_parked();
}

#[gpui::test]
fn an_external_style_change_opens_the_saved_folder_not_another_builtin_draft(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let (editor, prefs, store, original) = editor_test(cx, tmp.path());
    let mut personal = Draft::open(tmp.path(), "paper", true).unwrap();
    let item = personal.save("My style").unwrap();
    let handle = cx.update(|cx| cx.windows()[0]);
    let w = &mut VisualTestContext::from_window(handle, cx);
    w.update(|win, cx| {
        store.update(cx, |s, _| s.keep_creative(item));
        wear(&personal.id, &prefs, cx);
        editor.update(cx, |s, cx| {
            s.chats = AgentChats::with_test_engine(Arc::new(TestAgentService::default()));
            s.follow_selection(win, cx);
        });
    });
    wait(w, |w| {
        w.update(|_, cx| editor.read(cx).draft.as_ref().unwrap().id == personal.id)
    });
    assert_ne!(original, personal.id);
    assert!(w.debug_bounds("creative-color-accent").is_none());
    w.update(|_, cx| {
        let s = editor.read(cx);
        let chat = s.chat.as_ref().unwrap().conversation().read(cx);
        assert_eq!(
            chat.controller()
                .workspace_root()
                .as_deref()
                .map(std::path::Path::new),
            Some(personal.folder().as_path())
        );
    });
}

#[gpui::test]
fn creative_switches_agents_and_sends_the_model_chosen_in_the_menu(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let host = Arc::new(TestAgentService::default());
    let (editor, prefs, _, id) = editor_test(cx, tmp.path());
    let handle = cx.update(|cx| cx.windows()[0]);
    let w = &mut VisualTestContext::from_window(handle, cx);
    wait(w, |w| {
        w.update(|_, cx| {
            !crate::features::local_agents::installation_store(cx)
                .read(cx)
                .scanning
        })
    });
    w.update(|win, cx| {
        prefs.update(cx, |store, cx| {
            store.change(
                |p| {
                    p.agent_routing.selected_runtime_id = Some("codex".into());
                    p.agent_routing.routes.insert(
                        "claude".into(),
                        AgentRoutePreference {
                            model_id: Some("Sonnet".into()),
                            ..Default::default()
                        },
                    );
                    p.local_agents.hidden_agent_ids = vec!["cursor".into()];
                },
                cx,
            )
        });
        editor.update(cx, |s, cx| {
            s.chats = AgentChats::with_test_engine(host.clone());
            s.installations = RUNTIMES
                .into_iter()
                .map(|id| Installation {
                    runtime: Runtime::from_static(id),
                    id,
                    label: id.into(),
                    executable: Default::default(),
                    chat: true,
                })
                .collect();
            s.start_chat(win, cx);
        });
    });
    let state = |w: &mut VisualTestContext| {
        w.update(|_, cx| {
            editor
                .read(cx)
                .chat
                .as_ref()
                .unwrap()
                .conversation()
                .read(cx)
                .controller()
                .snapshot()
        })
    };
    wait(w, |w| {
        w.debug_bounds("agent-unified-picker:codex").is_some()
    });
    click(w, "agent-composer-input");
    w.simulate_input("new colors");
    w.run_until_parked();
    assert_eq!(state(w).draft, "new colors");
    click(w, "creative-style-default");
    assert!(w.debug_bounds("creative-color-accent").is_none());
    click(w, "creative-style-paper");
    wait(w, |w| w.debug_bounds("creative-color-accent").is_some());
    assert!(state(w).draft.is_empty());
    w.update(|_, cx| {
        let d = editor.read(cx).draft.as_ref().unwrap();
        assert_eq!(d.base, "paper");
        assert_ne!(d.id, id);
        let t = editor.read(cx).templates.read(cx);
        assert_eq!(t.workbench_choice(None), Some("paper"));
        assert_eq!(current(&prefs.read(cx).state), "default");
        assert!(Arc::ptr_eq(
            &t.skin(None),
            t.catalog.bundles["paper"].appearance(t.dark)
        ));
    });
    click(w, "creative-style-default");
    assert_eq!(state(w).draft, "new colors");
    w.update(|_, cx| {
        let controller = editor
            .read(cx)
            .chat
            .as_ref()
            .unwrap()
            .conversation()
            .read(cx)
            .controller();
        drop(controller.command(SessionCommand::AddWorkspacePaths {
            paths: vec!["canvas.rs".into()],
        }));
    });
    wait(w, |w| state(w).draft_mentions.len() == 1);
    let before = state(w);
    assert!(before.draft.contains("new colors"));
    // Even an Agent with no model list has a way out.
    click(w, "agent-unified-picker:codex");
    assert!(w.debug_bounds("agent-unified-agent-cursor").is_none());
    click(w, "agent-unified-agent-claude");
    wait(w, |w| {
        w.debug_bounds("agent-unified-picker:Sonnet").is_some()
    });
    let switched = state(w);
    assert_eq!(switched.selected_provider_id.as_deref(), Some("claude"));
    assert_eq!(switched.draft, before.draft);
    assert_eq!(switched.draft_mentions, before.draft_mentions);
    assert_eq!(switched.references[0].id, "canvas");
    assert_eq!(switched.session_id, None);
    assert!(host.0.lock().unwrap().is_empty());
    // The same menu stays open to pick the new Agent's model.
    click(w, "agent-unified-model-1");
    wait(w, |w| w.debug_bounds("agent-unified-picker:Opus").is_some());
    w.simulate_keystrokes("escape");
    click(w, "agent-composer-action");
    // The TestAgentService announces the session and acknowledges the queued draft in
    // separate events. Wait for both before inspecting the committed turn.
    wait(w, |w| {
        w.update(|_, cx| editor.read(cx).draft.as_ref().unwrap().session.is_some())
            && state(w).draft.is_empty()
    });
    assert!(w.debug_bounds("creative.tokyo").is_none());
    assert!(w.debug_bounds("agent-empty-state").is_none());
    assert!(state(w).draft.is_empty());
    let turns = host.0.lock().unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].provider_id.as_deref(), Some("claude"));
    assert_eq!(turns[0].model_id.as_deref(), Some("Opus"));
    assert!(
        turns[0]
            .parts
            .iter()
            .any(|p| matches!(p, InputPart::StagedReference { id } if id == "canvas"))
    );
    drop(turns);
    let reopened = Draft::open(tmp.path(), &id, false).unwrap();
    assert_eq!(reopened.runtime.as_deref(), Some("claude"));
    assert_eq!(reopened.session.as_deref(), Some("claude-session"));
    w.update(|_, cx| {
        let defaults = &prefs.read(cx).state.agent_routing;
        assert_eq!(defaults.selected_runtime_id.as_deref(), Some("codex"));
        assert_eq!(
            defaults.routes["claude"].model_id.as_deref(),
            Some("Sonnet")
        );
        assert_eq!(
            reopened
                .routing("claude", defaults)
                .preferred_route
                .model_id
                .as_deref(),
            Some("Opus")
        );
    });

    // Switching after a turn opens a different chat, not a rebind of its ID.
    click(w, "agent-unified-picker:Opus");
    click(w, "agent-unified-agent-codex");
    wait(w, |w| {
        w.debug_bounds("agent-unified-picker:codex").is_some()
    });
    assert!(state(w).agent.unwrap().session.is_none());
    click(w, "agent-unified-agent-claude");
    wait(w, |w| {
        let agent = state(w).agent.unwrap();
        agent.session.is_some_and(|s| s.id == "claude-session")
            && agent.selected_model.as_deref() == Some("Opus")
    });
    assert_eq!(host.0.lock().unwrap().len(), 1);
}
