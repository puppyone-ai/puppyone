//! `tool-rendering.test.ts`: what each tool activity shows, through the
//! activity view model the transcript draws.
use super::agent_activity_views::{
    ActivityShell, ActivityView, EvidenceContent, EvidenceTone, ShellDetail, StepMetadata,
    StepSubject, activity_view,
};
use crate::agent::contract::dto::Part;
use core::prelude::v1::test;
use serde_json::{Value, json};

fn part(activity: Value) -> Part {
    serde_json::from_value(activity).unwrap()
}

fn shell(activity: Value) -> ActivityShell {
    crate::localization::set_current("en");
    match activity_view(&part(activity)) {
        ActivityView::Shell(shell) => *shell,
        other => panic!("a step line: {other:?}"),
    }
}

fn evidence(shell: &ActivityShell) -> Vec<(Option<&'static str>, Option<EvidenceTone>, String)> {
    let ShellDetail::Evidence(nodes) = &shell.detail else {
        panic!("evidence")
    };
    nodes
        .iter()
        .map(|node| {
            let text = match &node.content {
                EvidenceContent::Text(text) | EvidenceContent::FilePath(text) => text.clone(),
                EvidenceContent::Empty(text) => text.clone(),
                EvidenceContent::SearchResults(lines, _) => lines.lines.join("\n"),
            };
            (node.marker, node.tone, text)
        })
        .collect()
}

