use super::*;
use crate::agent::contract::session_port::ProviderCapability;
use crate::server_access::agent_session::protocol::{
    AgentSessionRequest, AgentSessionResponse, WireRequest, WireResponse,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Pause a real Channel 1 history reply, without depending on worker timing.
struct SavedChat {
    replies: Mutex<std::sync::mpsc::Receiver<AgentSessionResponse>>,
    requests: Mutex<Vec<AgentSessionRequest>>,
}

impl Channel1Handler for SavedChat {
    fn handle_with_root(
        &self,
        _: &str,
        _: Option<PathBuf>,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        self.requests.lock().unwrap().push(request);
        self.replies
            .lock()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| SessionPortError::unavailable("Unexpected request"))
    }
}

fn saved_chat() -> (
    AgentClient,
    std::sync::mpsc::Sender<AgentSessionResponse>,
    Arc<SavedChat>,
) {
    let (tx, replies) = std::sync::mpsc::channel();
    let host = Arc::new(SavedChat {
        replies: Mutex::new(replies),
        requests: Mutex::default(),
    });
    let port = AgentClient::duplex_service(
        host.clone(),
        "folder".into(),
        Arc::new(|_| Some("/workspace".into())),
        MachineKind::RemoteComputer,
        None,
    );
    (port, tx, host)
}

fn saved(id: &str, agent: &str) -> SessionSummary {
    SessionSummary {
        id: id.into(),
        provider_id: Some(agent.into()),
        ..Default::default()
    }
}

#[test]
fn opening_is_not_a_draft_even_before_the_first_reply_and_empty_history_is_conclusive() {
    use crate::application::chat::session::UnifiedSessionController;
    use crate::wake::Wake;
    let (port, replies, host) = saved_chat();
    // A stale capability snapshot must not supply the missing identity.
    *port.shared.cached_capabilities.lock().unwrap() =
        Some(MachineCapabilities::remote_computer(vec![
            ProviderCapability {
                id: "puppyone-agent".into(),
                ..Default::default()
            },
        ]));
    let (wake, _changes) = Wake::channel();
    let (notify, changed) = std::sync::mpsc::channel();
    let unsubscribe = port
        .subscribe_wake(Arc::new(move || {
            let _ = notify.send(());
        }))
        .unwrap();
    port.restore_saved_session("s".into(), None).unwrap();
    let controller =
        UnifiedSessionController::new(Arc::new(port.clone()), Some("s".into()), None, wake);
    let state = controller.snapshot();
    assert!(matches!(
        state.binding_mode,
        SessionBindingMode::Restoring { .. }
    ));
    assert!(
        state.loading && state.active_provider().is_none() && state.selected_provider_id.is_none()
    );
    controller.set_draft("keep me".into());
    assert_eq!(
        controller.submit_draft().unwrap_err().code,
        SessionPortErrorCode::Conflict
    );
    assert_eq!(controller.snapshot().draft, "keep me");
    assert_eq!(
        port.submit(SubmitTurn::default()).unwrap_err().code,
        SessionPortErrorCode::Conflict
    );
    replies
        .send(AgentSessionResponse::Runs {
            session: Some(saved("s", "antigravity")),
            runs: vec![],
        })
        .unwrap();
    changed
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("restore woke the view");
    unsubscribe();
    port.select_provider("puppyone-agent");
    let state = controller.snapshot();
    assert_eq!(
        state.binding_mode,
        SessionBindingMode::BoundSaved {
            session_id: "s".into(),
            runtime_id: "antigravity".into()
        }
    );
    assert_eq!(state.selected_provider_id.as_deref(), Some("antigravity"));
    assert!(state.active_provider().is_none() && state.runs_empty);
    assert!(matches!(
        host.requests.lock().unwrap().as_slice(),
        [AgentSessionRequest::GetRuns { .. }]
    ));
}

