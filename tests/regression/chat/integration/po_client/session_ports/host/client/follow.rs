use super::*;
use crate::workspace::hosts::agent_session::protocol::{
    AgentSessionRequest, AgentSessionResponse, WirePush, WireRequest, WireResponse,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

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
    let port = HostClient::from_connector(Arc::new(ExistingConnection));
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
    let port = HostClient::from_connector(Arc::new(ExistingConnection));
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