/// What an expanded step shows: its evidence text, or a mini-terminal's
/// output (shell commands draw as a terminal, not evidence).
fn shown_text(shell: &ActivityShell) -> String {
    match &shell.detail {
        ShellDetail::Command(cmd) => cmd.output.clone(),
        _ => evidence(shell)
            .into_iter()
            .map(|node| node.2)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// `renders Bash activity as one step line with a borderless mini-terminal
/// detail`; `bash` always stays `Ran` without reclassifying shell contents.
#[test]
fn a_command_is_one_step_line_with_its_command_and_output() {
    let ran = shell(
        json!({"id": "command-1", "turnId": "turn-1", "itemId": "tool-1", "kind": "command",
        "label": "Run tests", "status": "completed", "output": "25 files passed", "sequence": 1,
        "detail": {"tool": "bash", "input": {"command": "npm test"}, "metadata": {"exitCode": 0, "duration": 842}}}),
    );
    assert_eq!(ran.title, "Ran");
    // A provider title that is not the command itself says what it is for.
    assert_eq!(ran.subject, Some(StepSubject::text("Run tests")));
    assert!(!ran.default_expanded);
    let ShellDetail::Command(cmd) = &ran.detail else {
        panic!("command terminal detail");
    };
    assert_eq!(cmd.command, "npm test");
    assert!(cmd.output.contains("25 files passed"));
    assert_eq!(cmd.exit_code, Some(0));
    assert!(
        ran.metadata.is_none(),
        "no first-screen pass/fail badges on command rows"
    );
    let searched = shell(
        json!({"id": "command-search", "turnId": "turn-1", "itemId": "tool-search", "kind": "command",
        "label": "Search repository", "status": "completed", "output": "src/App.tsx:12:liangyu", "sequence": 1,
        "detail": {"tool": "bash", "command": "/bin/zsh -lc \"rg -n -i liangyu src\"", "exitCode": 0}}),
    );
    assert_eq!(searched.title, "Ran");
    assert_eq!(searched.subject, Some(StepSubject::text("Search repository")));
    let ShellDetail::Command(search_cmd) = &searched.detail else {
        panic!("command terminal detail");
    };
    assert!(search_cmd.command.contains("rg -n -i liangyu src"));
}

fn tool(detail: Value, overrides: Value) -> Value {
    let mut tool = json!({"id": "tool", "turnId": "turn", "itemId": "tool", "kind": "tool",
        "label": "Tool", "status": "completed", "output": "result", "sequence": 1, "detail": detail});
    for (key, value) in overrides.as_object().unwrap() {
        tool[key] = value.clone();
    }
    tool
}

fn command_line(shell: &ActivityShell) -> String {
    match &shell.detail {
        ShellDetail::Command(cmd) => cmd.command.clone(),
        other => panic!("a command: {other:?}"),
    }
}

/// `tool-descriptions.test.tsx`: steps are titled with the purpose and
/// targets the Agent recorded, never just the tool's name; arguments sent
/// as JSON text are read, not guessed.
#[test]
fn tool_actions_explain_their_purpose_and_targets() {
    // A supplied command purpose is the row; the exact command is the detail.
    let command = "/bin/zsh -lc 'node scripts/check-layout.mjs'";
    let described = shell(tool(
        json!({"tool": "bash", "input": {"command": command, "description": "Check editor layout"}}),
        json!({"kind": "command"}),
    ));
    assert_eq!(described.subject, Some(StepSubject::text("Check editor layout")));
    assert_eq!(command_line(&described), "node scripts/check-layout.mjs");

    // An explicitly named exec_command with JSON arguments is a command.
    let input = json!({"cmd": "npm run check:boundaries", "title": "Validate architecture boundaries"})
        .to_string();
    let exec = part(tool(json!({"tool": "exec_command", "input": input}), json!({})));
    let ActivityView::Shell(exec_shell) = activity_view(&exec) else {
        panic!("a step line")
    };
    assert_eq!(exec_shell.title, "Ran");
    assert_eq!(
        exec_shell.subject,
        Some(StepSubject::text("Validate architecture boundaries"))
    );
    assert_eq!(command_line(&exec_shell), "npm run check:boundaries");
    assert_eq!(exec.detail.text("input"), Some(input.as_str()), "the event is untouched");

    // Without a purpose, the command itself.
    let plain = shell(tool(
        json!({"tool": "bash", "input": {"cmd": "python scripts/report.py"}}),
        json!({"kind": "command"}),
    ));
    assert_eq!(plain.subject, Some(StepSubject::text("python scripts/report.py")));
    for name in ["exec_command", "functions.exec_command"] {
        let repeated = shell(tool(
            json!({"tool": name, "input": {"cmd": "python scripts/report.py"}}),
            json!({"label": name}),
        ));
        assert_eq!(
            repeated.subject,
            Some(StepSubject::text("python scripts/report.py")),
            "{name}'s repeated name is not its purpose"
        );
    }
    // Raw shell syntax stays a literal command; encoded arguments do not.
    for command in ["{ echo hello; }", "[ -f report.md ]"] {
        let raw = shell(tool(
            json!({"tool": "bash", "input": command}),
            json!({"kind": "command"}),
        ));
        assert_eq!(command_line(&raw), command);
    }
    let encoded = shell(tool(
        json!({"tool": "exec_command", "input": json!({"description": "Inspect project"}).to_string()}),
        json!({}),
    ));
    assert_eq!(command_line(&encoded), "");
    assert_eq!(encoded.subject, Some(StepSubject::text("Inspect project")));

    // File arguments sent as JSON text, without repeating the provider's verb.
    let read = shell(tool(
        json!({"tool": "read", "input": json!({"file_path": "plan/check.md"}).to_string()}),
        json!({"label": "Read check.md"}),
    ));
    assert_eq!(read.subject, Some(StepSubject::path("plan/check.md")));
    let grep = shell(tool(
        json!({"tool": "grep", "input": json!({"pattern": "TODO", "path": "src"}).to_string()}),
        json!({"label": "Grep"}),
    ));
    assert_eq!(grep.subject, Some(StepSubject::text("“TODO” in src")));
    let labelled = shell(tool(json!({"tool": "read"}), json!({"label": "Read SKILL.md"})));
    assert_eq!(labelled.subject, Some(StepSubject::text("SKILL.md")));

    // A generic tool keeps its actual identity next to its purpose.
    let generic = shell(tool(
        json!({"tool": "tool", "input": {"value": json!({"description": "Find recent project decisions", "query": "project"}).to_string()}}),
        json!({"label": "persome: context"}),
    ));
    assert_eq!(generic.title, "Called tool");
    assert_eq!(
        generic.subject,
        Some(StepSubject::described(
            "Find recent project decisions",
            Some("persome: context")
        ))
    );
    let same_named = [
        shell(tool(
            json!({"tool": "context", "input": {"description": "Find decisions"}}),
            json!({"label": "persome.context"}),
        )),
        shell(tool(json!({"tool": "context", "input": {}}), json!({"label": "workspace.context"}))),
    ];
    assert_eq!(
        same_named[0].subject,
        Some(StepSubject::described("Find decisions", Some("persome.context")))
    );
    assert_eq!(same_named[1].subject, Some(StepSubject::text("workspace.context")));

    // An unknown tool is not a command because it has a `cmd` argument.
    let lookup = shell(tool(
        json!({"tool": "custom_lookup", "input": {"cmd": "find records"}}),
        json!({"label": "Custom lookup"}),
    ));
    assert!(matches!(lookup.detail, ShellDetail::Evidence(_)));
    assert_eq!(lookup.title, "Called tool");

    // No purpose is invented from arguments it cannot read.
    let nested = json!({"value": json!({"value": json!({"description": "hidden"}).to_string()}).to_string()});
    let oversized = json!({"description": "x".repeat(65 * 1024)}).to_string();
    for input in [
        Value::Null,
        json!("{\"description\":"),
        json!("[]"),
        json!(oversized),
        nested,
    ] {
        let unknown = shell(tool(json!({"tool": "tool", "input": input}), json!({})));
        assert_eq!(
            unknown.subject,
            Some(StepSubject::text("Details not provided")),
            "{input}"
        );
    }
}

/// `renders native Grep as a dedicated bounded result disclosure`; `mounts
/// at most eighty searchable result elements`.
#[test]
fn a_search_names_its_pattern_place_and_results() {
    let grep = shell(
        json!({"id": "grep-1", "turnId": "turn-1", "itemId": "tool-grep", "kind": "tool",
        "label": "Find liangyu", "status": "completed", "output": "src/a.ts:3:liangyu\nsrc/b.ts:8:LIANGYU", "sequence": 1,
        "detail": {"tool": "grep", "input": {"pattern": "liangyu", "path": "src"}}}),
    );
    assert_eq!(grep.title, "Searched");
    assert_eq!(grep.subject, Some(StepSubject::text("“liangyu” in src")));
    assert_eq!(grep.metadata, Some(StepMetadata::Facts("2 results".into())));
    let ShellDetail::Evidence(nodes) = &grep.detail else {
        panic!("evidence")
    };
    let EvidenceContent::SearchResults(lines, _) = &nodes[0].content else {
        panic!("results")
    };
    assert_eq!(lines.lines.len(), 2);
    assert_eq!(
        super::agent_activity_views::result_path(&lines.lines[0]).as_deref(),
        Some("src/a.ts")
    );
    let output: Vec<String> = (0..1_000)
        .map(|index| format!("src/file-{index}.ts:{}:match", index + 1))
        .collect();
    let large = shell(
        json!({"id": "grep-large", "turnId": "turn-large", "itemId": "grep-large", "kind": "tool",
        "label": "Large search", "status": "completed", "output": output.join("\n"), "sequence": 1,
        "detail": {"tool": "grep", "input": {"pattern": "match"}}}),
    );
    let ShellDetail::Evidence(nodes) = &large.detail else {
        panic!("evidence")
    };
    let EvidenceContent::SearchResults(lines, _) = &nodes[0].content else {
        panic!("results")
    };
    assert_eq!(lines.lines.len(), 80);
    assert_eq!(lines.total_lines, 1_000);
}

/// `renders Write/Edit activity through shared evidence without row action
/// clutter`; `preserves added / removed blank line and separate
/// replacements without inventing an absent side`; `keeps a failed edit's
/// output visible without inventing zero line counts`; `does not render a
/// generic File Change row without a real change`.
#[test]
fn an_edit_shows_its_file_its_line_counts_and_only_the_sides_it_has() {
    let edit = shell(
        json!({"id": "edit-1", "turnId": "turn-1", "itemId": "tool-2", "kind": "file-change",
        "label": "Updated app.ts", "status": "completed", "output": "", "sequence": 1,
        "detail": {"tool": "edit", "path": "src/app.ts", "changes": [{"path": "src/app.ts", "additions": 2, "deletions": 1,
            "blocks": [{"removed": "old", "added": "new\nextra"}], "diff": "@@ -1,2 +1,3 @@\n-old\n+new\n+extra\n context"}]}}),
    );
    assert_eq!(edit.title, "Edited");
    assert_eq!(
        edit.metadata,
        Some(StepMetadata::DiffStats {
            additions: "+2".into(),
            deletions: "−1".into()
        })
    );
    let nodes = evidence(&edit);
    assert!(
        nodes.iter().any(|n| n.2.contains("src/app.ts")),
        "the file path"
    );
    assert!(nodes.contains(&(Some("−"), Some(EvidenceTone::Deletion), "old".into())));
    assert!(nodes.contains(&(Some("+"), Some(EvidenceTone::Addition), "new\nextra".into())));
    assert!(
        nodes.iter().all(|n| !n.2.contains("@@")),
        "no raw hunk header"
    );
    for (blocks, expected) in [
        (json!([{"added": ""}]), vec![(EvidenceTone::Addition, "")]),
        (json!([{"removed": ""}]), vec![(EvidenceTone::Deletion, "")]),
        (
            json!([{"removed": "first", "added": "next"}, {"removed": "second", "added": "last"}]),
            vec![
                (EvidenceTone::Deletion, "first"),
                (EvidenceTone::Addition, "next"),
                (EvidenceTone::Deletion, "second"),
                (EvidenceTone::Addition, "last"),
            ],
        ),
    ] {
        let edit = shell(
            json!({"id": "edit-blocks", "turnId": "turn", "itemId": "edit", "kind": "file-change",
            "label": "Edit", "status": "completed", "output": "", "sequence": 1,
            "detail": {"tool": "edit", "changes": [{"path": "src/file.ts", "blocks": blocks, "diff": "raw fallback"}]}}),
        );
        let toned: Vec<_> = evidence(&edit)
            .into_iter()
            .filter_map(|(_, tone, text)| tone.map(|tone| (tone, text)))
            .collect();
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(tone, text)| (tone, text.to_owned()))
            .collect();
        assert_eq!(toned, expected);
        assert!(
            evidence(&edit)
                .iter()
                .all(|n| !n.2.contains("raw fallback"))
        );
    }
    let failed = shell(
        json!({"id": "failed-edit", "turnId": "turn", "itemId": "edit", "kind": "file-change",
        "label": "Edit", "status": "failed", "output": "Permission denied", "sequence": 1,
        "detail": {"tool": "edit", "changes": [{"path": "src/file.ts", "diff": "-old\n+new",
            "blocks": [{"removed": "old", "added": "new"}], "basis": "request"}]}}),
    );
    let nodes = evidence(&failed);
    assert!(nodes.iter().any(|n| n.2.contains("Permission denied")));
    assert!(nodes.contains(&(Some("−"), Some(EvidenceTone::Deletion), "old".into())));
    assert!(failed.metadata.is_none(), "no invented line counts");
    let empty = part(
        json!({"id": "empty-change", "turnId": "turn-1", "itemId": "session-diff", "kind": "file-change",
        "label": "File changes", "status": "completed", "output": "", "sequence": 1, "detail": {"changes": []}}),
    );
    assert_eq!(activity_view(&empty), ActivityView::Hidden);
}

/// `keeps Read activity compact and reveals output without a redundant row
/// action`; `mounts a bounded tool preview instead of the complete provider
/// output`.
#[test]
fn a_read_reveals_its_output_and_large_output_is_a_bounded_preview() {
    let read = shell(
        json!({"id": "read-1", "turnId": "turn-1", "itemId": "tool-read", "kind": "tool",
        "label": "Read composer", "status": "completed", "output": "export function AgentComposer() {}", "sequence": 1,
        "detail": {"tool": "read", "input": {"path": "src/features/desktop-agent/ui/AgentComposer.tsx"}}}),
    );
    assert_eq!(read.title, "Read");
    assert!(
        evidence(&read)
            .iter()
            .any(|n| n.2.contains("export function AgentComposer"))
    );
    let output: Vec<String> = (0..10_000).map(|index| format!("line-{index}")).collect();
    let large = shell(
        json!({"id": "command-large", "turnId": "turn-large", "itemId": "tool-large", "kind": "command",
        "label": "Large output", "status": "completed", "output": output.join("\n"), "sequence": 1,
        "detail": {"tool": "bash", "command": "generate-output"}}),
    );
    // A shell command draws as a mini-terminal: the output it keeps is
    // bounded to 64 KiB, and the card shows only its first lines until
    // "Show all N lines".
    let ShellDetail::Command(cmd) = &large.detail else {
        panic!("a mini-terminal: {:?}", large.detail)
    };
    assert_eq!(cmd.output.len(), 64 * 1024);
    assert!(
        crate::features::chat_session::ui::elements::detail_line_count(&cmd.output)
            > crate::features::chat_session::ui::elements::MAX_COLLAPSED_DETAIL_LINES
    );
    // Evidence that is not a terminal shows a preview of its head and tail
    // with the rest omitted.
    use crate::features::chat_session::domain::tool_evidence::{
        AGENT_TOOL_EVIDENCE_LIMITS, create_agent_tool_evidence_preview,
    };
    let preview = create_agent_tool_evidence_preview(&cmd.output, AGENT_TOOL_EVIDENCE_LIMITS);
    assert!(preview.truncated && preview.omitted_lines > 0);
    assert!(
        crate::text::len16(&preview.head) + crate::text::len16(&preview.tail)
            <= AGENT_TOOL_EVIDENCE_LIMITS.max_chars
    );
}

// `desktop-agent.tool-group.test.tsx`: tool step lists.

fn tool_part(
    id: &str,
    turn: &str,
    kind: &str,
    sequence: i64,
    tool: &str,
    subject: &str,
    output: &str,
) -> Value {
    let detail = if kind == "command" {
        json!({"tool": tool, "command": subject})
    } else if tool == "grep" {
        json!({"tool": tool, "input": {"pattern": "match", "path": subject}})
    } else {
        json!({"tool": tool, "input": {"path": subject}})
    };
    json!({"id": id, "turnId": turn, "itemId": id, "kind": kind, "label": tool, "status": "completed",
        "detail": detail, "output": output, "sequence": sequence})
}

/// A projection of `parts`, each its own row (`estimatedHeight` 72 for an
/// answer, else 34).
fn projection_of(parts: Vec<Value>) -> crate::agent::contract::dto::AgentProjection {
    use crate::agent::contract::display_state::create_empty_agent_display;
    use std::sync::Arc;
    let mut display = create_empty_agent_display();
    display.rows = parts
        .iter()
        .map(|p| {
            Arc::new(json!({"id": format!("row:{}", p["id"].as_str().unwrap()), "partId": p["id"], "turnId": p["turnId"],
                "kind": p["kind"], "sequence": p["sequence"], "updatedSequence": p.get("updatedSequence").cloned().unwrap_or(p["sequence"].clone()),
                "estimatedHeight": if p["kind"] == "assistant" { 72 } else { 34 }}))
        })
        .collect();
    let last = parts
        .iter()
        .filter_map(|p| p["sequence"].as_i64())
        .max()
        .unwrap_or(0);
    display.parts = parts.into_iter().map(Arc::new).collect();
    display.set("lastSequence", last);
    crate::agent::contract::dto::AgentProjection::project(&display, None).unwrap()
}

fn grouped(
    parts: Vec<Value>,
) -> Vec<super::super::tool_group_presentation::AgentTranscriptRow> {
    use super::super::tool_group_presentation::group_agent_tool_rows;
    use super::super::transcript::transcript_rows::build_agent_timeline;
    let timeline = build_agent_timeline(&projection_of(parts), 34., None);
    group_agent_tool_rows(&timeline.rows, &timeline.parts, 34.)
}

fn fixture() -> Vec<Value> {
    vec![
        tool_part(
            "tool:bash",
            "turn:one",
            "command",
            1,
            "bash",
            "npm test",
            "passed",
        ),
        tool_part(
            "tool:read",
            "turn:one",
            "tool",
            2,
            "read",
            "package.json",
            "contents",
        ),
        json!({"id": "assistant:one", "turnId": "turn:one", "itemId": "assistant:one", "kind": "assistant",
            "text": "Checked the project.", "streaming": false, "terminalState": "completed", "sequence": 3}),
        tool_part(
            "tool:grep",
            "turn:one",
            "tool",
            4,
            "grep",
            "AgentTranscript",
            "match",
        ),
    ]
}

/// `uses distinct provider-neutral glyphs and animates only active work`.
#[test]
fn tools_get_neutral_glyphs_and_only_active_work_moves() {
    use super::agent_activity_views::{
        AgentToolGlyphKind as Glyph, agent_tool_glyph_active, agent_tool_glyph_kind,
    };
    assert_eq!(agent_tool_glyph_kind("grep"), Glyph::Search);
    assert_eq!(agent_tool_glyph_kind("read_file"), Glyph::Read);
    assert_eq!(agent_tool_glyph_kind("apply_patch"), Glyph::Edit);
    assert_eq!(agent_tool_glyph_kind("write_file"), Glyph::Write);
    assert!(agent_tool_glyph_active("running") && agent_tool_glyph_active("in-progress"));
    assert!(!agent_tool_glyph_active("completed") && !agent_tool_glyph_active("failed"));
}

/// `groups only adjacent tools from the same turn without changing their
/// order`; `estimates one application control row per visible step line`;
/// `bounds each visual group so a very long native tool run stays
/// virtualizable`.
#[test]
fn adjacent_tools_of_a_turn_group_in_order_within_a_bound() {
    use super::super::tool_group_presentation::AGENT_TOOL_GROUP_LIMIT;
    let rows = grouped(fixture());
    assert_eq!(rows.len(), 3);
    assert!(rows[0].tool_group);
    assert_eq!(rows[0].part_ids, ["tool:bash", "tool:read"]);
    assert_eq!(rows[1].part_ids, ["assistant:one"]);
    assert_eq!(rows[2].part_ids, ["tool:grep"]);
    // The settled bash + read run folds into one `2 steps done` line.
    assert_eq!(rows[0].row.estimated_height, 34.);
    assert_eq!(rows[2].row.estimated_height, 34.);
    let many: Vec<Value> = (0..AGENT_TOOL_GROUP_LIMIT * 2 + 3)
        .map(|i| {
            tool_part(
                &format!("tool:{i}"),
                "turn:many",
                "tool",
                i as i64 + 1,
                "read",
                &format!("file-{i}.ts"),
                "contents",
            )
        })
        .collect();
    let ids: Vec<String> = many
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect();
    let rows = grouped(many);
    assert_eq!(
        rows.iter().map(|r| r.part_ids.len()).collect::<Vec<_>>(),
        [AGENT_TOOL_GROUP_LIMIT, AGENT_TOOL_GROUP_LIMIT, 3]
    );
    assert_eq!(
        rows.iter()
            .flat_map(|r| r.part_ids.clone())
            .collect::<Vec<_>>(),
        ids
    );
}

fn steps(parts: Vec<Value>) -> Vec<std::sync::Arc<Part>> {
    parts
        .into_iter()
        .map(|p| std::sync::Arc::new(part(p)))
        .collect()
}

fn with_status(part: &std::sync::Arc<Part>, status: &str) -> std::sync::Arc<Part> {
    let mut part = (**part).clone();
    part.status = status.into();
    std::sync::Arc::new(part)
}

/// `folds every settled run into one line`; `keeps exploration as one
/// Explored line only when the whole run explored`.
#[test]
fn settled_runs_fold_into_one_line() {
    use super::agent_tool_steps::{AgentToolStepSegment as Segment, agent_tool_step_segments};
    use super::folding_policy::{FoldingPolicy, StepGroupKind};
    assert_eq!(FoldingPolicy::DEFAULT.explore_fold_min, 4);
    assert_eq!(FoldingPolicy::DEFAULT.settled_fold_min, 2);
    let explored = steps(vec![
        tool_part("tool:read-a", "turn:fold", "tool", 1, "read", "src/a.ts", "a"),
        tool_part("tool:read-a-again", "turn:fold", "tool", 2, "read", "src/a.ts", "a"),
        tool_part("tool:read-b", "turn:fold", "tool", 3, "read", "src/b.ts", "b"),
        tool_part("tool:grep", "turn:fold", "tool", 4, "grep", "src", "src/a.ts:1:match"),
    ]);
    let segments = agent_tool_step_segments(&explored);
    let [Segment::Group {
        id,
        kind:
            StepGroupKind::Explored {
                folders,
                files,
                searches,
            },
        parts,
    }] = segments.as_slice()
    else {
        panic!("one Explored line: {segments:?}")
    };
    assert_eq!(id, "tools:tool:read-a");
    assert_eq!((*folders, *files, *searches), (0, 2, 1));
    assert_eq!(parts, &explored);

    // An edit after exploration: the whole settled run is one count.
    let mut mixed = explored.clone();
    mixed.extend(steps(vec![tool_part(
        "tool:edit", "turn:fold", "tool", 6, "edit", "src/a.ts", "",
    )]));
    assert!(matches!(
        agent_tool_step_segments(&mixed).as_slice(),
        [Segment::Group { kind: StepGroupKind::Settled { steps: 5 }, .. }]
    ));
    // Fewer than four exploration steps read as a count, not as Explored.
    assert!(matches!(
        agent_tool_step_segments(&explored[..3]).as_slice(),
        [Segment::Group { kind: StepGroupKind::Settled { steps: 3 }, .. }]
    ));

    let commands = steps(vec![
        tool_part("cmd:1", "turn:cmd", "command", 1, "bash", "npm test", "ok"),
        tool_part("cmd:2", "turn:cmd", "command", 2, "bash", "cargo check", "ok"),
    ]);
    assert!(matches!(
        agent_tool_step_segments(&commands).as_slice(),
        [Segment::Group { kind: StepGroupKind::Settled { steps: 2 }, .. }]
    ));
    assert!(
        matches!(
            agent_tool_step_segments(&commands[..1]).as_slice(),
            [Segment::Step { .. }]
        ),
        "a single named step stays its own line"
    );
    let unnamed = steps(vec![json!({"id": "tool:unnamed", "turnId": "turn", "itemId": "tool:unnamed",
        "kind": "tool", "label": "Tool", "status": "completed", "detail": {}, "output": "", "sequence": 1})]);
    assert!(
        matches!(
            agent_tool_step_segments(&unnamed).as_slice(),
            [Segment::Group { kind: StepGroupKind::Settled { steps: 1 }, .. }]
        ),
        "a lone tool the provider never named folds"
    );
}

/// `keeps failures and user waits on their own line between folds`.
#[test]
fn failures_and_user_waits_keep_their_own_line() {
    use super::agent_tool_steps::{AgentToolStepSegment as Segment, agent_tool_step_segments};
    use super::folding_policy::StepGroupKind;
    let run = steps(vec![
        tool_part("cmd:1", "turn:cmd", "command", 1, "bash", "npm test", "ok"),
        tool_part("cmd:2", "turn:cmd", "command", 2, "bash", "cargo check", "ok"),
        tool_part("cmd:3", "turn:cmd", "command", 3, "bash", "git status", "clean"),
        tool_part("cmd:4", "turn:cmd", "command", 4, "bash", "git diff", "clean"),
        tool_part("cmd:5", "turn:cmd", "command", 5, "bash", "ls", "clean"),
    ]);
    for status in ["failed", "warning", "blocked", "waiting-for-user"] {
        let parts = vec![
            run[0].clone(),
            run[1].clone(),
            with_status(&run[2], status),
            run[3].clone(),
            run[4].clone(),
        ];
        let segments = agent_tool_step_segments(&parts);
        assert!(
            matches!(
                segments.as_slice(),
                [
                    Segment::Group { kind: StepGroupKind::Settled { steps: 2 }, .. },
                    Segment::Step { id, .. },
                    Segment::Group { kind: StepGroupKind::Settled { steps: 2 }, .. },
                ] if id == "cmd:3"
            ),
            "{status}: {segments:?}"
        );
    }
}

/// `unifies tool progress into a single quiet summary`: a run with
/// unfinished work is one `N steps · {verb} {target}` line, whatever mix
/// of settled and unfinished steps it holds.
#[test]
fn a_run_with_unfinished_work_is_one_quiet_summary() {
    use super::agent_activity_views::{AgentToolGlyphKind, StepIcon, working_summary};
    use super::agent_tool_steps::{
        AgentToolStepSegment as Segment, agent_tool_step_segments, is_active_tool_status,
    };
    use super::folding_policy::StepGroupKind;
    crate::localization::set_current("en");
    for status in ["queued", "running", "pending", "in-progress", "waiting-for-user"] {
        assert!(is_active_tool_status(status), "{status}");
    }
    assert!(!is_active_tool_status("completed") && !is_active_tool_status("failed"));
    let run = steps(vec![
        tool_part("tool:read", "turn:work", "tool", 1, "read", "src/a.ts", "a"),
        tool_part("cmd:test", "turn:work", "command", 2, "bash", "npm test", ""),
        tool_part("tool:read-b", "turn:work", "tool", 3, "read", "src/b.ts", "b"),
    ]);
    let parts = vec![run[0].clone(), with_status(&run[1], "running"), run[2].clone()];
    let segments = agent_tool_step_segments(&parts);
    let [Segment::Group {
        id,
        kind: StepGroupKind::Working { steps: 3 },
        parts: folded,
    }] = segments.as_slice()
    else {
        panic!("one working line: {segments:?}")
    };
    assert_eq!(id, "tools:tool:read", "the run keeps its id once it settles");
    let summary = working_summary(folded);
    assert_eq!(summary.count, "3 steps");
    let (verb, subject) = summary.live.expect("the latest unfinished step");
    assert_eq!(verb, "Running");
    assert!(subject.is_some());
    assert_eq!(
        summary.icon,
        StepIcon::Glyph {
            kind: AgentToolGlyphKind::Command,
            active: true
        }
    );

    // A single queued read is already a working run.
    let queued = vec![with_status(&run[0], "queued")];
    let segments = agent_tool_step_segments(&queued);
    let [Segment::Group {
        kind: StepGroupKind::Working { steps: 1 },
        parts: folded,
        ..
    }] = segments.as_slice()
    else {
        panic!("one working line: {segments:?}")
    };
    let summary = working_summary(folded);
    assert_eq!(summary.count, "1 step");
    let (verb, subject) = summary.live.unwrap();
    assert_eq!(verb, "Reading");
    assert_eq!(subject, Some(StepSubject::path("src/a.ts")));

    // A generic tool names no verb worth repeating: the count stands alone.
    let generic = steps(vec![json!({"id": "tool:mcp", "turnId": "turn", "itemId": "tool:mcp",
        "kind": "tool", "label": "lookup", "status": "running", "detail": {"tool": "lookup"},
        "output": "", "sequence": 1})]);
    assert_eq!(working_summary(&generic).live, None);
}

/// `removes resolved approval rows and rejoins the surrounding tool flow`;
/// `keeps permission / question state available without duplicate
/// transcript rows`.
#[test]
fn interactions_leave_no_rows_and_tools_around_them_rejoin() {
    use super::super::transcript::transcript_rows::build_agent_timeline;
    let rows = grouped(vec![
        tool_part(
            "tool:grep-before",
            "turn:approval",
            "tool",
            1,
            "grep",
            "before",
            "match",
        ),
        json!({"id": "permission:search", "turnId": "turn:approval", "itemId": "tool:grep-before", "kind": "permission",
            "requestId": "search", "state": "resolved", "sequence": 2, "updatedSequence": 3}),
        tool_part(
            "tool:grep-after",
            "turn:approval",
            "tool",
            4,
            "grep",
            "after",
            "match",
        ),
    ]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].part_ids, ["tool:grep-before", "tool:grep-after"]);
    for kind in ["permission", "question"] {
        for state in ["pending", "resolved", "unavailable"] {
            let projection = projection_of(vec![
                json!({"id": "interaction", "turnId": "turn:approval", "itemId": "tool:grep",
                "kind": kind, "requestId": "pending", "state": state, "sequence": 1}),
            ]);
            let timeline = build_agent_timeline(&projection, 34., None);
            assert!(timeline.rows.is_empty(), "{kind} {state}");
            assert_eq!(timeline.parts["interaction"].kind, kind);
        }
    }
}

