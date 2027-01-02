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

    let remote = MachineCapabilities::remote_computer(vec![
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
    assert_eq!(remote.machine_kind, MachineKind::RemoteComputer);
    assert_eq!(
        serde_json::to_value(remote.machine_kind).unwrap(),
        "remote_host"
    );
    assert_eq!(
        serde_json::from_str::<MachineKind>(r#""remote_host""#).unwrap(),
        remote.machine_kind
    );
    assert!(remote.supports_provider_picker());
    assert!(remote.supports_durable_cursor);
    assert!(remote.attachments.images);

    let cloud = MachineCapabilities::cloud_computer(vec![ProviderCapability {
        id: "puppyone-agent".into(),
        display_name: "PuppyOne Agent".into(),
        icon_key: Some("puppyone-agent".into()),
        billing: ProviderBillingMode::ManagedBilled,
        ..Default::default()
    }]);
    assert_eq!(cloud.machine_kind, MachineKind::Cloud);
    assert!(!cloud.supports_provider_picker());
    assert_eq!(cloud.providers[0].id, "puppyone-agent");
    assert!(cloud.attachments.images);
    assert!(!cloud.attachments.files);
    assert!(cloud.collaboration.team_visibility);
    assert!(cloud.collaboration.takeover);
    assert!(cloud.supports_durable_cursor);
}

#[test]
fn submit_turn_validates_multimodal_attachments_against_capabilities() {
    let cloud = MachineCapabilities::cloud_computer(vec![]);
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
            text_offset: None,
            origin: None,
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
fn server_history_preserves_submission_for_chat_attribution() {
    let runs = [DurableRun {
        id: "agent-turn".into(),
        request_id: "host-run-42".into(),
        prompt: "hello".into(),
        ..Default::default()
    }];
    let projection = project_durable_runs(&runs, None);
    let question = crate::agent::contract::dto::Part::of_message(&projection.messages[0]);
    assert_eq!(question.text, "hello");
    assert_eq!(question.turn_id.as_deref(), Some("agent-turn"));
    assert_eq!(question.submission_id.as_deref(), Some("host-run-42"));
}

#[test]
fn submission_identity_is_the_request_not_the_run_or_prompt() {
    let ids = [
        "550e8400-e29b-41d4-a716-446655440000",
        "client-request",
        "",
        "  ",
    ];
    let runs = ids
        .iter()
        .enumerate()
        .map(|(i, id)| DurableRun {
            id: format!("host-run-{i}"),
            request_id: (*id).into(),
            prompt: "again".into(),
            state: DurableRunState::Succeeded,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let display = project_durable_runs(&runs, None);
    let actual = display
        .messages
        .iter()
        .map(|m| m.submission_id.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(actual, [Some(ids[0]), Some(ids[1]), None, None]);
}

#[test]
fn session_port_types_roundtrip_json_cleanly() {
    let turn = SubmitTurn {
        request_id: "550e8400-e29b-41d4-a716-446655440000".into(),
        session_id: Some("sess-1".into()),
        provider_id: Some("pi".into()),
        model_id: Some("claude-sonnet-4".into()),
        effort: Some("high".into()),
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
            InputPart::StagedReference {
                id: "ref-1".into(),
            },
        ],
        mentions: vec![crate::agent::contract::dto::PromptMention {
            reference_id: "ref-1".into(),
            start: 0,
            end: 7,
        }],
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
        content_revision: Some("1024:1700000000".into()),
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
        content_revision: None,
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
    assert_eq!(
        proj.activities[0].detail.text("artifactRevision"),
        Some("1024:1700000000")
    );
    assert_eq!(proj.activities[0].media.len(), 1);
    assert_eq!(proj.activities[0].media[0].mime_type, "image/png");
    assert_eq!(
        proj.activities[1].detail.text("inlineHtml"),
        Some("<div><h1>Revenue +42%</h1></div>")
    );
}

#[test]
fn artifact_policy_matrix_covers_all_file_categories_and_routing() {
    let cases = [
        (
            "charts/plot.png",
            ArtifactCategory::Image,
            "image",
            ChatBlockPresentation::InlineImage,
            ClickTargetSurface::Preview,
            true,
        ),
        (
            "icons/diagram.svg",
            ArtifactCategory::Image,
            "image",
            ChatBlockPresentation::InlineImage,
            ClickTargetSurface::Preview,
            true,
        ),
        (
            "demos/double-encryption.html",
            ArtifactCategory::Html,
            "globe-2",
            ChatBlockPresentation::HtmlPreviewCard,
            ClickTargetSurface::Preview,
            true,
        ),
        (
            "reports/q4.pdf",
            ArtifactCategory::Document,
            "file-text",
            ChatBlockPresentation::DocumentPreviewCard,
            ClickTargetSurface::Preview,
            true,
        ),
        (
            "docs/architecture.md",
            ArtifactCategory::Document,
            "file-text",
            ChatBlockPresentation::DocumentPreviewCard,
            ClickTargetSurface::Preview,
            false,
        ),
        (
            "data/sales.csv",
            ArtifactCategory::TableData,
            "table-2",
            ChatBlockPresentation::TablePreviewCard,
            ClickTargetSurface::Preview,
            true,
        ),
        (
            "data/app.sqlite",
            ArtifactCategory::TableData,
            "database",
            ChatBlockPresentation::TablePreviewCard,
            ClickTargetSurface::Preview,
            false,
        ),
        (
            "recordings/demo.mp4",
            ArtifactCategory::Media,
            "play",
            ChatBlockPresentation::MediaPreviewCard,
            ClickTargetSurface::Preview,
            true,
        ),
        (
            "design/flow.excalidraw",
            ArtifactCategory::Whiteboard,
            "layers",
            ChatBlockPresentation::WhiteboardPreviewCard,
            ClickTargetSurface::Preview,
            true,
        ),
        (
            "src/app/mod.rs:42",
            ArtifactCategory::Code,
            "code-xml",
            ChatBlockPresentation::CompactChip,
            ClickTargetSurface::Preview,
            false,
        ),
        (
            "src/features/",
            ArtifactCategory::Directory,
            "folder",
            ChatBlockPresentation::CompactChip,
            ClickTargetSurface::Files,
            false,
        ),
        (
            "bundle/archive.zip",
            ArtifactCategory::Binary,
            "archive",
            ChatBlockPresentation::CompactChip,
            ClickTargetSurface::External,
            false,
        ),
    ];

    for (path, category, icon, block_mode, click_target, auto_fs) in cases {
        let p = policy_for_path(path);
        assert_eq!(p.category, category, "category mismatch for {path}");
        assert_eq!(p.icon_name, icon, "icon mismatch for {path}");
        assert_eq!(p.block_mode, block_mode, "block_mode mismatch for {path}");
        assert_eq!(
            p.click_target, click_target,
            "click_target mismatch for {path}"
        );
        assert_eq!(
            p.auto_surface_from_fs_diff, auto_fs,
            "auto_fs mismatch for {path}"
        );
    }

    let local_url = policy_for_url("http://localhost:3000/preview");
    assert_eq!(local_url.category, ArtifactCategory::WebUrl);
    assert_eq!(local_url.icon_name, "globe-2");
    assert_eq!(local_url.badge_label, "LOCAL");
    assert_eq!(local_url.click_target, ClickTargetSurface::Browser);

    let ext_url = policy_for_url("https://puppyone.ai/docs");
    assert_eq!(ext_url.badge_label, "WEB");
    assert_eq!(ext_url.click_target, ClickTargetSurface::Browser);
}

#[test]
fn artifact_policy_filters_noisy_paths_and_deduplicates_markdown_blocks() {
    assert!(is_ignored_workspace_artifact_path("node_modules/pkg/index.html"));
    assert!(is_ignored_workspace_artifact_path("target/doc/index.html"));
    assert!(is_ignored_workspace_artifact_path(".git/objects/ab/cd"));
    assert!(is_ignored_workspace_artifact_path("dist/bundle.html"));
    assert!(is_ignored_workspace_artifact_path("reports/.draft.html"));
    assert!(is_ignored_workspace_artifact_path("reports/temp.html.tmp"));
    assert!(!is_ignored_workspace_artifact_path("demos/double-encryption.html"));
    assert!(!is_ignored_workspace_artifact_path("charts/output.png"));

    let md = "\
我会做一个可以在浏览器打开的 HTML 演示。

[打开 HTML 互动演示：二次加密是怎么回事？](./demos/double-encryption.html)

这里按把同一条消息连续加密两次来讲解，也可以参考 [inline link](notes/ignored-inline.html) 了解背景。

![图表](charts/plot.png)

```html
[not a link](fake/inside-fence.html)
```

`src/main.rs`
";
    let explicit = extract_explicit_markdown_artifact_paths(md, None);
    assert!(explicit.contains("demos/double-encryption.html"));
    assert!(explicit.contains("charts/plot.png"));
    assert!(!explicit.contains("notes/ignored-inline.html"));
    assert!(!explicit.contains("fake/inside-fence.html"));
    assert!(!explicit.contains("src/main.rs"));
}

#[test]
fn artifact_policy_preview_extractors_handle_html_markdown_and_csv() {
    assert_eq!(
        extract_html_title_fast("<!doctype html><html><head><title>二次加密 &amp; RSA</title></head></html>"),
        Some("二次加密 & RSA".into())
    );
    let md = "---\ntitle: Spec\n---\n\n# Architecture Plan\n\nUnified 5-layer pipeline.\nSecond line.\nThird line.\nFourth line.\n";
    let excerpt = extract_markdown_excerpt(md, 3, 60);
    assert_eq!(
        excerpt,
        vec![
            "Architecture Plan",
            "Unified 5-layer pipeline.",
            "Second line."
        ]
    );
    let csv = "name,score,status\n\"Alice, A\",98,ok\nBob,84,ok\nCara,91,ok\nDan,77,warn\n";
    let table = extract_csv_preview(csv, ',', 2, 3).expect("csv summary");
    assert_eq!(table.headers, vec!["name", "score", "status"]);
    assert_eq!(table.total_rows, 4);
    assert_eq!(table.total_cols, 3);
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.rows[0], vec!["Alice, A", "98", "ok"]);
}

#[test]
fn project_durable_runs_handles_team_attribution_approvals_and_terminal_states() {
    let run_waiting = DurableRun {
        id: "run-wait".into(),
        session_id: "sess-team".into(),
        request_id: "req-1".into(),
        provider_id: Some("cloud-pi".into()),
        prompt: "Clean temp build dir".into(),
        state: DurableRunState::WaitingApproval,
        sequence: 3,
        assistant_text: "Checking directory...".into(),
        tools: vec![DurableToolCall {
            call_id: "call-bash-1".into(),
            name: "bash".into(),
            input: json!({ "command": "rm -rf tmp-build" }),
            state: "waiting".into(),
            output_text: String::new(),
            media: Vec::new(),
            is_error: false,
            text_offset: None,
            origin: None,
        }],
        sender_id: Some("user-alice".into()),
        sender_name: Some("Alice".into()),
        visibility: SessionVisibility::Project,
        ..Default::default()
    };

    let proj = project_durable_runs(&[run_waiting], Some("user-bob"));
    assert_eq!(proj.approvals.len(), 1);
    assert_eq!(proj.approvals[0].request_id, "call-bash-1");
    assert_eq!(proj.approvals[0].command.as_deref(), Some("rm -rf tmp-build"));
    assert_eq!(proj.presentation.as_ref().map(|p| p.phase.as_str()), Some("waiting"));
    let user_msg = proj.messages.iter().find(|m| m.role == "user").unwrap();
    assert_eq!(user_msg.sender_id.as_deref(), Some("user-alice"));
    assert_eq!(user_msg.sender_name.as_deref(), Some("Alice"));
    assert_eq!(user_msg.sender_is_self, Some(false));

    for (state, expected) in [
        (DurableRunState::Stopped, "interrupted"),
        (DurableRunState::Failed, "failed"),
        (DurableRunState::Conflict, "failed"),
        (DurableRunState::OutcomeUnknown, "outcome-unknown"),
    ] {
        let terminal_run = DurableRun {
            id: format!("run-{}", state.as_str()),
            session_id: "sess-term".into(),
            request_id: "req-term".into(),
            prompt: "Run job".into(),
            state,
            sequence: 2,
            assistant_text: "Partial".into(),
            ..Default::default()
        };
        let p = project_durable_runs(&[terminal_run], None);
        assert_eq!(
            p.presentation.as_ref().map(|v| v.terminal_state.as_str()),
            Some(expected),
            "terminal presentation for {state:?}"
        );
    }
}

#[test]
fn submit_turn_rejects_team_visibility_on_local_and_accepts_on_cloud() {
    let local_caps = MachineCapabilities::local(vec![], true, true);
    let cloud_caps = MachineCapabilities::cloud_computer(vec![]);
    let shared_turn = SubmitTurn {
        request_id: "req-vis".into(),
        visibility: Some(SessionVisibility::Project),
        parts: vec![InputPart::Text {
            text: "Hello team".into(),
        }],
        ..Default::default()
    };

    let err = shared_turn.validate_for(&local_caps).unwrap_err();
    assert_eq!(err.code, SessionPortErrorCode::Unsupported);
    assert!(shared_turn.validate_for(&cloud_caps).is_ok());
}

/// A small deterministic random source for the display-feed checks.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// One random change to a session's runs: a new turn, more text, a tool
/// starting or finishing, a question, the turn ending.
fn change_runs(runs: &mut Vec<DurableRun>, rng: &mut Lcg) {
    let active = runs.last().is_some_and(|r| r.state.is_active());
    match (active, rng.below(6)) {
        (false, _) | (true, 0) if !active || runs.is_empty() => {
            let n = runs.len() + 1;
            runs.push(DurableRun {
                id: format!("run-{n}"),
                session_id: "sess".into(),
                prompt: format!("prompt {n}"),
                state: DurableRunState::Running,
                sequence: 1,
                ..Default::default()
            });
        }
        (true, 1) => {
            let run = runs.last_mut().unwrap();
            let n = run.tools.len() + 1;
            run.tools.push(DurableToolCall {
                call_id: format!("{}-call-{n}", run.id),
                name: "bash".into(),
                input: json!({ "command": format!("ls {n}") }),
                // A tool waiting for the person shows as an approval.
                state: if rng.below(4) == 0 { "waiting" } else { "running" }.into(),
                ..Default::default()
            });
        }
        (true, 2) => {
            if let Some(tool) = runs.last_mut().unwrap().tools.last_mut() {
                tool.state = "completed".into();
                tool.output_text = "done".repeat(rng.below(80) as usize);
            }
        }
        (true, 3) => {
            let run = runs.last_mut().unwrap();
            run.state = [
                DurableRunState::Succeeded,
                DurableRunState::Stopped,
                DurableRunState::Failed,
            ][rng.below(3) as usize];
        }
        _ => {
            let run = runs.last_mut().unwrap();
            let words = rng.below(40) as usize + 1;
            run.assistant_text.push_str(&"word ".repeat(words));
        }
    }
    if let Some(run) = runs.last_mut() {
        run.sequence += 1;
    }
}

/// Differential check of the display feed: a display built whole after
/// every random change, and readers that catch up at random moments (some
/// rarely enough to fall behind what the feed keeps), must all end with
/// exactly that display.
#[test]
fn readers_of_a_display_feed_always_fold_to_the_machines_display() {
    for seed in 1..=8u64 {
        let mut rng = Lcg(seed);
        let feed = SnapshotDisplayFeed::default();
        let mut runs = Vec::new();
        let mut readers = vec![FollowedDisplay::default(); 4];
        // How often each reader catches up: every change, now and then,
        // rarely, and more rarely than the feed keeps patches.
        let pace = [1, 5, 40, KEPT_DISPLAY_PATCHES as u64 * 2];
        let steps = 280 + rng.below(240);
        for step in 0..steps {
            change_runs(&mut runs, &mut rng);
            feed.publish(&project_durable_runs(&runs, None));
            for (reader, every) in readers.iter_mut().zip(pace) {
                if step % every == 0 || rng.below(every * 3) == 0 {
                    reader.apply(feed.read(reader.revision));
                    assert_eq!(
                        reader.display,
                        feed.current(),
                        "seed {seed}, step {step}: a reader that caught up holds the display"
                    );
                }
            }
        }
        for reader in &mut readers {
            reader.apply(feed.read(reader.revision));
            assert_eq!(reader.display, feed.current(), "seed {seed}: final display");
            assert_eq!(reader.revision, feed.revision());
            assert!(matches!(feed.read(reader.revision), DisplayRead::Unchanged));
        }
        assert_eq!(
            feed.current(),
            project_durable_runs(&runs, None),
            "seed {seed}: the feed holds the last display published"
        );
    }
}

#[test]
fn a_display_feed_counts_only_real_changes_and_resets_lost_readers() {
    let feed = SnapshotDisplayFeed::default();
    let run = DurableRun {
        id: "run-1".into(),
        session_id: "sess".into(),
        prompt: "hello".into(),
        state: DurableRunState::Succeeded,
        assistant_text: "hi".into(),
        sequence: 2,
        ..Default::default()
    };
    let display = project_durable_runs(std::slice::from_ref(&run), None);
    assert!(feed.publish(&display));
    assert!(
        !feed.publish(&project_durable_runs(&[run], None)),
        "the same display again is no change"
    );
    assert_eq!(feed.revision(), 1);
    assert!(matches!(feed.read(1), DisplayRead::Unchanged));
    assert!(matches!(feed.read(0), DisplayRead::Patches { revision: 1, .. }));
    // A reader ahead of the feed (another feed's revision) starts over.
    let mut lost = FollowedDisplay {
        revision: 9,
        ..Default::default()
    };
    assert!(matches!(feed.read(lost.revision), DisplayRead::Reset { revision: 1, .. }));
    lost.apply(feed.read(lost.revision));
    assert_eq!(lost.display, display);
}

#[test]
fn provider_model_info_carries_reasoning_efforts_and_v1_defaults_compat() {
    use crate::agent::contract::dto::Model;

    let runtime_model: Model = serde_json::from_value(json!({
        "id": "gpt-5.4",
        "model": "gpt-5.4",
        "displayName": "GPT-5.4",
        "description": "Flagship reasoning model",
        "isDefault": true,
        "variants": ["low", "medium", "high"],
        "defaultVariant": "medium"
    }))
    .expect("runtime model");
    let info = ProviderModelInfo::from_runtime_model(&runtime_model);
    assert_eq!(info.id, "gpt-5.4");
    assert_eq!(info.display_name.as_deref(), Some("GPT-5.4"));
    assert!(info.is_default);
    assert_eq!(info.reasoning_efforts, vec!["low", "medium", "high"]);
    assert_eq!(info.default_reasoning_effort.as_deref(), Some("medium"));

    let provider = ProviderCapability::from_catalog_with_models(
        "codex",
        "Codex",
        Some("codex".into()),
        vec![
            info.clone(),
            ProviderModelInfo {
                id: "gpt-5.4-mini".into(),
                display_name: Some("GPT-5.4 Mini".into()),
                ..Default::default()
            },
        ],
        vec!["agent".into()],
    );
    assert_eq!(provider.models, vec!["gpt-5.4", "gpt-5.4-mini"]);
    assert_eq!(provider.model_infos.len(), 2);
    assert_eq!(
        provider.efforts_for_model("gpt-5.4"),
        vec!["low", "medium", "high"]
    );
    assert_eq!(
        provider.default_effort_for_model("gpt-5.4").as_deref(),
        Some("medium")
    );
    assert!(provider.efforts_for_model("gpt-5.4-mini").is_empty());

    let controls = provider.session_controls(Some("gpt-5.4"), Some("high"), Some("agent"));
    let effort_ctrl = controls
        .iter()
        .find(|c| c.kind == SessionControlKind::Effort)
        .expect("effort control surfaced for reasoning model");
    assert_eq!(effort_ctrl.selected.as_deref(), Some("high"));
    assert_eq!(
        effort_ctrl
            .options
            .iter()
            .map(|o| o.value.as_str())
            .collect::<Vec<_>>(),
        vec!["low", "medium", "high"]
    );

    // Legacy v1 capabilities JSON without protocolVersion / supportedOps / modelInfos
    // deserializes cleanly with protocol_version == 1 and falls back to `models`.
    let v1_json = json!({
        "machineKind": "remote_host",
        "providers": [{
            "id": "codex",
            "displayName": "Codex",
            "models": ["o3"]
        }]
    });
    let v1_caps: MachineCapabilities = serde_json::from_value(v1_json).expect("v1 caps");
    assert_eq!(v1_caps.protocol_version, CHANNEL1_PROTOCOL_VERSION_V1);
    assert!(!v1_caps.supports_protocol_v2());
    assert!(v1_caps.supports_op("poll_events"));
    assert!(!v1_caps.supports_op("subscribe_events"));
    assert!(!v1_caps.supports_op("fork_session"));
    let resolved = v1_caps.providers[0].resolved_models();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].id, "o3");
    assert!(resolved[0].reasoning_efforts.is_empty());
}

#[test]
fn a_standalone_approval_disappears_while_another_is_still_waiting() {
    let mut run = DurableRun {
        id: "turn".into(),
        session_id: "session".into(),
        state: DurableRunState::Running,
        ..Default::default()
    };
    let mut projector = IncrementalRunProjector::new(Some(run.id.clone()));
    for pending in [vec!["a", "b"], vec!["b"], vec![]] {
        // No matching activity row: providers can ask directly, and a Slack
        // approval can clear a request without a local control receipt.
        let mut source = run.clone();
        source.tools = pending
            .iter()
            .map(|id| DurableToolCall {
                call_id: (*id).into(),
                name: "Review".into(),
                state: "waiting".into(),
                ..Default::default()
            })
            .collect();
        let mut display = project_durable_runs(&[source], None);
        display.activities.clear();
        let step = projector.observe(&display);
        run.tools
            .retain(|t| !step.retired_approvals.contains(&t.call_id));
        for kind in step.events {
            let event = RunEvent {
                run_id: run.id.clone(),
                seq: run.sequence + 1,
                kind,
            };
            assert!(apply_run_event(&mut run, &event));
        }
        let visible = project_durable_runs(&[run.clone()], None);
        let ids: Vec<_> = visible
            .approvals
            .iter()
            .map(|a| a.request_id.as_str())
            .collect();
        assert_eq!(ids, pending);
        let repeated = projector.observe(&display);
        assert!(repeated.events.is_empty() && repeated.retired_approvals.is_empty());
    }
    assert_eq!(run.state, DurableRunState::Running);
}

#[test]
fn delayed_same_cursor_history_cannot_undo_a_control_receipt() {
    let sessions = RunSessions::new(None);
    let mut run = DurableRun {
        id: "turn".into(),
        session_id: "session".into(),
        state: DurableRunState::WaitingApproval,
        sequence: 7,
        tools: vec![DurableToolCall {
            call_id: "review".into(),
            state: "waiting".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    sessions.track(&run);
    let stale = run.clone();
    run.state = DurableRunState::Running;
    run.tools[0].state = "approved".into();
    sessions.track(&run);
    sessions.track(&stale);
    let sid = Some("session");
    assert!(sessions.current_projection(sid).approvals.is_empty());
    assert!(!sessions.status(sid).waiting_approval);
    run.tools[0].state = "executing".into();
    run.sequence += 1;
    sessions.track(&run);
    assert_eq!(sessions.runs("session")[0].tools, run.tools);
}

#[test]
fn stopping_and_publishing_do_not_present_an_actionable_dock() {
    for state in [
        DurableRunState::Running,
        DurableRunState::WaitingApproval,
        DurableRunState::Publishing,
        DurableRunState::Queued,
    ] {
        let question = json!({"requestId":"q", "turnId":"turn", "questions":[]});
        let run = DurableRun {
            id: "turn".into(),
            session_id: "session".into(),
            state,
            stop_requested: matches!(
                state,
                DurableRunState::Running | DurableRunState::WaitingApproval
            ),
            tools: vec![DurableToolCall {
                call_id: "old".into(),
                state: "waiting".into(),
                ..Default::default()
            }],
            questions: vec![serde_json::from_value(question).unwrap()],
            ..Default::default()
        };
        let sessions = RunSessions::new(None);
        sessions.track(&run);
        let view = sessions.current_projection(Some("session"));
        assert!(
            view.approvals.is_empty() && view.questions.is_empty(),
            "{state:?}"
        );
        let status = sessions.status(Some("session"));
        assert!(!status.waiting_approval && !status.waiting_question);
    }
}

#[test]
fn terminal_history_preserves_real_tool_results_and_never_fabricates_missing_ones() {
    for (state, expected) in [
        (DurableRunState::Running, "running"),
        (DurableRunState::Stopped, "interrupted"),
        (DurableRunState::Succeeded, "unknown"),
        (DurableRunState::Failed, "unknown"),
        (DurableRunState::Conflict, "unknown"),
        (DurableRunState::OutcomeUnknown, "unknown"),
    ] {
        let run = DurableRun {
            id: "r".into(),
            state,
            tools: ["completed", "failed", "rejected", "executing"]
                .map(|phase| DurableToolCall {
                    call_id: phase.into(),
                    state: phase.into(),
                    output_text: format!("output-{phase}"),
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        let view = project_durable_runs(&[run], None);
        assert_eq!(
            view.activities
                .iter()
                .map(|activity| activity.status.as_str())
                .collect::<Vec<_>>(),
            ["completed", "failed", "cancelled", expected],
            "{state:?}"
        );
        assert_eq!(view.activities[3].output, "output-executing");
    }
}

#[test]
fn lifecycle_queue_does_not_hide_the_turn_that_can_be_stopped() {
    let sessions = RunSessions::new(None);
    let executing = DurableRun {
        id: "run".into(),
        session_id: "s".into(),
        state: DurableRunState::Running,
        stop_requested: true,
        sequence: 5,
        ..Default::default()
    };
    let queued = DurableRun {
        id: "later".into(),
        session_id: "s".into(),
        state: DurableRunState::Queued,
        ..Default::default()
    };
    sessions.track(&executing);
    sessions.track(&queued);
    assert!(sessions.status(Some("s")).stopping);
    let display = project_durable_runs(&sessions.runs("s"), None);
    assert_eq!(display.running_turn_id.as_deref(), Some("run"));
    let mut reader = FollowedDisplay::default();
    assert!(reader.apply(sessions.read_cached_display(Some("s"), 0)));
    assert_eq!(reader.display.running_turn(), Some("run"));
    assert_eq!(reader.display.turns[1].status, "queued");
    let prompt = reader.display.messages.last().unwrap();
    assert_eq!(prompt.role, "user");
    assert_eq!(prompt.delivery_status.as_deref(), Some("queued"));

    // There can be a gap between the previous terminal and the next start.
    // Keep the queue cancellable, but do not invent a live assistant turn.
    let waiting = project_durable_runs(&[queued], None);
    assert_eq!(waiting.running_turn(), None);
    assert_eq!(waiting.turns[0].status, "queued");
    assert_eq!(waiting.messages.len(), 1);
}

#[test]
fn reply_completion_is_additive_and_a_new_delta_starts_another_message() {
    let legacy = json!({"id":"r", "sessionId":"s", "state":"running", "assistantText":"old"});
    let mut run: DurableRun = serde_json::from_value(legacy).unwrap();
    assert!(run.reply_streaming());
    assert!(
        serde_json::to_value(&run)
            .unwrap()
            .get("replyPhase")
            .is_none()
    );
    run.reply_phase = Some(ReplyPhase::Completed);
    assert_eq!(
        serde_json::to_value(&run).unwrap()["replyPhase"],
        "completed"
    );
    let display = project_durable_runs(&[run.clone()], None);
    assert_eq!(display.running_turn(), Some("r"));
    assert!(!display.messages.last().unwrap().streaming);
    assert!(apply_run_event(
        &mut run,
        &RunEvent {
            run_id: "r".into(),
            seq: 1,
            kind: RunEventKind::TextDelta {
                delta: " new".into()
            },
        }
    ));
    assert!(run.reply_streaming());
    run.state = DurableRunState::Stopped;
    assert!(!run.reply_streaming());
}

#[test]
fn a_delayed_snapshot_cannot_rewrite_the_result_or_the_request() {
    let mut run = DurableRun {
        id: "r".into(),
        session_id: "s".into(),
        request_id: "first".into(),
        sequence: 10,
        state: DurableRunState::Running,
        ..Default::default()
    };
    let reset = |snapshot: DurableRun| RunEvent {
        run_id: snapshot.id.clone(),
        seq: snapshot.sequence,
        kind: RunEventKind::Reset {
            run: Box::new(snapshot),
        },
    };
    let mut late = run.clone();
    late.sequence += 1;
    late.state = DurableRunState::Succeeded;
    late.request_id = "other".into();
    assert!(!apply_run_event(&mut run, &reset(late.clone())));
    late.request_id = "first".into();
    assert!(apply_run_event(&mut run, &reset(late.clone())));
    late.sequence += 1;
    late.state = DurableRunState::Failed;
    assert!(!apply_run_event(&mut run, &reset(late)));
    assert_eq!(run.state, DurableRunState::Succeeded);
}

#[test]
fn lifecycle_late_resets_and_history_cannot_revive_a_terminal_run() {
    let sessions = RunSessions::new(None);
    let done = DurableRun {
        id: "r".into(),
        session_id: "s".into(),
        state: DurableRunState::Stopped,
        sequence: 5,
        ..Default::default()
    };
    sessions.track(&done);
    let stale = DurableRun {
        state: DurableRunState::Running,
        sequence: 10,
        ..done.clone()
    };
    sessions.track(&stale);
    assert_eq!(sessions.runs("s"), vec![done.clone()]);
    assert!(!sessions.apply_pushed_event(
        "s",
        &RunEvent {
            run_id: "r".into(),
            seq: 10,
            kind: RunEventKind::Reset {
                run: Box::new(stale)
            }
        }
    ));
    assert_eq!(sessions.runs("s"), vec![done]);
}

#[test]
fn a_late_confirmation_clears_transient_delivery_errors() {
    let mut run = DurableRun {
        id: "r".into(),
        state: DurableRunState::Running,
        error_code: Some("outcome_unknown".into()),
        ..Default::default()
    };
    assert!(apply_run_event(
        &mut run,
        &RunEvent {
            run_id: "r".into(),
            seq: 1,
            kind: RunEventKind::StateChanged {
                state: DurableRunState::Running,
                error_code: None,
                error_message: None,
            },
        }
    ));
    assert!(run.error_code.is_none());
}

#[test]
fn unconfirmed_interrupt_replaces_the_spinner_until_a_real_terminal() {
    let sessions = RunSessions::new(None);
    let run = DurableRun {
        id: "r".into(),
        session_id: "s".into(),
        state: DurableRunState::Running,
        stop_requested: true,
        error_code: Some("interrupt_outcome_unknown".into()),
        sequence: 1,
        ..Default::default()
    };
    sessions.track(&run);
    let status = sessions.status(Some("s"));
    assert!(status.running && !status.stopping);
    assert_eq!(status.exceptional_state.as_deref(), Some("outcome_unknown"));
    assert_eq!(status.exceptional_code, run.error_code);
    let done = DurableRun {
        state: DurableRunState::Stopped,
        sequence: 2,
        error_code: None,
        ..run
    };
    sessions.track(&done);
    let status = sessions.status(Some("s"));
    assert!(!status.running && !status.stopping && status.exceptional_state.is_none());
}

/// A turn read from runs keeps the clock its machine stamped: a running turn
/// shows when it started and no duration, a finished one how long it took,
/// and a run without a stamp has no clock at all (the chat then says
/// `Working…` instead of counting from nothing).
#[test]
fn a_durable_turn_carries_the_clock_its_machine_stamped() {
    let mut run = DurableRun {
        id: "r".into(),
        session_id: "s".into(),
        state: DurableRunState::Running,
        created_at: "2026-12-13T04:31:11.000Z".into(),
        updated_at: "2026-12-13T04:31:16.250Z".into(),
        ..Default::default()
    };
    let live = project_durable_runs(&[run.clone()], None);
    assert_eq!(live.turns[0].started_at_ms, Some(1_797_136_271_000.));
    assert_eq!(live.turns[0].duration_ms, None);

    run.state = DurableRunState::Succeeded;
    let done = project_durable_runs(&[run.clone()], None);
    assert_eq!(done.turns[0].started_at_ms, Some(1_797_136_271_000.));
    assert_eq!(done.turns[0].duration_ms, Some(5_250.));

    let mut skewed = run.clone();
    skewed.updated_at = "2026-12-13T04:31:10.000Z".into();
    let skewed = project_durable_runs(&[skewed], None);
    assert_eq!(skewed.turns[0].duration_ms, None, "an end before the start is no duration");

    run.created_at.clear();
    let unstamped = project_durable_runs(&[run], None);
    assert_eq!(unstamped.turns[0].started_at_ms, None);
    assert_eq!(unstamped.turns[0].duration_ms, None);
}

/// A finished run still takes a newer record of itself that is finished
/// too (a takeover hands it to another sender), by poll or by push; it
/// never takes an older one, nor one that would make it run again.
#[test]
fn a_finished_run_takes_its_newer_finished_record_but_never_runs_again() {
    let sessions = RunSessions::new(Some("me".into()));
    let theirs = DurableRun {
        id: "r".into(),
        session_id: "s".into(),
        state: DurableRunState::Succeeded,
        sequence: 5,
        sender_id: Some("alice".into()),
        visibility: SessionVisibility::Project,
        ..Default::default()
    };
    sessions.track(&theirs);
    assert_eq!(sessions.status(Some("s")).team.owner_user_id.as_deref(), Some("alice"));

    let mine = DurableRun {
        sender_id: Some("me".into()),
        sequence: 6,
        ..theirs.clone()
    };
    sessions.track(&DurableRun {
        sequence: 5,
        ..mine.clone()
    });
    assert_eq!(sessions.runs("s"), vec![theirs.clone()], "same sequence: not newer");
    sessions.track(&mine);
    assert_eq!(sessions.runs("s"), vec![mine.clone()]);
    assert_eq!(sessions.status(Some("s")).team.owner_user_id.as_deref(), Some("me"));

    let revived = DurableRun {
        state: DurableRunState::Running,
        sequence: 9,
        ..mine.clone()
    };
    sessions.track(&revived);
    assert!(!sessions.apply_pushed_event(
        "s",
        &RunEvent {
            run_id: "r".into(),
            seq: 9,
            kind: RunEventKind::Reset {
                run: Box::new(revived)
            }
        }
    ));
    assert_eq!(sessions.runs("s"), vec![mine.clone()]);

    let pushed = DurableRun {
        sender_id: Some("bob".into()),
        sequence: 7,
        ..mine
    };
    assert!(sessions.apply_pushed_event(
        "s",
        &RunEvent {
            run_id: "r".into(),
            seq: 7,
            kind: RunEventKind::Terminal {
                run: Box::new(pushed.clone())
            }
        }
    ));
    assert_eq!(sessions.runs("s"), vec![pushed]);
}

/// One frame of a Codex-like turn `t-1`: `said` written first, a step, then
/// `answer` (each message only once it has text).
fn speaks_works_answers(
    said: &str,
    step: Option<&str>,
    answer: &str,
    done: bool,
) -> crate::agent::contract::dto::AgentProjection {
    use crate::agent::contract::display_types::AgentDisplay;
    use crate::agent::contract::dto::AgentProjection;
    let message = |id: &str, text: &str, sequence: i64, last: bool| {
        json!({
            "id": id, "turnId": "t-1", "itemId": id, "role": "assistant", "text": text,
            "streaming": !done && last,
            "terminalState": if done && last { Some("completed") } else { None },
            "sequence": sequence, "updatedSequence": sequence,
        })
    };
    let mut messages = vec![message("m-said", said, 2, answer.is_empty())];
    if !answer.is_empty() {
        messages.push(message("m-answer", answer, 4, true));
    }
    let activities: Vec<_> = step
        .map(|status| {
            json!({
                "id": "act-1", "turnId": "t-1", "itemId": "call-1", "kind": "command",
                "label": "python3 fib.py", "status": status, "detail": {"kind": "command"},
                "output": "", "sequence": 3, "updatedSequence": 3,
            })
        })
        .into_iter()
        .collect();
    let display = AgentDisplay::from_value(&json!({
        "schemaVersion": 1, "sessionState": "active", "lastSequence": 4,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false }, "missingRanges": [],
        "messages": messages, "activities": activities, "approvals": [], "questions": [],
        "turns": [{
            "id": "t-1", "status": if done { "completed" } else { "running" },
            "startedAtSequence": 1, "completedAtSequence": if done { Some(5) } else { None },
            "partIds": [],
        }],
        "parts": [], "rows": [], "connectionStatus": null,
        "runningTurnId": if done { None } else { Some("t-1") },
        "terminalState": if done { Some("completed") } else { None },
        "usage": null,
        "presentation": {
            "phase": if done { "ready" } else { "running" },
            "terminalState": if done { "completed" } else { "running" },
            "pendingPrompt": null, "submitting": false, "stopping": false,
        }
    }))
    .unwrap();
    AgentProjection::project(&display, None).unwrap()
}

/// An Agent that says what it will do, runs a step, then answers: the run
/// keeps both messages (the answer used to be dropped: only the last
/// message was followed, by a byte count from the first), and records
/// where the step stands so the chat shows it between them.
#[test]
fn a_turn_that_speaks_works_then_answers_keeps_every_message_in_order() {
    let said = "我会写一个脚本。";
    let answer = "写好了：fib.py";
    let frames = [
        speaks_works_answers("我会写", None, "", false),
        speaks_works_answers(said, Some("running"), "", false),
        speaks_works_answers(said, Some("completed"), "写好", false),
        speaks_works_answers(said, Some("completed"), answer, true),
    ];
    let mut projector = IncrementalRunProjector::new(Some("t-1".into()));
    let mut run = DurableRun {
        id: "run-1".into(),
        session_id: "s-1".into(),
        prompt: "写斐波那契".into(),
        state: DurableRunState::Running,
        ..DurableRun::default()
    };
    let mut seq = 0;
    for frame in &frames {
        for kind in projector.observe(frame).events {
            seq += 1;
            apply_run_event(
                &mut run,
                &RunEvent {
                    run_id: "run-1".into(),
                    seq,
                    kind,
                },
            );
        }
    }
    assert_eq!(run.assistant_text, format!("{said}{MESSAGE_GAP}{answer}"));
    assert_eq!(run.tools.len(), 1);
    assert_eq!(run.tools[0].text_offset, Some(said.len() as u64));

    // The chat: what it said, the step, then its answer.
    run.state = DurableRunState::Succeeded;
    let display = project_durable_runs(std::slice::from_ref(&run), None);
    let turn = &display.turns[0];
    assert_eq!(
        turn.part_ids,
        vec![
            "run-1:user".to_owned(),
            "run-1:assistant".to_owned(),
            "run-1:tool:call-1".to_owned(),
            format!("run-1:assistant@{}", said.len()),
        ]
    );
    let text_of = |id: &str| {
        display
            .messages
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.text.clone())
    };
    assert_eq!(text_of("run-1:assistant").as_deref(), Some(said));
    assert_eq!(
        text_of(&format!("run-1:assistant@{}", said.len())).as_deref(),
        Some(answer)
    );
    // Only the answer carries how the turn ended.
    let ended = |id: &str| {
        display
            .messages
            .iter()
            .find(|m| m.id == id)
            .and_then(|m| m.terminal_state.clone())
    };
    assert_eq!(ended("run-1:assistant"), None);
    assert_eq!(
        ended(&format!("run-1:assistant@{}", said.len())).as_deref(),
        Some("completed")
    );
}

/// A record without step positions (an older machine, the Cloud) keeps its
/// shape: every step, then the whole text as one reply.
#[test]
fn a_run_without_step_positions_shows_its_steps_then_its_text() {
    let run = DurableRun {
        id: "run-1".into(),
        session_id: "s-1".into(),
        prompt: "hi".into(),
        state: DurableRunState::Succeeded,
        assistant_text: "first\n\nsecond".into(),
        tools: vec![DurableToolCall {
            call_id: "call-1".into(),
            name: "bash".into(),
            state: "completed".into(),
            ..DurableToolCall::default()
        }],
        ..DurableRun::default()
    };
    let display = project_durable_runs(std::slice::from_ref(&run), None);
    assert_eq!(
        display.turns[0].part_ids,
        vec!["run-1:user", "run-1:tool:call-1", "run-1:assistant"]
    );
    assert_eq!(display.messages[1].text, "first\n\nsecond");
}

/// A step whose position is past the text read so far (its text is still on
/// the way, or cut mid-character) stands at the end of what is there.
#[test]
fn a_step_position_past_the_text_so_far_stands_at_its_end() {
    let run = DurableRun {
        id: "run-1".into(),
        session_id: "s-1".into(),
        prompt: "hi".into(),
        state: DurableRunState::Running,
        assistant_text: "写".into(),
        tools: vec![
            DurableToolCall {
                call_id: "mid".into(),
                name: "bash".into(),
                state: "completed".into(),
                text_offset: Some(1),
                ..DurableToolCall::default()
            },
            DurableToolCall {
                call_id: "later".into(),
                name: "bash".into(),
                state: "executing".into(),
                text_offset: Some(40),
                ..DurableToolCall::default()
            },
        ],
        ..DurableRun::default()
    };
    let display = project_durable_runs(std::slice::from_ref(&run), None);
    // "写" is three bytes: offset 1 falls back to 0, so "mid" comes first;
    // "later" stands after the text there is.
    assert_eq!(
        display.turns[0].part_ids,
        vec![
            "run-1:user",
            "run-1:tool:mid",
            "run-1:assistant",
            "run-1:tool:later",
            "run-1:assistant@3",
        ]
    );
}

/// A one-turn display whose turn `t-1` ended `status`, with `activities`.
fn turn_that_ended(
    status: &str,
    activities: Vec<serde_json::Value>,
) -> crate::agent::contract::dto::AgentProjection {
    use crate::agent::contract::display_types::AgentDisplay;
    use crate::agent::contract::dto::AgentProjection;
    let display = AgentDisplay::from_value(&json!({
        "schemaVersion": 1, "sessionState": "active", "lastSequence": 5,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false }, "missingRanges": [],
        "messages": [], "activities": activities, "approvals": [], "questions": [],
        "turns": [{
            "id": "t-1", "status": status, "startedAtSequence": 1,
            "completedAtSequence": 5, "partIds": [],
        }],
        "parts": [], "rows": [], "connectionStatus": null, "runningTurnId": null,
        "terminalState": status, "usage": null,
        "presentation": {
            "phase": "ready", "terminalState": status,
            "pendingPrompt": null, "submitting": false, "stopping": false,
        }
    }))
    .unwrap();
    AgentProjection::project(&display, None).unwrap()
}

/// What the engine shows for something an Agent reported in turn `turn`.
fn reported(kind: &str, turn: &str, label: &str, sequence: i64) -> serde_json::Value {
    json!({
        "id": format!("{kind}-{sequence}"), "turnId": turn, "itemId": null, "kind": kind,
        "label": label, "status": if kind == "error" { "failed" } else { "warning" },
        "detail": {}, "output": "", "sequence": sequence, "updatedSequence": sequence,
    })
}

/// A turn that fails ends with the Agent's own words for why: the last
/// error it reported in that turn, not a warning and not another turn's.
#[test]
fn a_failed_turn_ends_with_the_agents_own_words() {
    let failed = turn_that_ended(
        "failed",
        vec![
            reported("error", "t-0", "An older turn's error.", 1),
            reported("error", "t-1", "Reconnecting…", 2),
            reported("error", "t-1", "You've hit your usage limit.", 3),
            reported("warning", "t-1", "Falling back to a smaller model.", 4),
        ],
    );
    let step = IncrementalRunProjector::new(Some("t-1".into())).observe(&failed);
    assert_eq!(step.terminal, Some(DurableRunState::Failed));
    assert_eq!(
        step.terminal_reason.as_deref(),
        Some("You've hit your usage limit.")
    );

    let silent = turn_that_ended("failed", vec![reported("error", "t-1", "  ", 3)]);
    let step = IncrementalRunProjector::new(Some("t-1".into())).observe(&silent);
    assert_eq!(step.terminal, Some(DurableRunState::Failed));
    assert_eq!(step.terminal_reason, None, "no words, no reason");

    let recovered = turn_that_ended("completed", vec![reported("error", "t-1", "Retrying.", 3)]);
    let step = IncrementalRunProjector::new(Some("t-1".into())).observe(&recovered);
    assert_eq!(step.terminal, Some(DurableRunState::Succeeded));
    assert_eq!(step.terminal_reason, None, "a turn that ended well has none");
}

/// The reason a run failed travels with it to the session's status, which
/// the chat shows; a later run that ends well clears it.
#[test]
fn a_failed_runs_words_reach_the_chat_and_leave_with_the_next_good_run() {
    let mut run = DurableRun {
        id: "r".into(),
        session_id: "s".into(),
        state: DurableRunState::Running,
        ..Default::default()
    };
    assert!(apply_run_event(
        &mut run,
        &RunEvent {
            run_id: "r".into(),
            seq: 1,
            kind: RunEventKind::StateChanged {
                state: DurableRunState::Failed,
                error_code: Some("Unavailable".into()),
                error_message: Some("Codex is disconnected.".into()),
            },
        }
    ));
    assert_eq!(run.error_message.as_deref(), Some("Codex is disconnected."));
    let wire = serde_json::to_value(&run).unwrap();
    assert_eq!(wire["errorMessage"], "Codex is disconnected.");
    let quiet = serde_json::to_value(DurableRun::default()).unwrap();
    assert!(quiet.get("errorMessage").is_none(), "older peers see no new field");

    let sessions = RunSessions::new(None);
    sessions.track(&run);
    let status = sessions.status(Some("s"));
    assert_eq!(status.exceptional_state.as_deref(), Some("failed"));
    assert_eq!(status.exceptional_code.as_deref(), Some("Unavailable"));
    assert_eq!(
        status.exceptional_message.as_deref(),
        Some("Codex is disconnected.")
    );

    sessions.track(&DurableRun {
        id: "r2".into(),
        session_id: "s".into(),
        state: DurableRunState::Succeeded,
        sequence: 2,
        ..Default::default()
    });
    let status = sessions.status(Some("s"));
    assert_eq!(status.exceptional_state, None);
    assert_eq!(status.exceptional_message, None);
}

#[test]
fn automatic_hooks_and_legacy_display_notices_do_not_split_an_answer() {
    let message = "An Agent content item could not be displayed.";
    let mut run = DurableRun {
        id: "run".into(),
        state: DurableRunState::Running,
        assistant_text: "abcdef".into(),
        tools: vec![
            DurableToolCall {
                call_id: "provider-notice:turn:old".into(),
                name: message.into(),
                input: json!({"message":message,"recoverable":true}),
                is_error: true,
                state: "failed".into(),
                text_offset: Some(2),
                ..Default::default()
            },
            DurableToolCall {
                call_id: "hook:opaque".into(),
                name: "Hook · userPromptSubmit".into(),
                input: json!({"kind":"hook","metadata":{"hookEvent":"userPromptSubmit"}}),
                state: "executing".into(),
                text_offset: Some(3),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let show = |run: &DurableRun| project_durable_runs(std::slice::from_ref(run), None);
    for state in ["executing", "completed"] {
        run.tools[1].state = state.into();
        let display = show(&run);
        assert!(display.activities.is_empty());
        assert_eq!(display.messages.len(), 2);
        assert_eq!(display.messages[1].text, "abcdef");
        assert_eq!(display.messages[1].id, "run:assistant");
    }
    run.tools[1].state = "failed".into();
    run.tools[1].is_error = true;
    assert_eq!(show(&run).activities.len(), 1);
    run.tools[0].call_id = "real-call".into();
    assert_eq!(show(&run).activities.len(), 2);
    for tool in &mut run.tools {
        tool.text_offset = None;
    }
    run.tools[0].call_id = "provider-notice:turn:old".into();
    assert_eq!(show(&run).activities.len(), 1);
    run.tools[0].name = "The requested file cannot be read.".into();
    assert_eq!(show(&run).activities.len(), 2);
}

#[test]
fn native_activities_preserve_semantics_and_order_on_both_paths() {
    use crate::agent::contract::dto::{Activity, AgentProjection, Approval};
    let mut projection = AgentProjection::default();
    projection.running_turn_id = Some("t".into());
    for (index, kind) in [
        "reasoning",
        "command",
        "plan",
        "file-change",
        "error",
        "notification",
    ]
    .into_iter()
    .enumerate()
    {
        projection.activities.push(
            Activity {
                id: format!("activity-{index}"),
                item_id: Some(format!("id-{index}")),
                turn_id: Some("t".into()),
                kind: kind.into(),
                sequence: index as i64 + 1,
                detail: serde_json::from_value(if kind == "reasoning" {
                    json!({"delta":"","boundary":true,"status":"working"})
                } else {
                    json!({})
                })
                .unwrap(),
                status: if kind == "file-change" {
                    "interrupted"
                } else {
                    "running"
                }
                .into(),
                label_code: Some(format!("label-{kind}")),
                ..Default::default()
            }
            .into(),
        );
    }
    projection.approvals.push(
        Approval {
            request_id: "permission".into(),
            turn_id: "t".into(),
            kind: "command".into(),
            cwd: Some("/project".into()),
            reason: Some("check build".into()),
            sequence: 7,
            available_decisions: vec!["accept".into(), "decline".into()],
            ..Default::default()
        }
        .into(),
    );
    let mut projector = IncrementalRunProjector::new(Some("t".into()));
    let delta = projector.observe(&projection);
    let (tools, activities) = turn_activities(&projection, &|id| id == Some("t"));
    assert_eq!(delta.activities.as_ref(), Some(&activities));
    assert!(projector.observe(&projection).activities.is_none());
    let sent: Vec<_> = delta
        .events
        .iter()
        .filter_map(|event| match event {
            RunEventKind::ToolStarted { tool } | RunEventKind::ToolCompleted { tool } => {
                Some(tool.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(sent, tools);
    assert_eq!(tools.len(), 3); // two calls and one permission address
    assert_eq!(activities.len(), 4);
    let mut run = DurableRun {
        id: "run".into(),
        state: DurableRunState::WaitingApproval,
        tools,
        activities,
        ..Default::default()
    };
    run = serde_json::from_value(json!(run)).unwrap();
    let live = project_durable_runs(&[run.clone()], None);
    assert_eq!(
        live.activities
            .iter()
            .map(|a| a.kind.as_str())
            .collect::<Vec<_>>(),
        ["reasoning", "command", "plan", "file-change", "error"]
    );
    assert_eq!(
        live.activities[1].label_code.as_deref(),
        Some("label-command")
    );
    assert_eq!(live.activities[3].status, "interrupted");
    assert_eq!(live.approvals[0].cwd.as_deref(), Some("/project"));
    assert_eq!(live.approvals[0].turn_id, "run");
    run.state = DurableRunState::Succeeded;
    let history = project_durable_runs(&[run], None);
    assert!(history.approvals.is_empty());
    assert_eq!(
        history
            .activities
            .iter()
            .map(|a| a.kind.as_str())
            .collect::<Vec<_>>(),
        ["command", "plan", "file-change", "error"]
    );
    assert_eq!(history.activities[0].status, "unknown");
}

#[test]
fn an_old_reasoning_boundary_never_splits_text_or_swallows_a_real_unnamed_tool() {
    let ghost = DurableToolCall {
        call_id: "r".into(),
        state: "completed".into(),
        input: json!({"boundary":true,"delta":"","status":"working"}),
        text_offset: Some(2),
        ..Default::default()
    };
    let mut run = DurableRun {
        id: "t".into(),
        state: DurableRunState::Succeeded,
        assistant_text: "one answer".into(),
        tools: vec![ghost.clone()],
        ..Default::default()
    };
    let display = project_durable_runs(&[run.clone()], None);
    assert!(display.activities.is_empty());
    assert_eq!(display.messages.last().unwrap().text, "one answer");
    run.tools.push(DurableToolCall {
        call_id: "a".into(),
        output_text: "ok".into(),
        ..ghost
    });
    assert_eq!(project_durable_runs(&[run], None).activities.len(), 1);
}

#[test]
fn a_pending_command_has_one_actionable_owner_and_reappears_when_started() {
    use crate::agent::contract::dto::{Activity, AgentProjection, Approval};
    let mut p = AgentProjection::default();
    p.activities.push(Activity {
        id: "call".into(), kind: "command".into(), status: "running".into(),
        turn_id: Some("t".into()), ..Default::default()
    }.into());
    p.approvals.push(Approval {
        request_id: "call".into(), turn_id: "t".into(),
        kind: "command".into(), command: Some("pwd".into()), ..Default::default()
    }.into());
    let mut run = DurableRun {
        id: "t".into(), state: DurableRunState::WaitingApproval,
        tools: turn_activities(&p, &|_| true).0, ..Default::default()
    };
    let display = project_durable_runs(&[run.clone()], None);
    assert!(display.activities.is_empty());
    assert_eq!(display.approvals[0].command.as_deref(), Some("pwd"));
    run.state = DurableRunState::Running;
    run.tools[0].state = "executing".into();
    let display = project_durable_runs(&[run], None);
    assert!(display.approvals.is_empty());
    assert_eq!(display.activities[0].kind, "command");
    assert_eq!(display.activities[0].status, "running");
}

#[test]
fn computer_is_local_only_and_never_part_of_the_display_prompt() {
    use crate::agent::contract::protocol::{AgentRequest, StartTurn};
    let dir = std::env::temp_dir().join("po-turn-test");
    let computer = ComputerReference {
        directory: false,
        shell: Default::default(),
        intent: None,
        alias: "CNM".into(),
        endpoint: dir.to_string_lossy().into_owned(),
    };
    let mut turn = SubmitTurn {
        request_id: "r1".into(),
        parts: vec![
            InputPart::Text {
                text: "Compare @CNM".into(),
            },
            InputPart::Computer(computer.clone()),
        ],
        ..Default::default()
    };
    let wire = serde_json::to_value(&turn).unwrap();
    let decoded: SubmitTurn = serde_json::from_value(wire).unwrap();
    assert_eq!(decoded.prompt_text(), "Compare @CNM");
    let local = MachineCapabilities::local(vec![], true, false);
    decoded.validate_for(&local).unwrap();
    let mut shared = decoded.clone();
    shared.visibility = Some(SessionVisibility::Project);
    assert!(shared.validate_for(&local).is_err());
    assert!(
        decoded
            .validate_for(&MachineCapabilities::remote_computer(vec![]))
            .is_err()
    );
    assert!(
        decoded
            .validate_for(&MachineCapabilities::cloud_computer(vec![]))
            .is_err()
    );
    turn.parts.push(InputPart::Computer(computer.clone()));
    assert!(turn.validate_for(&local).is_err());
    let request = AgentRequest::StartTurn(StartTurn {
        root_path: std::env::temp_dir().to_string_lossy().into_owned(),
        session_id: "chat-1".into(),
        prompt: decoded.prompt_text(),
        computer: Some(ComputerReferences::One(computer.clone())),
        ..Default::default()
    })
    .to_value()
    .unwrap();
    assert_eq!(request["computer"], json!(computer));
    let mut caps = local;
    caps.supported_ops.push("chat_computers".into());
    assert!(turn.validate_for(&caps).is_err());
    let InputPart::Computer(other) = turn.parts.last_mut().unwrap() else {
        panic!()
    };
    other.alias = "Ding".into();
    other.endpoint = std::env::temp_dir()
        .join("po-turn-ding")
        .to_string_lossy()
        .into_owned();
    turn.validate_for(&caps).unwrap();
    assert_eq!(turn.provider_computers().unwrap().entries().len(), 2);
    let directory = InputPart::Computer(ComputerReference {
        directory: true,
        alias: "directory".into(),
        ..computer
    });
    let mut auto = decoded.clone();
    auto.parts[1] = directory.clone();
    assert!(auto.validate_for(&caps).is_err());
    caps.supported_ops.push("chat_directory".into());
    auto.validate_for(&caps).unwrap();
    turn.parts[1] = directory;
    assert!(turn.validate_for(&caps).is_err());
    auto.visibility = Some(SessionVisibility::Project);
    assert!(auto.validate_for(&caps).is_err());
    assert_eq!(request["prompt"], "Compare @CNM");
}

#[test]
fn a_turn_never_forwards_the_submitting_clients_lease_to_another_runtime() {
    for machine in [
        MachineKind::Local,
        MachineKind::RemoteComputer,
        MachineKind::Cloud,
    ] {
        assert!(!machine.accepts_client_lease(true));
        assert_eq!(
            machine.accepts_client_lease(false),
            machine == MachineKind::Local
        );
    }
}