#[test]
fn a_legacy_server_must_confirm_the_exact_entry_and_a_failed_restore_can_retry() {
    let (port, replies, host) = saved_chat();
    let legacy = || AgentSessionResponse::Runs {
        session: None,
        runs: vec![DurableRun {
            session_id: "s".into(),
            provider_id: Some("puppyone-agent".into()),
            state: DurableRunState::Succeeded,
            ..Default::default()
        }],
    };
    replies.send(legacy()).unwrap();
    replies
        .send(AgentSessionResponse::Sessions {
            sessions: vec![saved("other", "codex")],
        })
        .unwrap();
    assert_eq!(
        port.open_saved_session("s", None).unwrap_err().code,
        SessionPortErrorCode::NotFound
    );
    assert!(
        port.status(None)
            .diagnostic
            .is_some_and(|d| d.blocking && d.retryable)
    );
    assert!(port.submit(SubmitTurn::default()).is_err());
    replies.send(legacy()).unwrap();
    replies
        .send(AgentSessionResponse::Sessions {
            sessions: vec![saved("other", "codex"), saved("s", "antigravity")],
        })
        .unwrap();
    port.retry().unwrap();
    let status = port.status(None);
    assert!(status.diagnostic.is_none());
    assert_eq!(status.runtime_id.as_deref(), Some("antigravity"));
    assert_eq!(host.requests.lock().unwrap().len(), 4);
}

#[test]
fn a_wrong_chat_or_conflicting_saved_hint_never_enables_submission() {
    for header in [saved("wrong", "codex"), saved("s", "antigravity")] {
        let (port, replies, host) = saved_chat();
        replies
            .send(AgentSessionResponse::Runs {
                session: Some(header),
                runs: vec![],
            })
            .unwrap();
        assert_eq!(
            port.open_saved_session("s", Some("codex"))
                .unwrap_err()
                .code,
            SessionPortErrorCode::Conflict
        );
        assert!(port.restoring());
        assert_eq!(port.bound_session_id().as_deref(), Some("s"));
        assert!(port.submit(SubmitTurn::default()).is_err());
        assert!(
            port.control("run", SessionControlAction::Steer { text: "no".into() })
                .is_err()
        );
        assert_eq!(host.requests.lock().unwrap().len(), 1);
    }
}

#[test]
fn a_foreign_receipt_is_not_adopted_or_retried() {
    for (session, agent) in [("other", "codex"), ("s", "antigravity")] {
        let (port, replies, host) = saved_chat();
        replies
            .send(AgentSessionResponse::Runs {
                session: Some(saved("s", "codex")),
                runs: vec![],
            })
            .unwrap();
        port.open_saved_session("s", None).unwrap();
        replies
            .send(AgentSessionResponse::Run {
                run: DurableRun {
                    session_id: session.into(),
                    provider_id: Some(agent.into()),
                    request_id: "once".into(),
                    state: DurableRunState::Succeeded,
                    ..Default::default()
                },
            })
            .unwrap();
        let error = port
            .submit(SubmitTurn {
                request_id: "once".into(),
                parts: vec![InputPart::Text {
                    text: "next".into(),
                }],
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(error.code, SessionPortErrorCode::OutcomeUnknown);
        let status = port.status(None);
        assert!(status.runs_empty);
        assert_eq!(status.session_id.as_deref(), Some("s"));
        assert_eq!(status.runtime_id.as_deref(), Some("codex"));
        assert_eq!(host.requests.lock().unwrap().len(), 2);
    }
}

struct DroppedReply(AtomicU64);
impl Channel1Connector for DroppedReply {
    fn machine_kind(&self) -> MachineKind {
        MachineKind::RemoteComputer
    }
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        let attempt = self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let (client, server) = tokio::io::duplex(8192);
            tokio::spawn(async move {
                let mut server = BufReader::new(server);
                let mut line = String::new();
                server.read_line(&mut line).await.unwrap();
                let request: WireRequest = serde_json::from_str(&line).unwrap();
                if attempt == 0 {
                    assert!(matches!(
                        request.request,
                        AgentSessionRequest::Submit { .. }
                    ));
                    return;
                }
                let AgentSessionRequest::Receipt { request_id } = request.request else {
                    panic!("only a receipt lookup is safe after dispatch");
                };
                let receipt = WireResponse {
                    id: request.id,
                    error: None,
                    push: None,
                    result: Some(AgentSessionResponse::Receipt {
                        run: Some(DurableRun {
                            id: "accepted".into(),
                            session_id: "s".into(),
                            request_id,
                            state: DurableRunState::Succeeded,
                            ..Default::default()
                        }),
                    }),
                };
                let mut line = serde_json::to_vec(&receipt).unwrap();
                line.push(b'\n');
                server.get_mut().write_all(&line).await.unwrap();
            });
            Ok(AgentSessionClient::new(client))
        })
    }
}