// `provider-activity-routing.test.tsx`, `reasoning.test.ts` and
// `pi-tool-history.test.tsx`: what provider activity becomes.

fn projected(runtime: &str, events: Vec<Value>) -> crate::agent::contract::dto::AgentProjection {
    use crate::agent::domain::agent_session_actor::{ActorOptions, EventInput, SessionActor};
    let actor = SessionActor::new(ActorOptions::default()).unwrap();
    for event in events {
        actor
            .append_event(EventInput {
                session_id: "session".into(),
                runtime_id: runtime.into(),
                provider_session_id: Some("native".into()),
                event,
            })
            .unwrap();
    }
    crate::agent::contract::dto::AgentProjection::project(&actor.snapshot().display, None).unwrap()
}

fn event(kind: &str, item: &str, payload: Value) -> Value {
    json!({"type": kind, "turnId": "turn", "itemId": item, "payload": payload})
}

/// `renders a chat with a quiet notification without tools, text splits or
/// transcript geometry`; `shows warning / error notice text without
/// misrepresenting it as a tool`; `keeps a real unknown tool visible and
/// expandable beside a notification`; `rejects a non-tool passed directly
/// to the tool renderer`; `renders compaction as a system divider and
/// completed authentication as no current status`.
#[test]
fn provider_notices_stay_out_of_the_tool_flow_and_real_tools_stay_in_it() {
    use super::super::provider_notices::provider_notices;
    use super::agent_activity_views::tool_view;
    crate::localization::set_current("en");
    let chat = projected(
        "pi",
        vec![
            event("turn.started", "", json!({"prompt": "Hello"})),
            event("assistant.delta", "item", json!({"delta": "Hello "})),
            event(
                "provider.notification",
                "notice",
                json!({"message": "Generation statistics", "severity": "info", "source": "Extension"}),
            ),
            event("assistant.delta", "item", json!({"delta": "again."})),
            event("turn.completed", "", json!({"status": "completed"})),
        ],
    );
    assert!(chat.rows.iter().all(|row| row.kind != "notification"));
    assert_eq!(
        chat.messages
            .iter()
            .filter(|m| m.role == "assistant")
            .map(|m| m.text.clone())
            .collect::<Vec<_>>(),
        ["Hello again."]
    );
    let notices = provider_notices(&chat);
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0].label.contains("Generation statistics")
            || notices[0].detail.text("message") == Some("Generation statistics")
    );
    for severity in ["warning", "error"] {
        let notice = projected(
            "pi",
            vec![event(
                "provider.notification",
                "notice",
                json!({"severity": severity, "message": "Extension needs attention"}),
            )],
        );
        let part = Part::of_activity(&notice.activities[0]);
        assert_eq!(
            tool_view(&part),
            ActivityView::Hidden,
            "{severity}: not a tool"
        );
        assert_eq!(provider_notices(&notice).len(), 1, "{severity}");
    }
    let unknown = projected(
        "pi",
        vec![
            event(
                "tool.completed",
                "tool",
                json!({"tool": "custom_lookup", "status": "completed", "outputPreview": "Found the result"}),
            ),
            event(
                "provider.notification",
                "notice",
                json!({"message": "Notice", "severity": "info"}),
            ),
        ],
    );
    let tool = unknown
        .parts
        .iter()
        .find(|p| p.item_id.as_deref() == Some("tool"))
        .unwrap();
    let ActivityView::Shell(shell) = activity_view(tool) else {
        panic!("a visible tool")
    };
    assert!(!shell.default_expanded);
    assert!(matches!(
        shell.icon,
        super::agent_activity_views::StepIcon::Glyph {
            kind: super::agent_activity_views::AgentToolGlyphKind::Generic,
            ..
        }
    ));
    let system = projected(
        "pi",
        vec![
            event(
                "provider.activity",
                "compact",
                json!({"category": "compaction", "status": "completed"}),
            ),
            event(
                "provider.activity",
                "auth",
                json!({"category": "authentication", "status": "completed", "message": "Signed in"}),
            ),
        ],
    );
    let compact = system
        .parts
        .iter()
        .find(|p| p.item_id.as_deref() == Some("compact"))
        .unwrap();
    assert_eq!(
        activity_view(compact),
        ActivityView::ContextDivider("Compacted context".into())
    );
    assert!(provider_notices(&system).is_empty());
}

