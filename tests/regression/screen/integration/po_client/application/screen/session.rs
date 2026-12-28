use super::*;
#[cfg(feature = "screen-webrtc")]
use crate::application::screen::IceServerSpec;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

fn target(display: Option<&str>, parent: Option<&str>) -> ScreenTarget {
    let (broker, _) = crate::cloud_access::account::account_fixture();
    ScreenTarget(Route::Personal {
        binding: broker.signed_in_binding().unwrap(),
        broker,
        client: ScreenClient {
            registration: "device-A".into(),
            allow_control: true,
        },
        display: display.map(str::to_owned),
        preview_of: parent.map(str::to_owned),
    })
}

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
            &target(None, None),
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
        &target(Some("B"), None),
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
        let primary = target(Some("B"), preview.then_some("primary"));
        let session = admit(
            socket(addr).await,
            &primary,
            Cancellation::default(),
            &mut Vec::new(),
        )
        .await
        .unwrap();
        assert!(!session.capabilities.as_ref().unwrap().control);
        assert_eq!(session.display_limit(), if preview { 1 } else { 2 });
        if !preview {
            let item = &session.previews[0];
            assert_eq!(item.display(), "A");
            let Route::Personal {
                broker: owner,
                binding: account,
                ..
            } = primary.0
            else {
                panic!()
            };
            let Route::Personal {
                broker,
                binding,
                client,
                preview_of,
                ..
            } = &(item.0).0
            else {
                panic!()
            };
            assert!(Arc::ptr_eq(&owner, broker));
            assert_eq!(&account, binding);
            assert_eq!(client.registration, "device-A");
            assert!(!client.allow_control);
            assert_eq!(
                preview_of.as_deref(),
                Some("cf652e69-710c-41eb-855d-66551d6885c5")
            );
        }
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
            &target(Some("removed"), parent),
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

#[cfg(feature = "screen-webrtc")]
#[tokio::test]
async fn cancelling_a_viewer_ends_the_rtc_worker_even_while_the_input_sender_is_retained() {
    use stream::{H264Decoder, H264Sink, StreamStats, webrtc::run_session};
    #[derive(Clone)]
    struct NoVideo;
    impl H264Sink for NoVideo {
        type Decoder = Self;
        fn create_decoder(&self) -> Self {
            Self
        }
        fn update_stats(&self, _: StreamStats) {}
    }
    impl H264Decoder for NoVideo {
        fn decode_annex_b(&mut self, _: &[u8]) -> bool {
            false
        }
    }
    let (viewer, peer) = ScreenSocket::personal_pair();
    let (controls, commands) = async_channel::bounded(1);
    let ice = IceServerSpec {
        urls: vec!["turn:127.0.0.1:9?transport=udp".into()],
        username: Some("test".into()),
        credential: Some("test".into()),
    };
    let viewer = tokio::spawn(run_session(viewer, vec![ice], commands, || {}, NoVideo));
    let first = tokio::time::timeout(Duration::from_secs(5), peer.recv())
        .await
        .unwrap();
    assert!(first.is_some());
    assert!(!viewer.is_finished());
    viewer.abort();
    assert!(viewer.await.unwrap_err().is_cancelled());
    tokio::time::timeout(Duration::from_secs(2), controls.closed())
        .await
        .expect("RTC worker kept accepting input after its viewer ended");
    tokio::time::timeout(Duration::from_secs(2), async {
        while peer.recv().await.is_some() {}
    })
    .await
    .expect("signaling stayed open after the viewer ended");
}

#[tokio::test]
async fn a_screen_stops_on_login_change_but_an_on_device_view_only_stops_on_cancel() {
    let personal = target(None, None);
    let Route::Personal { broker, .. } = &personal.0 else {
        unreachable!()
    };
    let local = ScreenTarget::local(5900);
    let cancel = Cancellation::default();
    let external = personal.run_stream(&cancel, std::future::pending());
    let internal = local.run_stream(&cancel, std::future::pending());
    tokio::pin!(external, internal);
    assert!(futures_util::poll!(&mut external).is_pending());
    assert!(futures_util::poll!(&mut internal).is_pending());
    crate::cloud_access::account::sign_in_again(broker, "alice");
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), external)
            .await
            .unwrap(),
        Err(stream::TransportError::Auth)
    );
    assert_eq!(
        personal
            .run_stream(&cancel, async { panic!("stale stream must not start") })
            .await,
        Err(stream::TransportError::Auth)
    );
    assert!(futures_util::poll!(&mut internal).is_pending());
    cancel.cancel();
    assert_eq!(internal.await, Err(stream::TransportError::Closed));
}

#[tokio::test]
async fn screen_admission_ends_if_login_changes_before_the_receipt() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let primary = target(None, None);
    let Route::Personal { broker, .. } = &primary.0 else {
        unreachable!()
    };
    let account = broker.clone();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        ws.send(Message::Text(
            json!({"type":"displays","ticket":"once","control":true,
            "displays":[{"id":"A"}]})
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
        let selection = ws.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(selection.to_text().unwrap()).unwrap()["display"],
            "A"
        );
        crate::cloud_access::account::sign_in_again(&account, "alice");
        let _ = ws
            .send(Message::Text(
                json!({"type":"session","ice_servers":[], "display":"A","control":true})
                    .to_string()
                    .into(),
            ))
            .await;
    });
    let result = admit(
        socket(addr).await,
        &primary,
        Cancellation::default(),
        &mut Vec::new(),
    )
    .await;
    server.await.unwrap();
    assert_eq!(result.err(), Some(ScreenFailure::Disabled));
}

#[tokio::test]
async fn screen_admission_ignores_socket_pings_before_display_inventory() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        ws.send(Message::Ping(b"lease".to_vec().into()))
            .await
            .unwrap();
        ws.send(Message::Text(
            json!({"type":"error","code":"busy"}).to_string().into(),
        ))
        .await
        .unwrap();
    });
    let result = admit(
        socket(addr).await,
        &target(None, None),
        Cancellation::default(),
        &mut Vec::new(),
    )
    .await;
    server.await.unwrap();
    assert_eq!(result.err(), Some(ScreenFailure::Busy));
}