#[test]
fn reconnects_to_read_the_receipt_after_submit_loses_the_reply() {
    let connector = Arc::new(DroppedReply(AtomicU64::new(0)));
    let port = AgentClient::from_connector(connector.clone());
    let run = port
        .submit(SubmitTurn {
            request_id: "unique".into(),
            parts: vec![InputPart::Text {
                text: "once".into(),
            }],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(run.id, "accepted");
    assert_eq!(run.request_id, "unique");
    assert_eq!(connector.0.load(Ordering::SeqCst), 2);
}

/// The last text was delivered, but the transport disappeared before the final push.
struct LostTerminal(AtomicU64);
impl Channel1Connector for LostTerminal {
    fn machine_kind(&self) -> MachineKind {
        MachineKind::Local
    }
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        let attempt = self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let (client, server) = tokio::io::duplex(8192);
            tokio::spawn(async move {
                let mut server = BufReader::new(server);
                let mut run = DurableRun {
                    id: "job".into(),
                    session_id: "chat".into(),
                    request_id: "once".into(),
                    state: DurableRunState::Running,
                    sequence: 7,
                    assistant_text: "answer".into(),
                    ..Default::default()
                };
                for op in 0..if attempt == 0 { 2 } else { 1 } {
                    let mut line = String::new();
                    server.read_line(&mut line).await.unwrap();
                    let wire: WireRequest = serde_json::from_str(&line).unwrap();
                    let result = match (attempt, op, wire.request) {
                        (0, 0, AgentSessionRequest::Submit { .. }) => {
                            AgentSessionResponse::Run { run: run.clone() }
                        }
                        (0, 1, AgentSessionRequest::SubscribeEvents { after_seq: 7, .. }) => {
                            AgentSessionResponse::Subscribed {
                                subscription_id: "sub".into(),
                            }
                        }
                        (1, 0, AgentSessionRequest::Receipt { request_id }) => {
                            assert_eq!(request_id, "once");
                            run.sequence += 1;
                            run.state = DurableRunState::Succeeded;
                            AgentSessionResponse::Receipt {
                                run: Some(run.clone()),
                            }
                        }
                        _ => panic!("recovery must only read the accepted request's receipt"),
                    };
                    let reply = WireResponse {
                        id: wire.id,
                        error: None,
                        push: None,
                        result: Some(result),
                    };
                    let mut frame = serde_json::to_vec(&reply).unwrap();
                    frame.push(b'\n');
                    server.get_mut().write_all(&frame).await.unwrap();
                }
            });
            Ok(AgentSessionClient::new(client).with_negotiated_protocol(2, Vec::new()))
        })
    }
}

#[test]
fn a_lost_terminal_push_reconciles_without_resending_the_turn() {
    let connector = Arc::new(LostTerminal(AtomicU64::new(0)));
    let port = AgentClient::from_connector(connector.clone());
    let (wake, notified) = std::sync::mpsc::channel();
    let unsubscribe = port
        .subscribe_wake(Arc::new(move || {
            let _ = wake.send(());
        }))
        .unwrap();
    let receipt = port
        .submit(SubmitTurn {
            request_id: "once".into(),
            parts: vec![InputPart::Text {
                text: "test".into(),
            }],
            ..Default::default()
        })
        .unwrap();
    assert!(receipt.state.is_active());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while port.status(Some("chat")).running {
        notified
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("stale running badge after a lost terminal push");
    }
    let display = port.shared.sessions.current_projection(Some("chat"));
    assert!(display.running_turn().is_none());
    assert_eq!(display.messages.last().unwrap().text, "answer");
    assert!(!display.messages.last().unwrap().streaming);
    assert_eq!(connector.0.load(Ordering::SeqCst), 2);
    unsubscribe();
}

/// A Server with `antigravity` and `codex`, where `claude` is installed
/// but signed out. `answers_one` is a Server that understands the
/// per-runtime question; one that predates it answers with everything.
struct Machine {
    revision: tokio::sync::watch::Sender<u64>,
    answers_one: bool,
    sign_out: Mutex<Option<bool>>,
    asked: Mutex<Vec<(Option<String>, bool)>>,
}