/// `renders reasoning as a quiet disclosure branch instead of a message
/// bubble`; `omits empty reasoning boundaries after the owning turn
/// settles`; `renders context compaction as a divider instead of a generic
/// Tool timeline row`.
#[test]
fn reasoning_is_a_folded_branch_and_empty_reasoning_and_compaction_are_not_steps() {
    crate::localization::set_current("en");
    let reasoning = shell(
        json!({"id": "reasoning-1", "turnId": "turn-1", "itemId": "reasoning", "kind": "reasoning",
        "label": "Reasoning summary", "status": "completed", "output": "", "sequence": 1,
        "detail": {"delta": "Compared the provider boundaries."}}),
    );
    assert!(!reasoning.default_expanded);
    assert_eq!(reasoning.icon, super::agent_activity_views::StepIcon::Brain);
    assert_eq!(
        reasoning.detail,
        ShellDetail::Prose {
            text: Some("Compared the provider boundaries.".into()),
            plan: vec![]
        }
    );
    let settled = projected(
        "cursor",
        vec![
            event("turn.started", "", json!({"prompt": "?"})),
            event(
                "reasoning.summary.delta",
                "cursor-thought",
                json!({"delta": "", "boundary": true, "status": "working"}),
            ),
            event(
                "assistant.completed",
                "cursor-message",
                json!({"text": "I'm here."}),
            ),
            event("turn.completed", "", json!({"status": "completed"})),
        ],
    );
    for part in settled.parts.iter().filter(|p| p.kind == "reasoning") {
        assert_eq!(
            activity_view(part),
            ActivityView::Hidden,
            "no empty Thought line"
        );
    }
    let compaction = part(
        json!({"id": "compact-1", "turnId": "turn-1", "itemId": "compact", "kind": "tool",
        "label": "Compacted context", "status": "completed", "output": "", "detail": {"tool": "compaction"}, "sequence": 1}),
    );
    assert_eq!(
        activity_view(&compaction),
        ActivityView::ContextDivider("Compacted context".into())
    );
}

