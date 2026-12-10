//! The Host protocol's envelope, handshake and line codec, and the Agent
//! contract's requests, answers and frames carried through it unchanged.
use super::*;
use crate::agent::contract::dto::{FileReference, SessionFrame, SessionOpenResult};
use crate::agent::contract::protocol::{
    AgentOperation, AgentRequest, AgentResponse, ApprovalDecision, CloseSession,
    CommandPreconditions, CreateSession, FeedAck, FeedTarget, InterruptTurn, ListSessions,
    OpenSession, ResolveApproval, ResolveQuestion, ResolveWorkspaceReferences, ResumeSession,
    ResponseError, RevokeReferences, RuntimeQuery, SessionTarget, StageFile, StageReferences,
    StartTurn, SteerTurn, WorkspaceTarget,
};
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::sync::Arc;

const ROOT: &str = "/workspace";

fn target() -> SessionTarget {
    SessionTarget {
        root_path: ROOT.into(),
        session_id: "session-1".into(),
        instance_id: Some("instance-1".into()),
    }
}

fn feed() -> FeedTarget {
    FeedTarget {
        root_path: ROOT.into(),
        session_id: "session-1".into(),
        instance_id: None,
        subscription_id: "subscription-1".into(),
    }
}

fn preconditions() -> CommandPreconditions {
    CommandPreconditions {
        instance_id: Some("instance-1".into()),
        expected_session_epoch: Some("epoch-1".into()),
        expected_adapter_generation: Some(2),
        expected_run_generation: Some(3),
    }
}

/// One of every typed request the window sends, with its fields filled in.
fn every_request() -> Vec<AgentRequest> {
    vec![
        AgentRequest::DiscoverRuntimes(RuntimeQuery {
            root_path: Some(ROOT.into()),
            runtime_id: Some("codex".into()),
            refresh: Some(true),
        }),
        AgentRequest::CreateSession(CreateSession {
            root_path: ROOT.into(),
            runtime_id: Some("codex".into()),
            model: Some("gpt-5.4".into()),
            effort: Some("high".into()),
            mode: Some("default".into()),
            item_id: Some("item-1".into()),
            creation_id: Some("creation-1".into()),
        }),
        AgentRequest::ResumeSession(ResumeSession {
            root_path: ROOT.into(),
            session_id: Some("session-1".into()),
            runtime_id: Some("codex".into()),
            instance_id: Some("instance-1".into()),
            item_id: Some("item-1".into()),
        }),
        AgentRequest::OpenSession(OpenSession {
            root_path: ROOT.into(),
            session_id: "session-1".into(),
            runtime_id: "codex".into(),
            item_id: Some("item-1".into()),
        }),
        AgentRequest::AttachSession(target()),
        AgentRequest::AcknowledgeFeed(FeedAck {
            root_path: ROOT.into(),
            session_id: "session-1".into(),
            instance_id: None,
            subscription_id: "subscription-1".into(),
            stream_id: "stream-1".into(),
            revision: 7,
        }),
        AgentRequest::ReadFeedWatermark(feed()),
        AgentRequest::DetachFeed(feed()),
        AgentRequest::ListSessions(ListSessions {
            root_path: ROOT.into(),
            runtime_id: Some("codex".into()),
            include_archived: Some(true),
            discover_native: Some(true),
            catalog_cursor: None,
            cursor: Some("cursor-1".into()),
            scan_id: None,
            limit: Some(20),
        }),
        AgentRequest::CloseSession(CloseSession {
            root_path: ROOT.into(),
            session_id: "session-1".into(),
            instance_id: Some("instance-1".into()),
            remove_persistence: Some(false),
        }),
        AgentRequest::StageReferences(StageReferences {
            root_path: ROOT.into(),
            epoch: "epoch-1".into(),
            files: vec![StageFile {
                name: "note.txt".into(),
                mime: "text/plain".into(),
                size: 5.0,
                path: None,
                bytes: Some(Arc::new(b"hello".to_vec())),
            }],
        }),
        AgentRequest::RevokeReferences(RevokeReferences {
            root_path: ROOT.into(),
            tokens: vec!["token-1".into()],
        }),
        AgentRequest::ResolveWorkspaceReferences(ResolveWorkspaceReferences {
            root_path: ROOT.into(),
            paths: vec!["docs/readme.md".into()],
        }),
        AgentRequest::PickWorkspaceReferences(WorkspaceTarget {
            root_path: ROOT.into(),
        }),
        AgentRequest::StartTurn(StartTurn {
            root_path: ROOT.into(),
            session_id: "session-1".into(),
            command_id: Some("command-1".into()),
            recovery_of_turn_id: None,
            preconditions: preconditions(),
            prompt: "Summarise the readme".into(),
            model: Some("gpt-5.4".into()),
            effort: Some("high".into()),
            mode: None,
            reference_epoch: None,
            prompt_mentions: None,
            attachments: None::<Vec<FileReference>>,
            context_references: None,
            references: None,
        }),
        AgentRequest::SteerTurn(SteerTurn {
            root_path: ROOT.into(),
            session_id: "session-1".into(),
            turn_id: "turn-1".into(),
            command_id: Some("command-2".into()),
            preconditions: preconditions(),
            message: "Shorter, please".into(),
            reference_epoch: None,
            prompt_mentions: None,
            references: None,
        }),
        AgentRequest::InterruptTurn(InterruptTurn {
            root_path: ROOT.into(),
            session_id: "session-1".into(),
            turn_id: "turn-1".into(),
            command_id: Some("command-3".into()),
            preconditions: preconditions(),
        }),
        AgentRequest::ResolveApproval(ResolveApproval {
            root_path: ROOT.into(),
            session_id: "session-1".into(),
            turn_id: "turn-1".into(),
            request_id: "request-1".into(),
            command_id: Some("command-4".into()),
            preconditions: preconditions(),
            decision: ApprovalDecision::AcceptForSession,
        }),
        AgentRequest::ResolveQuestion(ResolveQuestion {
            root_path: ROOT.into(),
            session_id: "session-1".into(),
            turn_id: "turn-1".into(),
            request_id: "request-2".into(),
            command_id: Some("command-5".into()),
            preconditions: preconditions(),
            answers: Some(vec![vec!["Yes".into()]]),
            rejected: None,
        }),
        AgentRequest::ManageExecutions,
        AgentRequest::TerminateExecution,
    ]
}

