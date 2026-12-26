use super::*;

async fn socket(addr: std::net::SocketAddr) -> ServerTunnel {
    crate::cloud_access::account::Routes::new()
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
        let result = admit(
            socket,
            None,
            true,
            None,
            Cancellation::default(),
            &mut Vec::new(),
        )
        .await;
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
    let session = admit(
        socket,
        Some("B"),
        true,
        None,
        cancel.clone(),
        &mut Vec::new(),
    )
    .await
    .unwrap();
    assert_eq!(session.selected_display.as_deref(), Some("B"));
    assert_eq!(session.display_limit(), 1);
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

#[tokio::test]
async fn machine_screen_selection_requires_matching_receipt_and_can_only_lose_control() {
    for preview in [false, true] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            ws.send(Message::Text(
                json!({
                    "type":"displays","ticket":"once","control":true,"max_displays":4,
                    "displays":[{"id":"A"},{"id":"B"}]
                })
                .to_string()
                .into(),
            ))
            .await
            .unwrap();
            let choice: Value =
                serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(choice["display"], "B");
            assert_eq!(choice["control"], !preview);
            assert_eq!(choice["parent"].as_str(), preview.then_some("primary"));
            ws.send(Message::Text(json!({
                "type":"session","ice_servers":[{"urls":["turn:example.invalid"]}],
                "display":"B","control":false,"subscription":"cf652e69-710c-41eb-855d-66551d6885c5"
            }).to_string().into())).await.unwrap();
        });
        let session = admit(
            socket(addr).await,
            Some("B"),
            true,
            preview.then_some("primary"),
            Cancellation::default(),
            &mut Vec::new(),
        )
        .await
        .unwrap();
        assert!(!session.capabilities.as_ref().unwrap().control);
        assert_eq!(session.display_limit(), if preview { 1 } else { 2 });
        server.await.unwrap();
    }
}

#[tokio::test]
async fn an_unplugged_monitor_offers_only_valid_replacements_without_selecting_one() {
    for (offers, parent, count) in [
        (json!([{"id":"A"}]), None, 1),
        (json!([{"id":"A"},{"id":"A"}]), None, 0),
        (json!([{"id":"A"}]), Some("secondary"), 0),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            ws.send(Message::Text(
                json!({
                    "type":"displays","ticket":"once","control":true,"max_displays":4,
                    "displays":offers
                })
                .to_string()
                .into(),
            ))
            .await
            .unwrap();
            let next = tokio::time::timeout(Duration::from_secs(3), ws.next())
                .await
                .unwrap();
            assert!(!matches!(next, Some(Ok(Message::Text(_)))));
        });
        let mut alternatives = Vec::new();
        let result = admit(
            socket(addr).await,
            Some("removed"),
            true,
            parent,
            Cancellation::default(),
            &mut alternatives,
        )
        .await;
        assert_eq!(result.err(), Some(ScreenFailure::NoDesktop));
        assert_eq!(alternatives.len(), count);
        if count == 1 {
            assert_eq!(alternatives[0].id, "A");
        }
        server.await.unwrap();
    }
}