fn search_results(
    shell: &ActivityShell,
) -> (Vec<String>, super::agent_activity_views::ResultLinks) {
    let ShellDetail::Evidence(nodes) = &shell.detail else {
        panic!("evidence")
    };
    let EvidenceContent::SearchResults(lines, links) = &nodes[0].content else {
        panic!("results")
    };
    (lines.lines.clone(), links.clone())
}

fn pi_query_shells(
    runtime: &str,
    history: bool,
    calls: &[(&str, &str, Value, &str)],
) -> Vec<ActivityShell> {
    use crate::agent::protocols::pi_rpc::pi_event_normalizer::{
        PiEventState, normalize_pi_history, normalize_pi_rpc_event,
    };
    crate::localization::set_current("en");
    let assistant = json!({"role": "assistant", "stopReason": "toolUse", "content": calls
        .iter()
        .map(|(id, name, args, _)| json!({"type": "toolCall", "id": id, "name": name, "arguments": args}))
        .collect::<Vec<_>>()});
    let results: Vec<Value> = calls
        .iter()
        .map(|(id, name, _, output)| {
            json!({"role": "toolResult", "toolCallId": id, "toolName": name, "isError": false,
            "content": [{"type": "text", "text": output}]})
        })
        .collect();
    let events: Vec<Value> = if history {
        let mut messages = vec![
            json!({"role": "user", "content": "Find the source files."}),
            assistant,
        ];
        messages.extend(results);
        normalize_pi_history(&messages, Some("native"), Some(runtime), None)
    } else {
        let mut state = PiEventState::new(Some("explore"), Some("native"), runtime, "Pi");
        calls
            .iter()
            .zip(&results)
            .flat_map(|((id, name, args, _), result)| {
                [
                    json!({"type": "tool_execution_start", "toolCallId": id, "toolName": name, "args": args}),
                    json!({"type": "tool_execution_end", "toolCallId": id, "toolName": name, "result": result, "isError": false}),
                ]
            })
            .flat_map(|raw| normalize_pi_rpc_event(&raw, &mut state))
            .collect()
    };
    projected(runtime, events)
        .parts
        .iter()
        .filter_map(|part| match activity_view(part) {
            ActivityView::Shell(shell) => Some(*shell),
            _ => None,
        })
        .collect()
}

