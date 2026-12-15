use super::*;

#[test]
fn complete_with_cancel_aborts_active_http_stream_immediately() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (hold_tx, hold_rx) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let head = concat!(
                "HTTP/1.1 200 OK\r\n",
                "content-type: text/event-stream\r\n",
                "transfer-encoding: chunked\r\n",
                "connection: keep-alive\r\n\r\n"
            );
            let chunk = "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n";
            let framed = format!("{:x}\r\n{chunk}\r\n", chunk.len());
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(framed.as_bytes()).await;
            let _ = sock.flush().await;
            // Keep stream open indefinitely until the test finishes.
            let _ = hold_rx.await;
        });

        let conn = ModelConnection {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Loopback".into(),
            endpoint: format!("http://127.0.0.1:{port}/v1"),
            model: "test-model".into(),
            ..Default::default()
        };
        let cancel = crate::cloud::auth::Cancellation::default();
        let trigger = cancel.clone();
        let mut seen = String::new();
        let started = std::time::Instant::now();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            complete_with_cancel(
                &conn,
                &crate::agent::model_connections::NoComputeAccount,
                &[json!({"role": "user", "content": "hi"})],
                json!([]),
                Some(cancel),
                |kind, text| {
                    if kind == "text" {
                        seen.push_str(text);
                        trigger.cancel();
                    }
                },
            ),
        )
        .await
        .expect("cancelled stream must abort promptly, not wait for HTTP timeout");
        let err = match result {
            Ok(_) => panic!("expected LEASE_REVOKED error"),
            Err(err) => err,
        };
        assert_eq!(seen, "partial");
        assert!(err.contains("LEASE_REVOKED"), "{err}");
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
        let _ = hold_tx.send(());
        let _ = server.await;
    });
}
