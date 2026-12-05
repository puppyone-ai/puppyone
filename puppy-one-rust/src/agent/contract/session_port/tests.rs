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

#[test]
fn incremental_projector_emits_token_deltas_tools_media_approvals_and_terminal_from_display_patches()
{
    use crate::agent::contract::display_state::{
        create_agent_display_patch, create_empty_agent_display,
    };
    use crate::agent::contract::display_types::AgentDisplay;
    use crate::agent::contract::dto::{AgentProjection, DisplayPatch};

    let build_display = |running_turn: Option<&str>,
                         term: &str,
                         text: &str,
                         tool_status: Option<&str>,
                         has_media: bool,
                         has_approval: bool| {
        let mut activities = Vec::new();
        if let Some(status) = tool_status {
            let mut act = json!({
                "id": "act-1",
                "turnId": "t-1",
                "itemId": "call-1",
                "kind": "tool",
                "label": "browser_screenshot",
                "status": status,
                "detail": { "path": "shot.png" },
                "output": if status == "completed" { "Saved shot.png" } else { "" },
                "sequence": 2,
                "updatedSequence": 2,
            });
            if has_media {
                act["media"] = json!([{
                    "mimeType": "image/png",
                    "dataBase64": "iVBORw0KGgo=",
                    "alt": "Shot"
                }]);
            }
            activities.push(act);
        }
        let approvals = if has_approval {
            vec![json!({
                "requestId": "call-approve-1",
                "turnId": "t-1",
                "itemId": "call-approve-1",
                "kind": "command",
                "title": "bash",
                "command": "cargo test",
                "cwd": null,
                "commandActions": [],
                "networkApprovalContext": null,
                "grantRoot": null,
                "policyChangeRequested": false,
                "reason": null,
                "availableDecisions": ["accept", "decline"],
                "sequence": 3,
            })]
        } else {
            Vec::new()
        };
        let messages = if text.is_empty() {
            Vec::new()
        } else {
            vec![json!({
                "id": "m-asst-1",
                "turnId": "t-1",
                "itemId": null,
                "role": "assistant",
                "text": text,
                "streaming": running_turn.is_some(),
                "terminalState": if running_turn.is_none() { Some(term) } else { None },
                "sequence": 4,
                "updatedSequence": 4,
            })]
        };
        AgentDisplay::from_value(&json!({
            "schemaVersion": 1,
            "sessionState": "active",
            "lastSequence": 4,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false },
            "missingRanges": [],
            "messages": messages,
            "activities": activities,
            "approvals": approvals,
            "questions": [],
            "turns": [{
                "id": "t-1",
                "status": if running_turn.is_some() { "running" } else { term },
                "startedAtSequence": 1,
                "completedAtSequence": if running_turn.is_none() { Some(4) } else { None },
                "partIds": [],
            }],
            "parts": [],
            "rows": [],
            "connectionStatus": null,
            "runningTurnId": running_turn,
            "terminalState": if running_turn.is_none() { Some(term) } else { None },
            "usage": null,
            "presentation": {
                "phase": if has_approval { "waiting" } else if running_turn.is_some() { "running" } else { "ready" },
                "terminalState": if running_turn.is_some() { "running" } else { term },
                "pendingPrompt": null,
                "submitting": false,
                "stopping": false,
            }
        }))
        .unwrap()
    };

    let d0 = create_empty_agent_display();
    let mut proj = AgentProjection::project(&d0, None).unwrap();
    let mut projector = IncrementalRunProjector::new(Some("t-1".into()));

    // Frame 1: first token chunk + running tool started.
    let d1 = build_display(Some("t-1"), "running", "Hello", Some("running"), false, false);
    let patch1 = DisplayPatch(create_agent_display_patch(&d0, &d1));
    proj = proj.apply(&patch1).expect("apply patch 1");
    let s1 = projector.observe(&proj);
    assert!(s1.terminal.is_none());
    assert!(!s1.waiting_approval);
    assert!(matches!(s1.events[0], RunEventKind::ToolStarted { .. }));
    assert_eq!(
        s1.events[1],
        RunEventKind::TextDelta {
            delta: "Hello".into()
        }
    );

    // Frame 2: second token chunk + tool completed with ActivityMedia + approval requested.
    let d2 = build_display(
        Some("t-1"),
        "running",
        "Hello, world",
        Some("completed"),
        true,
        true,
    );
    let patch2 = DisplayPatch(create_agent_display_patch(&d1, &d2));
    proj = proj.apply(&patch2).expect("apply patch 2");
    let s2 = projector.observe(&proj);
    assert!(s2.waiting_approval);
    assert!(s2.terminal.is_none());
    assert!(s2.events.iter().any(|e| matches!(
        e,
        RunEventKind::ToolCompleted { tool } if tool.call_id == "call-1" && tool.media.len() == 1
    )));
    assert!(s2.events.iter().any(|e| matches!(
        e,
        RunEventKind::TextDelta { delta } if delta == ", world"
    )));
    assert!(s2.events.iter().any(|e| matches!(
        e,
        RunEventKind::StateChanged {
            state: DurableRunState::WaitingApproval,
            ..
        }
    )));

    // Frame 3: approval resolved, final token chunk arrives, turn finishes.
    let d3 = build_display(
        None,
        "completed",
        "Hello, world!",
        Some("completed"),
        true,
        false,
    );
    let patch3 = DisplayPatch(create_agent_display_patch(&d2, &d3));
    proj = proj.apply(&patch3).expect("apply patch 3");
    let s3 = projector.observe(&proj);
    assert!(!s3.waiting_approval);
    assert_eq!(s3.terminal, Some(DurableRunState::Succeeded));
    assert!(s3.events.iter().any(|e| matches!(
        e,
        RunEventKind::TextDelta { delta } if delta == "!"
    )));
}