impl crate::server_access::agent_session::Channel1Handler for Machine {
    fn catalog_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        Some(self.revision.subscribe())
    }

    fn handle_with_root(
        &self,
        _folder: &str,
        _root: Option<std::path::PathBuf>,
        request: AgentSessionRequest,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        let AgentSessionRequest::Capabilities {
            catalog: _,
            runtime_id,
            refresh,
        } = request
        else {
            return Err(SessionPortError::unsupported("only capabilities"));
        };
        self.asked
            .lock()
            .unwrap()
            .push((runtime_id.clone(), refresh));
        let provider = |id: &str, model: &str| ProviderCapability {
            id: id.into(),
            display_name: id.into(),
            models: vec![model.into()],
            ..ProviderCapability::default()
        };
        let mut caps = MachineCapabilities::local(
            vec![
                provider("antigravity", "gemini-3"),
                provider("codex", "gpt-5.5"),
            ],
            true,
            true,
        );
        if let Some(recovers) = *self.sign_out.lock().unwrap() {
            use crate::agent::contract::session_port::AgentListing;
            let signed_in = refresh && recovers;
            caps.agent_list = Some(
                caps.providers
                    .iter()
                    .map(|p| AgentListing {
                        id: p.id.clone(),
                        display_name: p.display_name.clone(),
                        icon_key: None,
                        availability: if p.id == "antigravity" && !signed_in {
                            AgentAvailability::SignInRequired
                        } else {
                            AgentAvailability::Ready
                        },
                        can_sign_in: false,
                    })
                    .collect(),
            );
            if !signed_in {
                caps.providers.retain(|p| p.id != "antigravity");
            }
        }
        if let Some(id) = runtime_id.filter(|_| self.answers_one) {
            caps.providers.retain(|p| p.id == id);
            caps.runtime_readiness = Some(Box::new(if id == "claude" {
                RuntimeReadiness {
                    runtime_id: Some(id.clone()),
                    provider: id,
                    status: "installed-not-authenticated".into(),
                    code: "AUTHENTICATION_REQUIRED".into(),
                    message: "Sign in to Claude Code.".into(),
                    ..RuntimeReadiness::default()
                }
            } else {
                RuntimeReadiness {
                    runtime_id: Some(id.clone()),
                    provider: id,
                    status: "ready".into(),
                    code: "READY".into(),
                    ..RuntimeReadiness::default()
                }
            }));
        }
        Ok(AgentSessionResponse::Capabilities { capabilities: caps })
    }
}

fn client_of(answers_one: bool) -> (AgentClient, Arc<Machine>) {
    let machine = Arc::new(Machine {
        revision: tokio::sync::watch::channel(0).0,
        answers_one,
        sign_out: Mutex::default(),
        asked: Mutex::default(),
    });
    let client = AgentClient::duplex_service(
        machine.clone(),
        "/workspace".into(),
        Arc::new(|_| Some("/workspace".into())),
        MachineKind::Local,
        Some("/workspace".into()),
    );
    (client, machine)
}

fn models(inspection: &RuntimeInspection) -> Vec<String> {
    inspection.models.iter().map(|m| m.id.clone()).collect()
}

/// A model check asks the Server about that one Agent, passes `refresh`
/// on, and gets that Agent's models or the reason it cannot run here
/// (a sign-in), never another Agent's.
#[test]
fn a_model_check_asks_about_its_agent_alone() {
    let (client, machine) = client_of(true);
    let codex = client.inspect_runtime("codex", true).unwrap();
    assert_eq!(models(&codex), ["gpt-5.5"]);
    assert_eq!(codex.selected_runtime_id.as_deref(), Some("codex"));
    assert_eq!(codex.readiness.unwrap().code, "READY");

    let claude = client.inspect_runtime("claude", false).unwrap();
    assert!(claude.models.is_empty(), "never another Agent's models");
    assert!(claude.runtime.is_none());
    assert_eq!(claude.selected_runtime_id.as_deref(), Some("claude"));
    assert_eq!(claude.readiness.unwrap().code, "AUTHENTICATION_REQUIRED");

    assert_eq!(
        *machine.asked.lock().unwrap(),
        [
            (Some("codex".to_owned()), true),
            (Some("claude".to_owned()), false)
        ]
    );
}

/// A Server that predates the per-runtime question answers with every
/// Agent: the check keeps only the asked one, and an Agent missing from
/// the answer is a failed check, not the first Agent's models.
#[test]
fn a_model_check_on_an_older_server_keeps_only_its_agent() {
    let (client, _) = client_of(false);
    let codex = client.inspect_runtime("codex", false).unwrap();
    assert_eq!(models(&codex), ["gpt-5.5"]);
    let claude = client.inspect_runtime("claude", false).unwrap();
    assert!(claude.models.is_empty());
    let readiness = claude.readiness.unwrap();
    assert_ne!(readiness.status, "ready");
    assert_eq!(readiness.runtime_id.as_deref(), Some("claude"));
}

