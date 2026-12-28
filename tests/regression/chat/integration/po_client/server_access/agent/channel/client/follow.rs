use super::*;
use crate::server_access::agent_session::protocol::{
    AgentSessionRequest, AgentSessionResponse, WirePush, WireRequest, WireResponse,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

/// No provider discovery or submit is allowed on this history-only link.
struct Reconnect(tokio::sync::mpsc::UnboundedSender<DuplexStream>);
impl Channel1Connector for Reconnect {
    fn machine_kind(&self) -> MachineKind {
        MachineKind::RemoteComputer
    }
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        let (client, server) = tokio::io::duplex(8192);
        self.0.send(server).unwrap();
        Box::pin(async move { Ok(AgentSessionClient::new(client)) })
    }
}

#[tokio::test]
async fn idle_session_reconnects_before_snapshot_without_discovery_or_resubmit() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let port = AgentClient::from_connector(Arc::new(Reconnect(tx)));
    *port.shared.binding_mode.lock().unwrap() = SessionBindingMode::BoundSaved {
        session_id: "s".into(),
        runtime_id: "codex".into(),
    };
    let (wake, mut changes) = tokio::sync::mpsc::unbounded_channel();
    let detach = port
        .subscribe_wake(Arc::new(move || {
            let _ = wake.send(());
        }))
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        for n in 1..=2 {
            let mut server = BufReader::new(rx.recv().await.unwrap());
            let watch = read(&mut server).await;
            assert!(matches!(watch.request, AgentSessionRequest::SubscribeEvents {
                session_id: Some(ref sid), run_id: None, admissions_only: true, ..
            } if sid == "s"));
            send(&mut server, WireResponse::ok(watch.id, AgentSessionResponse::Subscribed { subscription_id:"watch".into() })).await;
            let history = read(&mut server).await;
            assert!(matches!(history.request, AgentSessionRequest::GetRuns {session_id} if session_id == "s"));
            let runs = (1..=n).map(|id| DurableRun {
                id: format!("r{id}"), session_id: "s".into(), request_id: format!("q{id}"),
                provider_id: Some("codex".into()), state: DurableRunState::Succeeded,
                prompt: format!("question {id}"), assistant_text: format!("answer {id}"), ..Default::default()
            }).collect();
            send(&mut server, WireResponse::ok(history.id, AgentSessionResponse::Runs {
                session: Some(SessionSummary { id: "s".into(), provider_id: Some("codex".into()), ..Default::default() }), runs,
            })).await;
            changes.recv().await.unwrap();
            assert_eq!(port.shared.sessions.runs("s").len(), n);
            // Dropping the server here closes the actual multiplexed connection.
            if n == 2 {
                let unwanted = DurableRun {id:"foreign".into(), session_id:"other".into(), provider_id:Some("codex".into()), request_id:"wrong".into(), state:DurableRunState::Running, ..Default::default()};
                send(&mut server, WireResponse::push(WirePush::RunEvents {subscription_id:"watch".into(), events:vec![RunEvent{run_id:unwanted.id.clone(),seq:0,kind:RunEventKind::Reset{run:Box::new(unwanted)}}]})).await;
                // A valid admission immediately behind the foreign one acts as
                // a barrier. Its run follow must also skip catalog discovery.
                let next = DurableRun {id:"r3".into(), session_id:"s".into(), provider_id:Some("codex".into()), request_id:"q3".into(), state:DurableRunState::Running, ..Default::default()};
                send(&mut server, WireResponse::push(WirePush::RunEvents {subscription_id:"watch".into(), events:vec![RunEvent{run_id:next.id.clone(),seq:0,kind:RunEventKind::Reset{run:Box::new(next)}}]})).await;
                let run = read(&mut server).await;
                assert!(matches!(run.request, AgentSessionRequest::SubscribeEvents {run_id:Some(id), admissions_only:false, ..} if id == "r3"));
                assert!(port.shared.sessions.runs("other").is_empty());
            }
        }
    }).await.expect("second connection catches up without a local submission");
    detach();
    assert!(port.shared.sessions.runs("other").is_empty());
    assert_eq!(port.shared.sessions.runs("s").len(), 3);
    port.close_session();
}

