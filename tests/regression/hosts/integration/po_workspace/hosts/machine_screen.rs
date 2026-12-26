use super::*;

async fn socket(addr: std::net::SocketAddr) -> HostTunnel {
    crate::cloud::auth::Routes::new()
        .unwrap()
        .websocket(
            &format!("ws://{addr}").parse().unwrap(),
            None,
            &[],
            Duration::from_secs(3),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn machine_screen_requires_paid_seat_before_display_selection() {
    for (code, expected) in [
        ("desktop_plan_required", ScreenFailure::PlanRequired),
        ("desktop_entitlement_unavailable", ScreenFailure::Failed),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            let error = json!({"type":"error", "code":code});
            ws.send(Message::Text(error.to_string().into()))
                .await
                .unwrap();
        });
        let socket = socket(addr).await;
        let result = admit(socket, None, true, Cancellation::default()).await;
        assert_eq!(result.err(), Some(expected));
        server.await.unwrap();
    }
}

#[tokio::test]
async fn machine_screen_socket_admits_one_display_and_cancels_signaling() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        ws.send(Message::Text(
            json!({"type":"displays","ticket":"once","control":false,
            "displays":[{"id":"A"},{"id":"B"}]})
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
        let select: Value =
            serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(
            select,
            json!({"type":"select","ticket":"once","display":"B","control":false})
        );
        ws.send(Message::Text(
            json!({"type":"session","ice_servers":[]})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
        assert_eq!(
            ws.next().await.unwrap().unwrap().to_text().unwrap(),
            "offer"
        );
        ws.send(Message::Text("answer".into())).await.unwrap();
        assert!(matches!(
            ws.next().await,
            Some(Ok(Message::Close(_))) | None
        ));
    });
    let socket = socket(addr).await;
    let cancel = Cancellation::default();
    let session = admit(socket, Some("B"), true, cancel.clone()).await.unwrap();
    let ConnectedScreen::WebRtc { signal, .. } = session.transport else {
        panic!("personal screen must use WebRTC")
    };
    assert!(signal.requires_live_signaling());
    signal.send(b"offer".to_vec()).await.unwrap();
    assert_eq!(signal.recv().await.unwrap(), b"answer");
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
}