#[test]
fn run_artifacts_roundtrip_apply_idempotently_and_project_into_display() {
    let mut run = DurableRun {
        id: "run-art-1".into(),
        session_id: "sess-art-1".into(),
        request_id: "req-art-1".into(),
        prompt: "Build KPI dashboard".into(),
        state: DurableRunState::Running,
        sequence: 0,
        ..DurableRun::default()
    };

    let html_artifact = RunArtifact {
        id: "art-html-1".into(),
        kind: ArtifactKind::Html,
        title: Some("KPI Dashboard".into()),
        source: ArtifactSource::WorkspacePath {
            relative_path: "reports/kpi.html".into(),
        },
        preview_png_base64: Some("iVBORw0KGgo=".into()),
        created_by_tool: Some("write".into()),
    };
    let inline_artifact = RunArtifact {
        id: "art-inline-1".into(),
        kind: ArtifactKind::Html,
        title: Some("Inline Preview".into()),
        source: ArtifactSource::InlineHtml {
            html: "<div><h1>Revenue +42%</h1></div>".into(),
        },
        preview_png_base64: None,
        created_by_tool: Some("preview_html".into()),
    };

    let ev1 = RunEvent {
        run_id: "run-art-1".into(),
        seq: 1,
        kind: RunEventKind::ArtifactPublished {
            artifact: html_artifact.clone(),
        },
    };
    let ev2 = RunEvent {
        run_id: "run-art-1".into(),
        seq: 2,
        kind: RunEventKind::ArtifactPublished {
            artifact: inline_artifact.clone(),
        },
    };
    // JSON round-trip check.
    let wire = serde_json::to_string(&ev1).expect("serialize artifact event");
    let decoded: RunEvent = serde_json::from_str(&wire).expect("deserialize artifact event");
    assert_eq!(decoded, ev1);

    assert!(apply_run_event(&mut run, &ev1));
    assert!(!apply_run_event(&mut run, &ev1)); // duplicate seq ignored
    assert!(apply_run_event(&mut run, &ev2));
    assert_eq!(run.artifacts.len(), 2);

    // Updating the same artifact id replaces in place rather than duplicating.
    let updated = RunEvent {
        run_id: "run-art-1".into(),
        seq: 3,
        kind: RunEventKind::ArtifactPublished {
            artifact: RunArtifact {
                title: Some("KPI Dashboard v2".into()),
                ..html_artifact
            },
        },
    };
    assert!(apply_run_event(&mut run, &updated));
    assert_eq!(run.artifacts.len(), 2);
    assert_eq!(
        run.artifacts[0].title.as_deref(),
        Some("KPI Dashboard v2")
    );

    // Projection surfaces both workspace HTML artifact (with offline preview media)
    // and inline HTML artifact directly into `AgentProjection.activities`.
    run.state = DurableRunState::Succeeded;
    let proj = project_durable_runs(&[run], None);
    assert_eq!(proj.activities.len(), 2);
    assert_eq!(proj.activities[0].label, "KPI Dashboard v2");
    assert_eq!(proj.activities[0].detail.text("path"), Some("reports/kpi.html"));
    assert_eq!(proj.activities[0].detail.text("artifactKind"), Some("html"));
    assert_eq!(proj.activities[0].media.len(), 1);
    assert_eq!(proj.activities[0].media[0].mime_type, "image/png");
    assert_eq!(
        proj.activities[1].detail.text("inlineHtml"),
        Some("<div><h1>Revenue +42%</h1></div>")
    );
}
