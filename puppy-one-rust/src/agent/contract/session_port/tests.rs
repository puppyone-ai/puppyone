use super::*;
use crate::agent::contract::dto::ActivityMedia;
use serde_json::json;

#[test]
fn capabilities_presets_accurately_describe_local_remote_and_cloud() {
    let local = MachineCapabilities::local(
        vec![
            ProviderCapability {
                id: "claude-code".into(),
                display_name: "Claude Code".into(),
                ..Default::default()
            },
            ProviderCapability {
                id: "codex".into(),
                display_name: "Codex".into(),
                ..Default::default()
            },
        ],
        true,
        true,
    );
    assert_eq!(local.machine_kind, MachineKind::Local);
    assert!(local.supports_provider_picker());
    assert!(local.attachments.images);
    assert!(local.attachments.files);
    assert!(!local.collaboration.team_visibility);

    let remote = MachineCapabilities::remote_host(vec![
        ProviderCapability {
            id: "pi".into(),
            display_name: "Pi".into(),
            ..Default::default()
        },
        ProviderCapability {
            id: "codex".into(),
            display_name: "Codex".into(),
            ..Default::default()
        },
    ]);
    assert_eq!(remote.machine_kind, MachineKind::RemoteHost);
    assert!(remote.supports_provider_picker());
    assert!(remote.supports_durable_cursor);
    assert!(remote.attachments.images);

    let cloud = MachineCapabilities::cloud_hosted();
    assert_eq!(cloud.machine_kind, MachineKind::Cloud);
    assert!(!cloud.supports_provider_picker());
    assert_eq!(cloud.providers[0].id, "cloud-pi");
    assert!(cloud.attachments.images);
    assert!(!cloud.attachments.files);
    assert!(cloud.collaboration.team_visibility);
    assert!(cloud.collaboration.takeover);
    assert!(cloud.supports_durable_cursor);
}

#[test]
fn submit_turn_validates_multimodal_attachments_against_capabilities() {
    let cloud = MachineCapabilities::cloud_hosted();
    let local = MachineCapabilities::local(vec![], true, false);

    // Cloud accepts text + workspace mention + up to 4 valid PNG/JPEG/GIF/WebP images.
    let valid_cloud = SubmitTurn {
        request_id: "req-1".into(),
        visibility: Some(SessionVisibility::Project),
        parts: vec![
            InputPart::Text {
                text: "Check this layout".into(),
            },
            InputPart::WorkspaceMention {
                relative_path: "src/app/mod.rs".into(),
                display_name: Some("mod.rs".into()),
            },
            InputPart::Attachment(InlineAttachment {
                kind: AttachmentKind::Image,
                name: "screen.png".into(),
                mime_type: "image/png".into(),
                data_base64: "iVBORw0KGgo=".into(),
            }),
        ],
        ..Default::default()
    };
    assert!(valid_cloud.validate_for(&cloud).is_ok());
    assert_eq!(valid_cloud.prompt_text(), "Check this layout @src/app/mod.rs");
    assert_eq!(valid_cloud.image_attachments().len(), 1);
    assert_eq!(valid_cloud.workspace_mentions(), vec!["src/app/mod.rs"]);

    // Cloud rejects raw non-image file attachments.
    let cloud_file = SubmitTurn {
        request_id: "req-2".into(),
        parts: vec![InputPart::Attachment(InlineAttachment {
            kind: AttachmentKind::File,
            name: "dump.bin".into(),
            mime_type: "application/octet-stream".into(),
            data_base64: "AAAA".into(),
        })],
        ..Default::default()
    };
    assert_eq!(
        cloud_file.validate_for(&cloud).unwrap_err().code,
        SessionPortErrorCode::Unsupported
    );

    // Unsupported image MIME type is rejected.
    let bad_mime = SubmitTurn {
        request_id: "req-3".into(),
        parts: vec![InputPart::Attachment(InlineAttachment {
            kind: AttachmentKind::Image,
            name: "vector.svg".into(),
            mime_type: "image/svg+xml".into(),
            data_base64: "PHN2Zz4=".into(),
        })],
        ..Default::default()
    };
    assert_eq!(
        bad_mime.validate_for(&cloud).unwrap_err().code,
        SessionPortErrorCode::InvalidInput
    );

    // More than max_images (4) is rejected.
    let too_many = SubmitTurn {
        request_id: "req-4".into(),
        parts: (0..5)
            .map(|idx| {
                InputPart::Attachment(InlineAttachment {
                    kind: AttachmentKind::Image,
                    name: format!("img-{idx}.png"),
                    mime_type: "image/png".into(),
                    data_base64: "iVBORw0KGgo=".into(),
                })
            })
            .collect(),
        ..Default::default()
    };
    assert_eq!(
        too_many.validate_for(&cloud).unwrap_err().code,
        SessionPortErrorCode::InvalidInput
    );

    // Local rejects project-shared visibility.
    assert_eq!(
        valid_cloud.validate_for(&local).unwrap_err().code,
        SessionPortErrorCode::Unsupported
    );
}