#[test]
fn server_admission_order_wins_over_late_pushes_and_a_restarted_server_replaces_transient_ids() {
    let sessions = RunSessions::new(None);
    let run = |id: &str| DurableRun {
        id: id.into(),
        request_id: id.into(),
        session_id: "s".into(),
        state: DurableRunState::Running,
        ..Default::default()
    };
    sessions.track(&run("old"));
    let before = sessions.known_run_ids("s");
    // A local receipt outruns both the snapshot and a remote admission.
    sessions.track(&DurableRun {
        sequence: 9,
        state: DurableRunState::Succeeded,
        ..run("c")
    });
    let mut confirmed = sessions.install_watch_snapshot("s", &before, vec![run("history-a")]);
    for id in ["history-a", "b", "c", "c"] {
        sessions.track_admission(&run(id), &mut confirmed);
    }
    let rows = sessions.runs("s");
    assert_eq!(
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["history-a", "b", "c"]
    );
    assert_eq!(rows[2].state, DurableRunState::Succeeded);
    assert_eq!(rows[2].sequence, 9);
}

struct ExistingConnection;
impl Channel1Connector for ExistingConnection {
    fn machine_kind(&self) -> MachineKind {
        MachineKind::Local
    }
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        panic!("a quiet stream does not warrant a second connection")
    }
}

async fn read(server: &mut BufReader<DuplexStream>) -> WireRequest {
    let mut line = String::new();
    server.read_line(&mut line).await.unwrap();
    serde_json::from_str(&line).unwrap()
}

