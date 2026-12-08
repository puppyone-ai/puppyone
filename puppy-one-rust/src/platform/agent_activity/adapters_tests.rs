use super::*;
use core::prelude::v1::test;
use serde_json::json;

/// Every activity test registers this same set, so parallel tests agree.
pub(in crate::platform::agent_activity) fn install_fixture_adapters() {
    use Phase::*;
    register_adapters(vec![
        ActivityAdapterSpec {
            provider_id: "codex",
            display_name: "Codex",
            phase_events: &[("pretooluse", Started), ("posttooluse", Completed)],
            session_end_events: &["sessionend"],
        },
        ActivityAdapterSpec {
            provider_id: "claude",
            display_name: "Claude Code",
            phase_events: &[
                ("pretooluse", Started),
                ("posttooluse", Completed),
                ("posttoolusefailure", Failed),
            ],
            session_end_events: &["sessionend"],
        },
        ActivityAdapterSpec {
            provider_id: "cursor",
            display_name: "Cursor Agent CLI",
            phase_events: &[
                ("pretooluse", Started),
                ("posttooluse", Completed),
                ("posttoolusefailure", Failed),
                ("beforereadfile", Started),
                ("afterfileedit", Completed),
            ],
            session_end_events: &["sessionend"],
        },
        ActivityAdapterSpec {
            provider_id: "opencode",
            display_name: "OpenCode",
            phase_events: &[
                ("tool.execute.before", Started),
                ("tool.execute.after", Completed),
                ("tool.execute.error", Failed),
            ],
            session_end_events: &[],
        },
        ActivityAdapterSpec {
            provider_id: "pi",
            display_name: "Pi Agent",
            phase_events: &[
                ("tool_call", Started),
                ("tool_result", Completed),
                ("tool_error", Failed),
            ],
            session_end_events: &[],
        },
        ActivityAdapterSpec {
            provider_id: "hermes",
            display_name: "Hermes Agent",
            phase_events: &[
                ("pre_tool_call", Started),
                ("post_tool_call", Completed),
                ("tool_call_error", Failed),
            ],
            session_end_events: &["on_session_end", "on_session_finalize"],
        },
    ]);
}

fn payload(event: &str, tool: &str, input: Value) -> Projected {
    Projected {
        event_name: event.into(),
        session_id: Some("s".into()),
        turn_id: None,
        tool_call_id: "call".into(),
        tool_name: tool.into(),
        cwd: "/repo".into(),
        input: input.as_object().unwrap().clone(),
    }
}

fn event(n: Option<Normalized>) -> SourceEvent {
    match n {
        Some(Normalized::Event(e)) => e,
        other => panic!("{other:?}"),
    }
}

#[test]
fn provider_events_become_phases() {
    install_fixture_adapters();
    let p = payload("PreToolUse", "Read", json!({ "file_path": "a.rs" }));
    let e = event(normalize("claude", &p, "t", 5));
    assert_eq!((e.phase, e.operation), (Phase::Started, Operation::Read));
    assert_eq!(e.targets[0].access, Access::Read);
    assert_eq!(
        event(normalize(
            "cursor",
            &payload("afterFileEdit", "Write", json!({})),
            "t",
            5
        ))
        .phase,
        Phase::Completed
    );
    assert_eq!(
        event(normalize(
            "pi",
            &payload("tool_error", "edit", json!({})),
            "t",
            5
        ))
        .phase,
        Phase::Failed
    );
    // Codex has no failure event; unknown events and providers are dropped.
    assert!(
        normalize(
            "codex",
            &payload("PostToolUseFailure", "x", json!({})),
            "t",
            5
        )
        .is_none()
    );
    assert!(normalize("other", &p, "t", 5).is_none());
    assert_eq!(
        normalize(
            "hermes",
            &payload("on_session_finalize", "x", json!({})),
            "t",
            5
        ),
        Some(Normalized::SessionEnded {
            source_session_id: Some("s".into())
        })
    );
    assert!(normalize("opencode", &payload("SessionEnd", "x", json!({})), "t", 5).is_none());
}

#[test]
fn each_provider_starts_its_tool_on_the_named_file() {
    install_fixture_adapters();
    for (provider, name, tool, operation) in [
        ("codex", "PreToolUse", "Read", Operation::Read),
        ("claude", "PreToolUse", "Edit", Operation::Write),
        ("cursor", "preToolUse", "read_file", Operation::Read),
        (
            "opencode",
            "tool.execute.before",
            "write_file",
            Operation::Write,
        ),
        ("pi", "tool_call", "grep", Operation::Search),
        ("hermes", "pre_tool_call", "write_file", Operation::Write),
    ] {
        let e = event(normalize(
            provider,
            &payload(name, tool, json!({ "file_path": "src/a.ts" })),
            "terminal-1",
            42,
        ));
        assert_eq!(
            (e.provider_id.as_str(), e.phase, e.operation),
            (provider, Phase::Started, operation),
            "{provider}"
        );
        assert_eq!(
            (e.terminal_session_id.as_str(), e.occurred_at),
            ("terminal-1", 42)
        );
        assert_eq!(
            e.targets
                .iter()
                .map(|t| t.path.as_str())
                .collect::<Vec<_>>(),
            ["src/a.ts"]
        );
    }
    assert_eq!(
        normalize(
            "cursor",
            &payload("sessionEnd", "unknown", json!({})),
            "terminal-1",
            42
        ),
        Some(Normalized::SessionEnded {
            source_session_id: Some("s".into())
        })
    );
}

#[test]
fn tools_classify_like_the_product() {
    install_fixture_adapters();
    for (tool, op) in [
        ("Bash", Operation::Command),
        ("Task", Operation::Subagent),
        ("delete_file", Operation::Delete),
        ("rename_path", Operation::Move),
        ("MultiEdit", Operation::Write),
        ("apply_patch", Operation::Write),
        ("Grep", Operation::Search),
        ("read_file", Operation::Read),
        ("WebFetch", Operation::Tool),
    ] {
        assert_eq!(classify(tool), op, "{tool}");
    }
    let read = event(normalize(
        "codex",
        &payload("PreToolUse", "Bash", json!({ "read_paths": ["a", "b"] })),
        "t",
        1,
    ));
    assert_eq!(read.operation, Operation::Read);
    assert_eq!(read.targets.len(), 2);
    let mv = event(normalize(
        "claude",
        &payload("PreToolUse", "move_file", json!({ "from": "a", "to": "b" })),
        "t",
        1,
    ));
    assert_eq!(
        mv.targets.iter().map(|t| t.access).collect::<Vec<_>>(),
        [Access::MoveFrom, Access::MoveTo]
    );
    let cmd = event(normalize(
        "claude",
        &payload("PreToolUse", "Bash", json!({ "path": "x" })),
        "t",
        1,
    ));
    assert!(cmd.targets.is_empty());
}
