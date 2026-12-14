use super::*;
use core::prelude::v1::test;
use serde_json::json;
#[test]
fn a_claude_tool_event_keeps_only_paths_and_identity() {
    let raw = json!({
        "hook_event_name": "PreToolUse",
        "session_id": "s-1",
        "tool_name": "Edit",
        "tool_use_id": "toolu_1",
        "cwd": "/repo",
        "transcript_path": "/secret/transcript.jsonl",
        "tool_input": { "file_path": "src/a.rs", "old_string": "secret", "new_string": "x" }
    });
    let p = project(&raw, "/elsewhere").unwrap();
    assert_eq!(p.event_name, "PreToolUse");
    assert_eq!(p.session_id.as_deref(), Some("s-1"));
    assert_eq!(p.tool_call_id, "toolu_1");
    assert_eq!(p.cwd, "/repo");
    assert_eq!(
        Value::Object(p.input.clone()),
        json!({ "file_path": "src/a.rs" })
    );
    assert_eq!(Projected::from_json(&p.to_json()), Some(p));
}
#[test]
fn patches_shell_reads_and_nested_fields_project_paths() {
    let patch = "*** Begin Patch\n*** Update File: src/a.rs\n*** Add File: b.md\n--- a/c.txt\n+++ b/c.txt\n--- /dev/null\n*** End Patch";
    let p = project(
            &json!({ "event": "PreToolUse", "tool_name": "apply_patch", "tool_input": { "command": patch } }),
            "/repo",
        )
        .unwrap();
    assert_eq!(p.cwd, "/repo");
    assert_eq!(p.input["paths"], json!(["src/a.rs", "b.md", "c.txt"]));
    // No provider id: a derived, deterministic one.
    assert!(p.tool_call_id.starts_with("derived-"));
    assert_eq!(p.tool_call_id.len(), "derived-".len() + 24);
    let shell = project(
            &json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": "cat a.txt b.txt" } }),
            "/repo",
        )
        .unwrap();
    assert_eq!(shell.input["read_paths"], json!(["a.txt", "b.txt"]));
    let nested = project_path_input(
            json!({ "edits": [{ "path": "x.rs" }, { "path": "y.rs" }], "paths": ["p", " ", "q\u{1}"], "deep": { "a": { "b": { "c": { "path": "too-deep" } } } } })
                .as_object()
                .unwrap(),
            "MultiEdit",
        );
    // The second nested `path` replaces the first, as in the product.
    assert_eq!(
        Value::Object(nested),
        json!({ "path": "y.rs", "paths": ["p"] })
    );
}
/// Patch bodies, file content and shell commands never leave the hook:
/// a patch names its files, a write keeps its path, Cursor's
/// conversation is the session, and Codex 0.147.0's own payloads
/// (`tests/fixtures/agent/activity/codex-0.147.0`) keep only file names.
#[test]
fn only_file_names_leave_the_hook() {
    let patch = project(
            &json!({
                "hook_event_name": "PreToolUse", "session_id": "session-1", "turn_id": "turn-1",
                "tool_name": "apply_patch", "tool_use_id": "call-1", "cwd": "/workspace",
                "tool_input": {
                    "command": "*** Begin Patch\n*** Update File: src/app.ts\n@@\n-SECRET\n+NEW SECRET\n*** End Patch",
                    "content": "ANOTHER_SECRET"
                }
            }),
            "/",
        )
        .unwrap();
    assert_eq!(
        Value::Object(patch.input.clone()),
        json!({ "paths": ["src/app.ts"] })
    );
    assert!(!patch.to_json().to_string().contains("SECRET"));
    assert_eq!(
        extract_patch_paths("*** Delete File: old.txt\n*** Add File: new.txt"),
        ["old.txt", "new.txt"]
    );
    let write = project(
        &json!({
            "hook_event_name": "PreToolUse", "tool_name": "Write", "tool_use_id": "call-2",
            "cwd": "/workspace",
            "tool_input": { "file_path": "/workspace/a.md", "content": "private" }
        }),
        "/",
    )
    .unwrap();
    assert_eq!(
        Value::Object(write.input),
        json!({ "file_path": "/workspace/a.md" })
    );
    let cursor = project(
        &json!({
            "hook_event_name": "preToolUse", "conversation_id": "cursor-conversation",
            "generation_id": "cursor-generation", "tool_name": "Read",
            "tool_use_id": "cursor-call", "cwd": "/workspace",
            "tool_input": { "path": "/workspace/cursor.ts", "content": "private" }
        }),
        "/",
    )
    .unwrap();
    assert_eq!(
        (
            cursor.event_name.as_str(),
            cursor.session_id.as_deref(),
            cursor.tool_call_id.as_str(),
            cursor.tool_name.as_str()
        ),
        (
            "preToolUse",
            Some("cursor-conversation"),
            "cursor-call",
            "Read"
        )
    );
    assert_eq!(
        Value::Object(cursor.input.clone()),
        json!({ "path": "/workspace/cursor.ts" })
    );
    assert!(!cursor.to_json().to_string().contains("private"));
    let codex = |tool: &str, id: &str, command: &str| {
        json!({
            "hook_event_name": "PreToolUse", "session_id": "codex-session-fixture",
            "turn_id": "codex-turn-fixture", "tool_name": tool, "tool_use_id": id,
            "cwd": "/workspace", "model": "gpt-test", "permission_mode": "default",
            "transcript_path": null, "tool_input": { "command": command }
        })
    };
    let read = project(
        &codex(
            "Bash",
            "codex-tool-fixture",
            "tail -20 notes.md && wc -l notes.md",
        ),
        "/",
    )
    .unwrap();
    assert_eq!(
        (read.event_name.as_str(), read.tool_name.as_str()),
        ("PreToolUse", "Bash")
    );
    assert_eq!(
        Value::Object(read.input.clone()),
        json!({ "read_paths": ["notes.md"] })
    );
    assert!(!read.to_json().to_string().contains("tail -20"));
    let apply = project(
        &codex(
            "apply_patch",
            "codex-patch-fixture",
            "*** Begin Patch\n*** Update File: notes.md\n@@\n-old\n+new\n*** End Patch",
        ),
        "/",
    )
    .unwrap();
    assert_eq!(
        Value::Object(apply.input.clone()),
        json!({ "paths": ["notes.md"] })
    );
    assert!(!apply.to_json().to_string().contains("+new"));
}
#[test]
fn frames_with_unsafe_input_are_rejected() {
    let ok = json!({ "eventName": "e", "sessionId": null, "turnId": null, "toolCallId": "t", "toolName": "Read", "cwd": "/", "input": { "path": "a" } });
    assert!(Projected::from_json(&ok).is_some());
    for bad in [
        json!({ "Path": "a" }),
        json!({ "path": 1 }),
        json!({ "path": "a\u{0}" }),
        json!({ "path": "" }),
    ] {
        let mut frame = ok.clone();
        frame["input"] = bad;
        assert!(Projected::from_json(&frame).is_none());
    }
    let mut missing = ok.clone();
    missing.as_object_mut().unwrap().remove("turnId");
    assert!(Projected::from_json(&missing).is_none());
    assert!(project(&json!({ "tool_name": "Read" }), "/").is_none());
}