/// A chat bound to an Agent reads that Agent's capabilities alone when
/// it prepares or opens a saved conversation; a chat with no Agent yet
/// still reads every Agent.
#[test]
fn a_chat_reads_only_its_own_agents_capabilities() {
    let (client, machine) = client_of(true);
    client.discover(false).unwrap();
    client.select_provider("codex");
    client.discover(true).unwrap();
    let caps = client.capabilities();
    assert_eq!(
        caps.providers
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["codex"]
    );
    assert_eq!(
        *machine.asked.lock().unwrap(),
        [(None, false), (Some("codex".to_owned()), true)]
    );
}

/// The chat's own state never shows another Agent's models when its
/// Agent is missing (signed out): it shows why instead.
#[test]
fn a_signed_out_agent_never_borrows_the_first_agents_models() {
    let mut caps = MachineCapabilities::local(
        vec![ProviderCapability {
            id: "antigravity".into(),
            models: vec!["gemini-3".into()],
            ..ProviderCapability::default()
        }],
        true,
        true,
    );
    let unasked = inspection_from_capabilities(&caps, Some("claude"));
    assert!(unasked.models.is_empty());
    assert!(unasked.runtime.is_none());
    assert!(
        unasked.readiness.is_none(),
        "nothing said yet, nothing shown"
    );
    caps.runtime_readiness = Some(Box::new(RuntimeReadiness {
        runtime_id: Some("claude".into()),
        provider: "claude".into(),
        status: "installed-not-authenticated".into(),
        code: "AUTHENTICATION_REQUIRED".into(),
        ..RuntimeReadiness::default()
    }));
    let told = inspection_from_capabilities(&caps, Some("claude"));
    assert!(told.models.is_empty());
    assert_eq!(told.readiness.unwrap().code, "AUTHENTICATION_REQUIRED");
    // Another runtime's readiness is not this one's.
    assert!(
        inspection_from_capabilities(&caps, Some("codex"))
            .readiness
            .is_none()
    );
    // With no Agent asked, the first one stands (a chat before its pick).
    assert_eq!(
        inspection_from_capabilities(&caps, None)
            .runtime
            .map(|r| r.id),
        Some("antigravity".into())
    );
}

#[test]
fn a_catalog_push_between_request_chunks_preserves_the_request() {
    use crate::server_access::agent_session::{protocol::WirePush, server};
    let (_client, machine) = client_of(false);
    runtime().block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            // The small buffer forces the server to consume the beginning
            // of the second request before we issue the notification.
            let (client, stream) = tokio::io::duplex(8);
            tokio::spawn(server::serve(
                stream,
                machine.clone(),
                "folder".into(),
                Arc::new(|_| Some("/workspace".into())),
                Arc::new(|_| true),
            ));
            let mut client = BufReader::new(client);
            let frame = |id, catalog| {
                let mut bytes = serde_json::to_vec(&WireRequest {
                    id,
                    workspace_session: None,
                    request: AgentSessionRequest::Capabilities {
                        runtime_id: None,
                        refresh: false,
                        catalog,
                    },
                })
                .unwrap();
                bytes.push(b'\n');
                bytes
            };
            let mut line = String::new();
            client.get_mut().write_all(&frame(1, None)).await.unwrap();
            client.read_line(&mut line).await.unwrap();
            assert_eq!(machine.revision.receiver_count(), 0);
            line.clear();
            let opt_in = frame(2, Some(AgentCatalogMode::Detailed));
            client.get_mut().write_all(&opt_in).await.unwrap();
            client.read_line(&mut line).await.unwrap();
            assert_eq!(machine.revision.receiver_count(), 1);
            line.clear();
            let request = frame(3, None);
            client.get_mut().write_all(&request[..16]).await.unwrap();
            machine.revision.send_replace(1);
            client.read_line(&mut line).await.unwrap();
            let push: WireResponse = serde_json::from_str(&line).unwrap();
            assert!(matches!(push.push, Some(WirePush::AgentCatalogChanged)));
            line.clear();
            client.get_mut().write_all(&request[16..]).await.unwrap();
            client.read_line(&mut line).await.unwrap();
            let reply: WireResponse = serde_json::from_str(&line).unwrap();
            assert_eq!(reply.id, 3);
            assert!(reply.result.is_some());
        })
        .await
        .unwrap();
    });
}

