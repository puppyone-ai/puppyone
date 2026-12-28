use super::*;

#[test]
fn only_outbound_operations_use_the_client_identity() {
    for scope in ["screen", "tunnel", "ssh-certificate", "statuses", "statuses-stream", "revoke-client"] {
        assert!(client_scope(scope));
    }
    for scope in ["session-status", "window-heartbeat", "pause-access", "resume-access", "revoke-access"] {
        assert!(!client_scope(scope));
    }
}

fn removal_binding(user: &str, epoch: u64) -> Binding {
    Binding {
        user: user.into(),
        instance: uuid::Uuid::new_v4(),
        epoch,
        environment: crate::cloud_access::account::model::Environment::new(
            "http://127.0.0.1:9/api/v1",
            "http://127.0.0.1:9",
        )
        .unwrap(),
    }
}

#[test]
fn a_removed_sign_in_sends_nothing_more_until_the_person_signs_in_again() {
    let user = uuid::Uuid::new_v4().to_string();
    let signed_in = removal_binding(&user, 7);
    assert!(!is_removed(&signed_in));

    // Ordinary failures do not stop this computer.
    note_caller_refusal(&signed_in, &AuthError::Http(403));
    note_caller_refusal(&signed_in, &AuthError::Unavailable);
    assert!(!is_removed(&signed_in));

    note_caller_refusal(&signed_in, &removed_error("session_revoked"));
    assert!(is_removed(&signed_in));
    assert_eq!(
        removal_code(&removed_error("device_revoked")),
        Some("device_revoked")
    );
    // Another sign-in (a new auth epoch) or another account is not affected.
    let mut renewed = signed_in.clone();
    renewed.epoch += 1;
    assert!(!is_removed(&renewed));
    assert!(!is_removed(&removal_binding(&user, 7)));
    assert!(!is_removed(&removal_binding("someone-else", 7)));
    let refused = remote_failure_code(&removed_error("session_revoked"));
    assert_eq!(refused, "computer_removed");
}

fn remote_failure_code(error: &AuthError) -> String {
    crate::cloud_access::authorization::auth_failure(error).code
}

#[test]
fn status_payload_serializes_only_opaque_ids_and_state() {
    let payload = SessionStatusPayload {
        folder_id: "cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(),
        session_id: "11111111-1111-4111-8111-111111111111".into(),
        state: RemoteSessionState::NeedsApproval,
        generation: 2,
        revision: 7,
        occurred_at: "2026-12-08T01:00:00Z".into(),
    };
    let obj = serde_json::to_value(&payload).unwrap();
    let keys: Vec<&str> = obj
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        vec![
            "folder_id",
            "session_id",
            "state",
            "generation",
            "revision",
            "occurred_at"
        ]
    );
    assert_eq!(obj["state"], "needs_approval");
}

#[test]
fn status_stream_reconciles_before_events_on_connect_and_reconnect() {
    // The HTTP transport delivers Connected inside block_on. The snapshot
    // request is synchronous and drives that same runtime again.
    let http = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut sink = status_stream_sink(
        || http.block_on(async { tx.send("snapshot").unwrap() }),
        |_| tx.send("device").is_ok(),
    );
    http.block_on(async {
        for _ in 0..2 {
            sink(StreamEvent::Connected).unwrap();
            sink(StreamEvent::Data(
                b"event: device\ndata: {\"device_id\":\"AA\",\"online\":true}\n\n",
            ))
            .unwrap();
        }
    });
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        ["snapshot", "device", "snapshot", "device"]
    );
}

#[test]
fn sse_parser_handles_chunked_status_device_and_keepalive_frames() {
    let mut parser = SseStatusParser::default();
    assert!(parser.push(b": connected\n\n").is_empty());
    assert!(
        parser
            .push(b"event: status\ndata: {\"device_id\":\"AA\",")
            .is_empty()
    );
    let batch = parser.push(
            b"\"folder_id\":\"BB\",\"session_id\":\"s1\",\"state\":\"needs_answer\",\"generation\":3,\"revision\":9,\"occurred_at\":\"2026-12-08T01:00:00Z\"}\n\n: keepalive\n\nevent: device\ndata: {\"device_id\":\"AA\",\"online\":true,\"window_online\":false,\"occurred_at\":\"2026-12-08T01:01:00Z\"}\n\n",
        );
    assert_eq!(
        batch,
        vec![
            ServerStatusStreamEvent::Status {
                device_id: "aa".into(),
                folder_id: "bb".into(),
                session_id: "s1".into(),
                state: RemoteSessionState::NeedsAnswer,
                generation: 3,
                revision: 9,
                occurred_at: "2026-12-08T01:00:00Z".into(),
            },
            ServerStatusStreamEvent::Device {
                device_id: "aa".into(),
                online: true,
                window_online: Some(false),
                occurred_at: "2026-12-08T01:01:00Z".into(),
            },
        ]
    );
}