async fn send(server: &mut BufReader<DuplexStream>, frame: WireResponse) {
    let mut bytes = serde_json::to_vec(&frame).unwrap();
    bytes.push(b'\n');
    server.get_mut().write_all(&bytes).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_delta_gap_never_publishes_a_broken_prefix_or_retries_submission() {
    let (client, server) = tokio::io::duplex(8192);
    let mut server = BufReader::new(server);
    let port = AgentClient::from_connector(Arc::new(ExistingConnection));
    *port.shared.client.lock().unwrap() =
        Some(AgentSessionClient::new(client).with_negotiated_protocol(2, vec![]));
    let mut run = DurableRun {
        session_id: "s".into(),
        id: "r".into(),
        request_id: "q".into(),
        state: DurableRunState::Running,
        sequence: 1,
        assistant_text: "a".into(),
        ..Default::default()
    };
    port.shared.sessions.track(&run);
    let watcher = Follow {
        owner: Arc::downgrade(&port.shared),
        session: run.session_id.clone(),
        run: run.id.clone(),
        request: run.request_id.clone(),
    };
    let task = tokio::spawn(async move { watcher.run().await });
    let subscribe = read(&mut server).await;
    assert!(matches!(
        subscribe.request,
        AgentSessionRequest::SubscribeEvents { after_seq: 1, .. }
    ));
    send(
        &mut server,
        WireResponse {
            id: subscribe.id,
            error: None,
            push: None,
            result: Some(AgentSessionResponse::Subscribed {
                subscription_id: "sub".into(),
            }),
        },
    )
    .await;
    send(
        &mut server,
        WireResponse {
            id: 0,
            error: None,
            result: None,
            push: Some(WirePush::RunEvents {
                subscription_id: "sub".into(),
                events: vec![RunEvent {
                    run_id: "r".into(),
                    seq: 3,
                    kind: RunEventKind::TextDelta { delta: "c".into() },
                }],
            }),
        },
    )
    .await;
    let close = read(&mut server).await;
    assert!(matches!(
        close.request,
        AgentSessionRequest::UnsubscribeEvents { .. }
    ));
    assert_eq!(port.shared.sessions.runs("s")[0].assistant_text, "a");
    send(
        &mut server,
        WireResponse {
            id: close.id,
            error: None,
            push: None,
            result: Some(AgentSessionResponse::Unsubscribed {
                subscription_id: "sub".into(),
                removed: true,
            }),
        },
    )
    .await;
    let check = read(&mut server).await;
    assert!(
        matches!(check.request, AgentSessionRequest::Receipt { request_id } if request_id == "q")
    );
    run.sequence = 4;
    run.state = DurableRunState::Succeeded;
    run.assistant_text = "abc".into();
    send(
        &mut server,
        WireResponse {
            id: check.id,
            error: None,
            push: None,
            result: Some(AgentSessionResponse::Receipt { run: Some(run) }),
        },
    )
    .await;
    task.await.unwrap();
    assert_eq!(port.shared.sessions.runs("s")[0].assistant_text, "abc");
    assert!(!port.status(Some("s")).running);
}

#[tokio::test(start_paused = true)]
async fn a_silent_subscription_rechecks_only_its_run_and_never_blocks_final_push() {
    let (client, server) = tokio::io::duplex(8192);
    let mut server = BufReader::new(server);
    let port = AgentClient::from_connector(Arc::new(ExistingConnection));
    *port.shared.client.lock().unwrap() =
        Some(AgentSessionClient::new(client).with_negotiated_protocol(2, vec![]));
    let mut run = DurableRun {
        session_id: "chat".into(),
        id: "run".into(),
        request_id: "accepted".into(),
        state: DurableRunState::Running,
        sequence: 3,
        assistant_text: "part".into(),
        ..Default::default()
    };
    port.shared.sessions.track(&run);
    let watcher = Follow {
        owner: Arc::downgrade(&port.shared),
        session: run.session_id.clone(),
        run: run.id.clone(),
        request: run.request_id.clone(),
    };
    let task = tokio::spawn(async move { watcher.run().await });
    let subscribe = read(&mut server).await;
    assert!(matches!(
        subscribe.request,
        AgentSessionRequest::SubscribeEvents { after_seq: 3, .. }
    ));
    send(
        &mut server,
        WireResponse {
            id: subscribe.id,
            error: None,
            push: None,
            result: Some(AgentSessionResponse::Subscribed {
                subscription_id: "sub".into(),
            }),
        },
    )
    .await;
    let start = tokio::time::Instant::now();
    let check = read(&mut server).await;
    assert!(start.elapsed() >= SILENT);
    assert!(
        matches!(check.request, AgentSessionRequest::Receipt { request_id } if request_id == "accepted")
    );
    run.state = DurableRunState::Succeeded;
    run.sequence += 1;
    let mut wrong = run.clone();
    wrong.request_id = "other".into();
    send(
        &mut server,
        WireResponse {
            id: check.id,
            error: None,
            push: None,
            result: Some(AgentSessionResponse::Receipt { run: Some(wrong) }),
        },
    )
    .await;
    let check = read(&mut server).await;
    assert!(matches!(check.request, AgentSessionRequest::Receipt { .. }));
    assert!(port.status(Some("chat")).running);
    // A real completion must go through while the second receipt RPC is still outstanding.
    let sent = tokio::time::Instant::now();
    run.assistant_text = "full answer".into();
    send(
        &mut server,
        WireResponse {
            id: 0,
            error: None,
            result: None,
            push: Some(WirePush::RunEvents {
                subscription_id: "sub".into(),
                events: vec![RunEvent {
                    seq: run.sequence,
                    run_id: run.id.clone(),
                    kind: RunEventKind::Terminal { run: Box::new(run) },
                }],
            }),
        },
    )
    .await;
    let close = read(&mut server).await;
    assert!(sent.elapsed() < Duration::from_secs(1));
    assert!(matches!(
        close.request,
        AgentSessionRequest::UnsubscribeEvents { .. }
    ));
    assert!(!port.status(Some("chat")).running);
    assert_eq!(
        port.shared
            .sessions
            .current_projection(Some("chat"))
            .messages
            .last()
            .unwrap()
            .text,
        "full answer"
    );
    send(
        &mut server,
        WireResponse {
            id: close.id,
            error: None,
            push: None,
            result: Some(AgentSessionResponse::Unsubscribed {
                subscription_id: "sub".into(),
                removed: true,
            }),
        },
    )
    .await;
    task.await.unwrap();
}

/// A chat reopened from the Cloud's history and then continued: the machine
/// lists the same turns under its own ids, and in their real order.
#[test]
fn the_machines_list_replaces_the_clouds_copy_of_the_same_turns() {
    let sessions = RunSessions::new(None);
    let run = |id: &str| DurableRun {
        id: id.into(),
        session_id: "s".into(),
        state: DurableRunState::Succeeded,
        ..Default::default()
    };
    sessions.track_history("s", &[run("turn-1")]);
    sessions.track(&run("host-run-2"));
    sessions.install_listing("s", &[run("host-run-1"), run("host-run-2")]);
    let ids = |sessions: &RunSessions| -> Vec<String> {
        sessions.runs("s").into_iter().map(|r| r.id).collect()
    };
    assert_eq!(ids(&sessions), ["host-run-1", "host-run-2"]);
    // A turn sent since the list was read stays, after what it follows.
    sessions.track(&run("host-run-3"));
    sessions.install_listing("s", &[run("host-run-1"), run("host-run-2")]);
    assert_eq!(ids(&sessions), ["host-run-1", "host-run-2", "host-run-3"]);
}