/// `presents native exploration as file queries in $runtime $mode`: Pi
/// find/ls results open the files they name, relative to the workspace.
#[test]
fn pi_find_and_ls_results_open_the_files_they_name() {
    use super::agent_activity_views::ResultLinks;
    for runtime in ["pi", "puppyone-agent"] {
        for history in [false, true] {
            let shells = pi_query_shells(
                runtime,
                history,
                &[
                    (
                        "find",
                        "find",
                        json!({"pattern": "*.ts", "path": "src"}),
                        "a.ts\nb.ts",
                    ),
                    ("ls", "ls", json!({"path": "src"}), "a.ts\nb.ts\nsub/"),
                ],
            );
            let context = format!("{runtime} history={history}");
            assert_eq!(shells.len(), 2, "{context}");
            let (find, list) = (&shells[0], &shells[1]);
            assert_eq!(find.title, "Searched", "{context}");
            assert_eq!(
                find.metadata,
                Some(StepMetadata::Facts("2 results".into())),
                "{context}"
            );
            assert_eq!(list.title, "Listed", "{context}");
            assert_eq!(list.metadata, None, "{context}");
            for shell in [find, list] {
                let (lines, links) = search_results(shell);
                assert_eq!(&lines[..2], ["src/a.ts", "src/b.ts"], "{context}");
                assert_eq!(
                    links.path_for("src/a.ts").as_deref(),
                    Some("src/a.ts"),
                    "{context}"
                );
                assert_eq!(links.path_for("src/sub/"), None, "{context}");
                assert!(matches!(links, ResultLinks::Reported(_)), "{context}");
            }
        }
    }
}