fn host() -> HostIdentity {
    HostIdentity {
        host_version: "0.6.0".into(),
        token: "secret-token".into(),
        operations: AgentOperation::MAIN.to_vec(),
        capabilities: vec![HostCapability::SessionFrames, HostCapability::SessionStatuses],
    }
}

fn hello(protocol_version: u32, min_protocol_version: u32, token: &str) -> ClientHello {
    ClientHello {
        protocol_version,
        min_protocol_version,
        client: "puppyone-desktop/0.6.0".into(),
        token: token.into(),
    }
}

fn through_the_line<T: serde::Serialize + serde::de::DeserializeOwned>(message: &T) -> T {
    let line = encode_line(message).expect("encodes");
    assert_eq!(line.last(), Some(&b'\n'), "one message per line");
    assert!(
        !line[..line.len() - 1].contains(&b'\n'),
        "a message never spans lines"
    );
    decode_line(&line).expect("decodes")
}

#[test]
fn every_operation_is_named_by_exactly_one_channel() {
    for operation in AgentOperation::ALL {
        assert_eq!(
            AgentOperation::from_channel(operation.channel()),
            Some(*operation),
            "{operation:?}"
        );
    }
    let mut channels: Vec<_> = AgentOperation::ALL.iter().map(|o| o.channel()).collect();
    channels.sort_unstable();
    channels.dedup();
    assert_eq!(channels.len(), AgentOperation::ALL.len());
    assert!(AgentOperation::MAIN.iter().all(|o| AgentOperation::ALL.contains(o)));
    assert_eq!(AgentOperation::from_channel("agent:unknown"), None);
}

#[test]
fn every_typed_request_crosses_the_line_as_its_checked_transport_form() {
    let requests = every_request();
    assert_eq!(requests.len(), 21, "every AgentRequest variant");
    for (index, request) in requests.iter().enumerate() {
        let id = index as u64 + 1;
        let operation = request.operation();
        if !AgentOperation::MAIN.contains(&operation) {
            assert!(
                matches!(
                    request_message(id, request),
                    Err(HostProtocolError::NotHostOperation(_))
                ),
                "{operation:?} stays in the window"
            );
            continue;
        }
        let message = request_message(id, request).unwrap_or_else(|e| panic!("{operation:?}: {e}"));
        let ClientMessage::Request { id: read_id, channel, payload } = through_the_line(&message)
        else {
            panic!("{operation:?}: not a request");
        };
        assert_eq!(read_id, id);
        let (read_operation, checked) =
            read_request(&channel, &payload).unwrap_or_else(|e| panic!("{operation:?}: {e}"));
        assert_eq!(read_operation, operation);
        assert_eq!(checked, request.to_value().unwrap(), "{operation:?}");
    }
}