#[test]
fn apply_run_event_enforces_cursor_monotonicity_and_reset_reconciliation() {
    let mut run = DurableRun {
        id: "run-1".into(),
        session_id: "sess-1".into(),
        request_id: "req-1".into(),
        prompt: "Hi".into(),
        state: DurableRunState::Running,
        sequence: 0,
        ..Default::default()
    };

    assert!(apply_run_event(
        &mut run,
        &RunEvent {
            run_id: "run-1".into(),
            seq: 1,
            kind: RunEventKind::TextDelta {
                delta: "Hello ".into()
            },
        }
    ));
    // Duplicate / stale sequence is ignored idempotently.
    assert!(!apply_run_event(
        &mut run,
        &RunEvent {
            run_id: "run-1".into(),
            seq: 1,
            kind: RunEventKind::TextDelta {
                delta: "Hello ".into()
            },
        }
    ));
    assert!(apply_run_event(
        &mut run,
        &RunEvent {
            run_id: "run-1".into(),
            seq: 2,
            kind: RunEventKind::TextDelta {
                delta: "world!".into()
            },
        }
    ));
    assert_eq!(run.assistant_text, "Hello world!");
    assert_eq!(run.sequence, 2);

    // Authoritative Terminal snapshot replaces state cleanly.
    let mut final_run = run.clone();
    final_run.state = DurableRunState::Succeeded;
    final_run.sequence = 5;
    assert!(apply_run_event(
        &mut run,
        &RunEvent {
            run_id: "run-1".into(),
            seq: 5,
            kind: RunEventKind::Terminal {
                run: Box::new(final_run),
            },
        }
    ));
    assert_eq!(run.state, DurableRunState::Succeeded);
    assert_eq!(run.sequence, 5);
}

#[test]
fn project_durable_runs_produces_transcript_parts_and_preserves_tool_media() {
    let runs = vec![DurableRun {
        id: "run-42".into(),
        session_id: "sess-9".into(),
        request_id: "req-42".into(),
        prompt: "Take a screenshot".into(),
        state: DurableRunState::Succeeded,
        sequence: 4,
        assistant_text: "Captured the homepage.".into(),
        sender_id: Some("user-alice".into()),
        sender_name: Some("Alice".into()),
        visibility: SessionVisibility::Project,
        tools: vec![DurableToolCall {
            call_id: "call-1".into(),
            name: "browser_screenshot".into(),
            input: json!({ "path": "screens/home.png" }),
            state: "completed".into(),
            output_text: "Saved screens/home.png".into(),
            media: vec![ActivityMedia {
                mime_type: "image/png".into(),
                data_base64: "iVBORw0KGgo=".into(),
                alt: Some("Homepage".into()),
            }],
            is_error: false,
        }],
        ..Default::default()
    }];

    let proj = project_durable_runs(&runs, Some("user-bob"));
    assert_eq!(proj.turns.len(), 1);
    assert_eq!(proj.turns[0].status, "completed");
    assert_eq!(proj.messages.len(), 2);
    assert_eq!(proj.messages[0].sender_name.as_deref(), Some("Alice"));
    assert_eq!(proj.messages[0].sender_is_self, Some(false));
    assert_eq!(proj.activities.len(), 1);
    assert_eq!(proj.activities[0].media.len(), 1);
    assert_eq!(proj.activities[0].media[0].mime_type, "image/png");
    let part = crate::agent::contract::dto::Part::of_activity(&proj.activities[0]);
    assert_eq!(part.media.len(), 1);
}

#[test]
fn session_port_types_roundtrip_json_cleanly() {
    let turn = SubmitTurn {
        request_id: "550e8400-e29b-41d4-a716-446655440000".into(),
        session_id: Some("sess-1".into()),
        provider_id: Some("pi".into()),
        model_id: Some("claude-sonnet-4".into()),
        mode_id: Some("agent".into()),
        visibility: Some(SessionVisibility::Private),
        parts: vec![
            InputPart::Text {
                text: "Explain".into(),
            },
            InputPart::WorkspaceMention {
                relative_path: "README.md".into(),
                display_name: None,
            },
            InputPart::Attachment(InlineAttachment {
                kind: AttachmentKind::Image,
                name: "diagram.webp".into(),
                mime_type: "image/webp".into(),
                data_base64: "UklGRg==".into(),
            }),
        ],
    };
    let wire = serde_json::to_string(&turn).expect("serialize");
    let decoded: SubmitTurn = serde_json::from_str(&wire).expect("deserialize");
    assert_eq!(decoded, turn);
}