/// `keeps $tool empty and non-file result text inert`; `keeps old %s output
/// readable without inventing navigation scope`.
#[test]
fn empty_notices_and_old_query_records_never_navigate() {
    use super::agent_activity_views::ResultLinks;
    for (tool, output, count) in [
        (
            "find",
            "No files found matching pattern",
            Some("No results"),
        ),
        ("ls", "(empty directory)", None),
        (
            "find",
            "sub/\n\n[1 results limit reached]",
            Some("1 result"),
        ),
    ] {
        let shells = pi_query_shells("pi", false, &[("q", tool, json!({"path": "src"}), output)]);
        assert_eq!(
            shells[0].metadata,
            count.map(|count| StepMetadata::Facts(count.into())),
            "{output}"
        );
        let (lines, links) = search_results(&shells[0]);
        assert!(
            lines.iter().all(|line| links.path_for(line).is_none()),
            "{output}"
        );
    }
    for tool in ["find", "ls"] {
        let old = shell(
            json!({"id": "old", "turnId": null, "itemId": "old", "kind": "tool", "label": tool,
            "status": "completed", "output": "a.ts", "sequence": 1, "detail": {"tool": tool, "input": {"path": "src"}}}),
        );
        assert_eq!(old.metadata, None, "{tool}");
        let (lines, links) = search_results(&old);
        assert_eq!(lines, ["a.ts"]);
        assert_eq!(links, ResultLinks::Disabled, "{tool}");
    }
    // A failed search reports no count; other tools still infer their links.
    let failed = shell(
        json!({"id": "grep-x", "turnId": "t", "itemId": "grep-x", "kind": "tool", "label": "grep",
        "status": "failed", "output": "src/a.ts:3:x", "sequence": 1, "detail": {"tool": "grep"}}),
    );
    assert_eq!(failed.metadata, None);
    assert_eq!(search_results(&failed).1, ResultLinks::Inferred);
}

/// `keeps expandable tool results after a model failure (live / history)`.
#[test]
fn pi_tool_results_stay_expandable_after_a_model_failure() {
    use crate::agent::protocols::pi_rpc::pi_event_normalizer::{
        PiEventState, normalize_pi_history, normalize_pi_rpc_event,
    };
    crate::localization::set_current("en");
    let calls = [
        ("call-read", "read", json!({"path": "fixture.txt"})),
        ("call-list", "ls", json!({"path": "."})),
        ("call-bash", "bash", json!({"command": "pwd"})),
    ];
    let mut content = vec![json!({"type": "thinking", "thinking": "Synthetic private reasoning."})];
    content.extend(calls.iter().map(
        |(id, name, args)| json!({"type": "toolCall", "id": id, "name": name, "arguments": args}),
    ));
    let assistant = json!({"role": "assistant", "content": content, "stopReason": "toolUse"});
    let results: Vec<Value> = calls
        .iter()
        .map(|(id, name, _)| {
            json!({"role": "toolResult", "toolCallId": id, "toolName": name, "isError": false,
            "content": [{"type": "text", "text": format!("Result for {name}")}]})
        })
        .collect();
    let failure = json!({"role": "assistant", "content": [], "stopReason": "error", "errorMessage": "422 status code (no body)"});
    for mode in ["live", "history"] {
        let events: Vec<Value> = if mode == "history" {
            let mut messages = vec![
                json!({"role": "user", "content": "Inspect the fixture."}),
                assistant.clone(),
            ];
            messages.extend(results.iter().cloned());
            messages.push(failure.clone());
            normalize_pi_history(
                &messages,
                Some("native-tools"),
                Some("puppyone-agent"),
                None,
            )
        } else {
            let mut state = PiEventState::new(
                Some("turn-tools"),
                Some("native-tools"),
                "puppyone-agent",
                "Pi",
            );
            let mut raw = vec![json!({"type": "message_end", "message": assistant})];
            for ((id, name, args), result) in calls.iter().zip(&results) {
                raw.push(json!({"type": "tool_execution_start", "toolCallId": id, "toolName": name, "args": args}));
                raw.push(json!({"type": "tool_execution_end", "toolCallId": id, "toolName": name, "result": result, "isError": false}));
            }
            raw.push(json!({"type": "message_end", "message": failure}));
            raw.push(json!({"type": "agent_settled"}));
            raw.iter()
                .flat_map(|e| normalize_pi_rpc_event(e, &mut state))
                .collect()
        };
        let projection = projected("puppyone-agent", events);
        let shells: Vec<ActivityShell> = projection
            .parts
            .iter()
            .filter_map(|p| match activity_view(p) {
                ActivityView::Shell(shell)
                    if shell.icon != super::agent_activity_views::StepIcon::Brain =>
                {
                    Some(*shell)
                }
                _ => None,
            })
            .collect();
        assert_eq!(shells.len(), 3, "{mode}");
        for ((_, name, _), shell) in calls.iter().zip(&shells) {
            assert!(shell.has_detail(), "{mode} {name}");
            assert!(
                shown_text(shell).contains(&format!("Result for {name}")),
                "{mode} {name}"
            );
        }
    }
}