#[test]
fn staged_bytes_survive_the_line() {
    let request = &every_request()[10];
    let ClientMessage::Request { payload, .. } = through_the_line(&request_message(1, request).unwrap())
    else {
        panic!("not a request");
    };
    let source = &payload["sources"][0];
    assert_eq!(source["name"], json!("note.txt"));
    assert_eq!(
        crate::agent::contract::js::as_uint8array(&source["bytes"]),
        Some(b"hello".to_vec())
    );
}

#[test]
fn the_host_refuses_channels_it_does_not_serve() {
    assert!(matches!(
        read_request("agent:unknown", &json!({})),
        Err(HostProtocolError::UnknownChannel(channel)) if channel == "agent:unknown"
    ));
    assert!(matches!(
        read_request(AgentOperation::ManageExecutions.channel(), &json!({})),
        Err(HostProtocolError::NotHostOperation(_))
    ));
    assert!(matches!(
        read_request("agent:session-create", &json!({"runtimeId": "codex"})),
        Err(HostProtocolError::Contract(message)) if message.contains("rootPath")
    ));
}

#[test]
fn replies_read_back_as_the_operation_typed_answer() {
    let open_failed = json!({
        "status": "failed",
        "error": {"code": "SESSION_NOT_FOUND", "message": "This saved session is unavailable.", "retryable": false},
    });
    let reply = through_the_line(&HostMessage::Reply { id: 9, payload: open_failed });
    let HostMessage::Reply { id, payload } = reply else {
        panic!("not a reply");
    };
    assert_eq!(id, 9);
    let Ok(AgentResponse::Opened(SessionOpenResult::Failed(failure))) =
        read_reply(AgentOperation::OpenSession, &payload)
    else {
        panic!("not an open failure");
    };
    assert_eq!(failure.code, "SESSION_NOT_FOUND");

    let watermark = json!({
        "subscriptionId": "subscription-1", "streamId": "stream-1",
        "revision": 4, "acknowledgedRevision": 3, "resyncRequired": false,
    });
    let HostMessage::Reply { payload, .. } =
        through_the_line(&HostMessage::Reply { id: 10, payload: watermark })
    else {
        panic!("not a reply");
    };
    let Ok(AgentResponse::FeedWatermark(read)) =
        read_reply(AgentOperation::ReadFeedWatermark, &payload)
    else {
        panic!("not a watermark");
    };
    assert_eq!((read.revision, read.acknowledged_revision), (4, Some(3)));
}

#[test]
fn a_failed_operation_crosses_as_its_failure_envelope() {
    let failure = OperationFailure {
        schema_version: 1,
        code: "AGENT_HOST_UNAVAILABLE".into(),
        message: "The Agent host is not running.".into(),
        retryable: true,
        actions: vec![],
        runtime_id: None,
        operation: Some("createAgentSession".into()),
        stage: None,
        status: None,
    };
    let HostMessage::Reply { payload, .. } = through_the_line(&HostMessage::Reply {
        id: 3,
        payload: failure_payload(&failure),
    }) else {
        panic!("not a reply");
    };
    match read_reply(AgentOperation::CreateSession, &payload) {
        Err(ResponseError::Failed(read)) => assert_eq!(*read, failure),
        other => panic!("not a failure: {other:?}"),
    }
}

#[test]
fn frames_keep_their_order_and_read_back_as_session_frames() {
    let resync = json!({
        "type": "resync-required", "subscriptionId": "subscription-1",
        "streamId": "stream-1", "revision": 5,
    });
    let HostMessage::Frame { sequence, frame } =
        through_the_line(&HostMessage::Frame { sequence: 12, frame: resync.clone() })
    else {
        panic!("not a frame");
    };
    assert_eq!(sequence, 12);
    assert_eq!(frame, resync);
    assert_eq!(
        read_frame(&frame),
        SessionFrame::ResyncRequired {
            subscription_id: "subscription-1".into(),
            stream_id: "stream-1".into(),
            revision: 5,
        }
    );
    assert!(matches!(
        read_frame(&json!({"type": "delta", "subscriptionId": "s"})),
        SessionFrame::Malformed { .. }
    ));
}

#[test]
fn session_status_events_cross_unchanged() {
    let status = json!({"sessionId": "session-1", "status": "running"});
    assert_eq!(
        through_the_line(&HostMessage::SessionStatus { sequence: 2, status: status.clone() }),
        HostMessage::SessionStatus { sequence: 2, status }
    );
}