#[test]
fn picker_rechecks_a_cached_login_refusal_once_before_offering_a_default() {
    use crate::server_access::agent::channel::CatalogStart;
    let read = |start: CatalogStart, mode| runtime().block_on(start.next(mode)).unwrap().unwrap();
    for recovered in [true, false] {
        let (client, host) = client_of(true);
        *host.sign_out.lock().unwrap() = Some(recovered);
        let open = |refresh| CatalogStart::Load(client.clone(), refresh);
        let catalog = read(open(false), AgentCatalogMode::Detailed);
        assert_eq!(
            host.asked.lock().unwrap().as_slice(),
            &[(None, false), (None, true)]
        );
        assert_eq!(
            catalog.capabilities.providers.iter().any(|p| p.id == "antigravity"),
            recovered
        );
        assert_eq!(host.revision.receiver_count(), 1);
        host.revision.send_replace(1);
        let _ = read(CatalogStart::Follow(catalog.updates), AgentCatalogMode::Detailed);
        let _ = read(open(true), AgentCatalogMode::Detailed);
        let _ = read(open(false), AgentCatalogMode::Summary);
        assert_eq!(
            host.asked.lock().unwrap()[2..],
            [(None, false), (None, true), (None, false)]
        );
    }
    let (client, host) = client_of(true);
    let _ = read(CatalogStart::Load(client, false), AgentCatalogMode::Detailed);
    assert_eq!(host.asked.lock().unwrap().as_slice(), &[(None, false)]);
}

#[test]
fn a_streaming_picker_offers_ready_agents_before_rechecking_other_logins() {
    use crate::server_access::agent::channel::CatalogStart;
    let read = |start: CatalogStart| runtime().block_on(start.next_picker()).unwrap().unwrap();
    let (client, host) = client_of(true);
    *host.sign_out.lock().unwrap() = Some(true);
    let early = read(CatalogStart::Load(client, false));
    assert!(early.checking_logins);
    assert_eq!(early.capabilities.providers.len(), 1);
    assert_eq!(early.capabilities.providers[0].id, "codex");
    assert_eq!(*host.asked.lock().unwrap(), [(None, false)]);
    let settled = read(early.next);
    assert!(!settled.checking_logins);
    assert_eq!(settled.capabilities.providers.len(), 2);
    assert_eq!(host.revision.receiver_count(), 1);
    host.revision.send_replace(1);
    let pushed = read(settled.next);
    assert!(!pushed.checking_logins);
    assert_eq!(*host.asked.lock().unwrap(), [(None, false), (None, true), (None, false)]);
}

#[test]
fn catalog_refresh_and_subscription_use_one_connection_and_do_not_poll() {
    let (client, host) = client_of(false);
    let mut catalog = client
        .agent_catalog(AgentCatalogMode::Detailed, true)
        .unwrap();
    assert_eq!(host.asked.lock().unwrap().as_slice(), &[(None, true)]);
    assert_eq!(host.revision.receiver_count(), 1);
    assert_eq!(catalog.capabilities.providers.len(), 2);
    host.revision.send_replace(1);
    runtime().block_on(async {
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(2), catalog.updates.changed())
                .await
                .unwrap()
        );
    });
    assert_eq!(host.asked.lock().unwrap().len(), 1);
    catalog
        .updates
        .client()
        .agent_catalog(AgentCatalogMode::Detailed, false)
        .unwrap();
    assert_eq!(host.revision.receiver_count(), 1);
    assert_eq!(
        host.asked.lock().unwrap().as_slice(),
        &[(None, true), (None, false)]
    );
}