#[test]
fn extract_viewed_images_html_and_inline_artifacts_covers_changes_and_dedups() {
    use super::viewed_images::{
        extract_html_artifact_paths, extract_inline_html_artifacts, extract_inline_media,
        extract_viewed_image_paths,
    };
    use crate::agent::contract::dto::{ActivityMedia, Part, Record};
    use std::path::PathBuf;
    use std::sync::Arc;

    let part_with = |id: &str, kind: &str, status: &str, label: &str, val: Value| {
        let detail: Record = serde_json::from_value(val).expect("record");
        Arc::new(Part {
            id: id.into(),
            kind: kind.into(),
            status: status.into(),
            label: label.into(),
            detail,
            ..Part::default()
        })
    };

    let root = PathBuf::from("/Users/dev/repo");
    let mut html_with_offline = part_with(
        "p-html-offline",
        "tool",
        "completed",
        "Quarterly Report",
        json!({ "path": "reports/q4.html", "artifactKind": "html" }),
    );
    Arc::make_mut(&mut html_with_offline)
        .media
        .push(ActivityMedia {
            mime_type: "image/png".into(),
            data_base64: "iVBORw0KGgo=".into(),
            alt: Some("Quarterly Report".into()),
        });

    let inline_html = part_with(
        "p-inline-html",
        "tool",
        "completed",
        "Inline KPI",
        json!({ "inlineHtml": "<div><h1>Revenue</h1></div>", "artifactKind": "html" }),
    );

    let mut shot = part_with("p-shot", "tool", "completed", "screenshot", json!({}));
    Arc::make_mut(&mut shot).media.push(ActivityMedia {
        mime_type: "image/png".into(),
        data_base64: "iVBORw0KGgo=".into(),
        alt: Some("Browser screenshot".into()),
    });

    let parts = vec![
        part_with(
            "p1",
            "tool",
            "completed",
            "read",
            json!({ "path": "assets/hero.png" }),
        ),
        part_with(
            "p2",
            "file-change",
            "completed",
            "edit",
            json!({
                "changes": [
                    { "path": "/Users/dev/repo/assets/hero.png" },
                    { "path": "/workspace/repo/out/diagram.svg" },
                    { "path": "pages/index.html" }
                ]
            }),
        ),
        part_with(
            "p3",
            "tool",
            "running",
            "write",
            json!({ "path": "pages/draft.html" }),
        ),
        part_with(
            "p4",
            "tool",
            "failed",
            "write",
            json!({ "path": "assets/broken.png" }),
        ),
        part_with(
            "p5",
            "tool",
            "completed",
            "read",
            json!({ "path": "src/main.rs" }),
        ),
        html_with_offline,
        inline_html,
        shot,
    ];

    let images = extract_viewed_image_paths(&parts, Some(&root));
    assert_eq!(images, vec!["assets/hero.png", "out/diagram.svg"]);

    let htmls = extract_html_artifact_paths(&parts, Some(&root));
    assert_eq!(htmls.len(), 2);
    assert_eq!(htmls[0].rel_path, "pages/index.html");
    assert_eq!(htmls[1].rel_path, "reports/q4.html");
    assert_eq!(htmls[1].title.as_deref(), Some("Quarterly Report"));
    assert!(htmls[1].offline_preview.is_some());

    let inlines = extract_inline_html_artifacts(&parts);
    assert_eq!(inlines.len(), 1);
    assert_eq!(inlines[0].title, "Inline KPI");

    // Standalone inline media MUST NOT duplicate the offline preview already bound to `p-html-offline`.
    let standalone_media = extract_inline_media(&parts);
    assert_eq!(standalone_media.len(), 1);
    assert_eq!(standalone_media[0].0, "p-shot:media:0");
}

#[gpui::test]
fn turn_artifact_strip_renders_workspace_html_and_inline_html_cards_and_opens_on_click(
    cx: &mut gpui::TestAppContext,
) {
    use super::super::markdown::WorkspaceMediaSource;
    use super::super::theme::AgentTheme;
    use super::super::elements::OpenFile;
    use super::viewed_images::render_viewed_images_strip;
    use crate::agent::contract::dto::{Part, Record};
    use crate::ui::appearance::ActiveAppearance as _;
    use gpui::{
        Context, IntoElement, Modifiers, ParentElement as _, Render, Styled as _, Window, div,
    };
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    struct StripHost {
        parts: Vec<Arc<Part>>,
        media_source: WorkspaceMediaSource,
        open_file: OpenFile,
    }

    impl Render for StripHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = cx.palette();
            let a = AgentTheme::new(&palette);
            let strip = render_viewed_images_strip(
                "test-strip",
                &self.parts,
                None,
                Some(&self.media_source),
                Some(self.open_file.clone()),
                palette,
                &a,
                window,
                cx,
            );
            div().size_full().children(strip)
        }
    }

    let ws_detail: Record =
        serde_json::from_value(json!({ "path": "reports/dashboard.html" })).unwrap();
    let inline_detail: Record = serde_json::from_value(json!({
        "inlineHtml": "<!doctype html><html><body><h1>Live KPI</h1></body></html>",
        "artifactKind": "html"
    }))
    .unwrap();
    let parts = vec![
        Arc::new(Part {
            id: "ws-html-1".into(),
            kind: "file-change".into(),
            status: "completed".into(),
            label: "write".into(),
            detail: ws_detail,
            ..Part::default()
        }),
        Arc::new(Part {
            id: "inline-html-1".into(),
            kind: "tool".into(),
            status: "completed".into(),
            label: "Inline KPI".into(),
            detail: inline_detail,
            ..Part::default()
        }),
    ];

    let media_source = WorkspaceMediaSource::from_loader("test-strip:html", |rel| {
        (rel == "reports/dashboard.html").then(|| {
            b"<html><head><title>Ops Dashboard</title></head><body>OK</body></html>".to_vec()
        })
    });
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let opened_cb = opened.clone();
    let open_file: OpenFile = Rc::new(move |p, _, _| opened_cb.borrow_mut().push(p));

    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| StripHost {
        parts,
        media_source,
        open_file,
    });
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });

    let ws_bounds = cx
        .debug_bounds("agent-viewed-html:reports/dashboard.html")
        .expect("workspace HTML artifact card rendered");
    let inline_bounds = cx
        .debug_bounds("agent-artifact-html:Inline KPI")
        .expect("inline HTML artifact card rendered");

    cx.simulate_click(ws_bounds.center(), Modifiers::none());
    cx.simulate_click(inline_bounds.center(), Modifiers::none());
    let clicked = opened.borrow();
    assert_eq!(clicked.len(), 2);
    assert_eq!(clicked[0], "reports/dashboard.html");
    let materialized = std::path::PathBuf::from(&clicked[1]);
    assert_eq!(
        materialized.extension().and_then(|e| e.to_str()),
        Some("html")
    );
    assert!(materialized.is_file());
}