#[test]
fn client_messages_are_tagged_kebab_case_json() {
    let value: Value = serde_json::from_slice(
        &encode_line(&ClientMessage::Hello(hello(1, 1, "t"))).unwrap(),
    )
    .unwrap();
    assert_eq!(
        value,
        json!({"type": "hello", "protocolVersion": 1, "minProtocolVersion": 1,
               "client": "puppyone-desktop/0.6.0", "token": "t"})
    );
    for message in [
        ClientMessage::AuthorizeRoots { roots: vec![ROOT.into()] },
        ClientMessage::Goodbye,
    ] {
        assert_eq!(through_the_line(&message), message);
    }
}

#[test]
fn the_line_codec_bounds_every_message() {
    assert_eq!(MAX_LINE_BYTES, 32 * 1024 * 1024);
    assert_eq!(
        decode_line::<ClientMessage>(b"{\"type\":\"goodbye\"}\r\n").unwrap(),
        ClientMessage::Goodbye
    );
    let huge = HostMessage::Frame { sequence: 1, frame: Value::String("x".repeat(MAX_LINE_BYTES)) };
    assert!(matches!(encode_line(&huge), Err(HostProtocolError::TooLarge(_))));
    let oversized = vec![b' '; MAX_LINE_BYTES + 1];
    assert!(matches!(
        decode_line::<ClientMessage>(&oversized),
        Err(HostProtocolError::TooLarge(_))
    ));
    assert!(matches!(
        decode_line::<ClientMessage>(b"{\"type\":\"launch-missiles\"}\n"),
        Err(HostProtocolError::Malformed(_))
    ));
    assert!(matches!(
        decode_line::<ClientMessage>(b"not json\n"),
        Err(HostProtocolError::Malformed(_))
    ));
}

#[test]
fn the_handshake_welcomes_a_client_that_shares_a_version() {
    let welcome = negotiate(&hello(1, 1, "secret-token"), &host()).unwrap();
    assert_eq!(welcome.protocol_version, HOST_PROTOCOL_VERSION);
    assert_eq!(welcome.host_version, "0.6.0");
    assert_eq!(welcome.operations.len(), AgentOperation::MAIN.len());
    assert!(welcome.operations.contains(&"agent:turn-start".to_string()));
    assert_eq!(
        welcome.capabilities,
        vec![HostCapability::SessionFrames, HostCapability::SessionStatuses]
    );
    // A newer client that still speaks this Host's version gets this version.
    let newer = negotiate(&hello(HOST_PROTOCOL_VERSION + 3, 1, "secret-token"), &host()).unwrap();
    assert_eq!(newer.protocol_version, HOST_PROTOCOL_VERSION);
    assert_eq!(
        through_the_line(&HostMessage::Welcome(welcome.clone())),
        HostMessage::Welcome(welcome)
    );
}

#[test]
fn the_handshake_refuses_with_a_structured_reason() {
    let too_new = negotiate(
        &hello(HOST_PROTOCOL_VERSION + 2, HOST_PROTOCOL_VERSION + 1, "secret-token"),
        &host(),
    )
    .unwrap_err();
    assert_eq!(too_new.code, RefusalCode::VersionUnsupported);
    assert_eq!(too_new.host_protocol_version, HOST_PROTOCOL_VERSION);
    assert_eq!(too_new.min_protocol_version, MIN_HOST_PROTOCOL_VERSION);

    let too_old = negotiate(&hello(MIN_HOST_PROTOCOL_VERSION - 1, 0, "secret-token"), &host())
        .unwrap_err();
    assert_eq!(too_old.code, RefusalCode::VersionUnsupported);

    // The token is checked first: a stranger learns nothing about versions.
    let stranger = negotiate(&hello(99, 99, "guess"), &host()).unwrap_err();
    assert_eq!(stranger.code, RefusalCode::Unauthorized);
    let refused: Value =
        serde_json::from_slice(&encode_line(&HostMessage::Refused(stranger)).unwrap()).unwrap();
    assert_eq!(refused["type"], json!("refused"));
    assert_eq!(refused["code"], json!("unauthorized"));
}

#[test]
fn the_local_host_lives_in_the_data_directory_under_fixed_names() {
    let paths = local_host_paths(std::path::Path::new("/data"));
    assert_eq!(paths.socket, std::path::Path::new("/data/agent-host.sock"));
    assert_eq!(paths.token, std::path::Path::new("/data/agent-host.token"));
}