#[test]
fn a_bound_chat_rejects_another_provider_before_transport_and_never_borrows_controls() {
    let (client, machine) = client_of(false);
    client
        .agent_catalog(AgentCatalogMode::Detailed, false)
        .unwrap();
    client.select_provider("missing");
    assert!(client.status(None).controls.is_empty());
    let error = client
        .submit(SubmitTurn {
            request_id: "stale".into(),
            provider_id: Some("codex".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(error.code, SessionPortErrorCode::Conflict);
    assert_eq!(machine.asked.lock().unwrap().len(), 1);
}

#[test]
fn legacy_capabilities_do_not_opt_in_to_new_push_frames() {
    let (client, host) = client_of(false);
    client.discover(false).unwrap();
    assert_eq!(host.revision.receiver_count(), 0);
}

#[test]
fn project_directory_requires_consistent_complete_groups_and_never_accepts_a_flat_list() {
    let (client, replies, host) = saved_chat();
    let first = || {
        let mut directory = ProjectDirectory::single_folder(
            (0..100).map(|i| saved(&format!("s{i}"), "codex")).collect(),
        );
        directory.revision = "a".into();
        AgentSessionResponse::Projects { directory, next: 100 }
    };
    let last = |revision: &str| AgentSessionResponse::Projects {
        directory: ProjectDirectory {
            revision: revision.into(),
            sessions: vec![SessionSummary { history_only: true, ..saved("hidden", "codex") }],
            projects: vec![],
        },
        next: 0,
    };
    replies.send(first()).unwrap();
    replies.send(last("a")).unwrap();
    let (index, _) = client.projects(vec![]).unwrap();
    assert_eq!(index.sessions.len(), 101);
    assert!(index.sessions[100].history_only);
    assert!(matches!(&host.requests.lock().unwrap()[1],
        AgentSessionRequest::ProjectDirectory {offset: 100, revision, edits} if revision=="a" && edits.is_empty()));
    replies.send(first()).unwrap();
    replies.send(last("b")).unwrap();
    assert_eq!(client.projects(vec![]).unwrap_err().code, SessionPortErrorCode::Conflict);
    let mut malformed = ProjectDirectory::single_folder(vec![saved("unassigned", "codex")]);
    malformed.revision = "c".into();
    malformed.sessions[0].project_id = Some("missing".into());
    replies.send(AgentSessionResponse::Projects {directory: malformed, next: 0}).unwrap();
    assert_eq!(client.projects(vec![]).unwrap_err().code, SessionPortErrorCode::Conflict);
    replies.send(AgentSessionResponse::Sessions { sessions: vec![] }).unwrap();
    assert!(client.projects(vec![]).is_err());
    assert!(host.requests.lock().unwrap().iter().all(|r| matches!(r, AgentSessionRequest::ProjectDirectory { .. })));
}

#[test]
fn unsupported_personal_directory_is_visible_and_retried_without_downgrading() {
    struct Peer(std::sync::atomic::AtomicUsize);
    impl Channel1Handler for Peer {
        fn handle_with_root(&self, _: &str, _: Option<PathBuf>, request: AgentSessionRequest)
            -> Result<AgentSessionResponse, SessionPortError> {
            assert!(matches!(request, AgentSessionRequest::ProjectDirectory { .. }));
            match self.0.fetch_add(1, Ordering::SeqCst) {
                0 => Err(SessionPortError::unsupported("raw remote error")),
                1 => Err(SessionPortError::permission_denied("no access")),
                _ => {
                    let mut directory = ProjectDirectory::single_folder(vec![saved("s", "codex")]);
                    directory.revision = "new".into();
                    Ok(AgentSessionResponse::Projects { directory, next: 0 })
                }
            }
        }
    }
    let host = Arc::new(Peer(0.into()));
    let port = AgentClient::duplex_service(
        host.clone(),
        "folder".into(),
        Arc::new(|_| Some("/workspace".into())),
        MachineKind::RemoteComputer,
        None,
    );
    let err = port.projects(vec![]).unwrap_err();
    assert_eq!(err.code, SessionPortErrorCode::Unsupported);
    assert_eq!(err.message, crate::localization::t("hosts.groups.unsupported"));
    assert_eq!(port.projects(vec![]).unwrap_err().code, SessionPortErrorCode::PermissionDenied);
    // A workspace snapshot must not replace a computer's groups, either.
    assert_eq!(port.projects_for_grant(true, vec![]).unwrap_err().code, SessionPortErrorCode::PermissionDenied);
    let grant = crate::application::chat::directory::DirectoryGrant::Folder("Shared".into());
    let (index, _) = grant.subscribe(&port, vec![]).unwrap();
    assert_eq!(index.sessions[0].id, "s");
    assert_eq!(index.projects[0].name, "Shared");
    assert_eq!(host.0.load(Ordering::SeqCst), 4);
}
