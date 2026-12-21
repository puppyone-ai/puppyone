//! Opt-in screenshot data for the Agent panel: a client port that serves one
//! recorded conversation through Main's own control and transcript
//! reducers. No provider startup, inference or credentials.
use super::conversation::UnifiedChatConversation;
use crate::agent::contract::dto::{
    AgentProjection, DraftReference, PromptMention, ReferenceError, ReferenceKind, ReferenceStatus,
    RuntimeInspection, SessionControl, SessionMetadata,
};
use crate::agent::contract::protocol::AgentOperation;
use crate::agent::contract::session_port::{
    AgentControllerPhase, AgentControllerState, AgentSessionPort, AgentSessionPreparation,
    DisplayRead, DraftOverride, DurableRun, ErrorDescriptor, MachineCapabilities, ProviderCapability,
    ReplicaStatus, SessionCommand, SessionCommandOutcome, SessionControlAction, SessionPortError,
    SessionStatus, SessionSummary, SnapshotDisplayFeed, SubmitTurn,
};
use po_agent::agent::domain::agent_control_view::project_agent_control_view;
use po_agent::agent::domain::agent_session_control::{
    create_agent_session_control, reduce_agent_session_control,
};
use po_agent::agent::domain::transcript::display_control::project_agent_display_control;
use po_agent::agent::domain::transcript::display_projection::ProjectionOptions;
use po_agent::agent::domain::transcript::transcript_reducer::{
    apply_agent_event, create_agent_projection,
};
use crate::features::chat_session::AgentSessionControlId;
use base64::Engine as _;
use gpui::{Context, Window};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

fn event(
    sequence: i64,
    kind: &str,
    payload: Value,
    turn: Option<&str>,
    item: Option<&str>,
) -> Value {
    event_at(
        1_767_225_600_000 + sequence * 1_000,
        sequence,
        kind,
        payload,
        turn,
        item,
    )
}

fn event_at(
    at: i64,
    sequence: i64,
    kind: &str,
    payload: Value,
    turn: Option<&str>,
    item: Option<&str>,
) -> Value {
    json!({
        "schemaVersion": 1, "sequence": sequence, "sessionId": "fixture-session", "runtimeId": "codex",
        "provider": "codex", "providerSessionId": "fixture-thread", "turnId": turn, "itemId": item,
        "emittedAt": crate::clock::iso_string(at), "type": kind, "payload": payload,
    })
}

/// The reference entry's prompts and answers (`tools/reference-workbench-entry.tsx`).
const LAB_USER_1: &str = "Make the terminal colours follow the theme.";
const LAB_ANSWER_1: &str = "Two follow-ups:\n\n- Keep a soft divider beside the transcript.\n- Colours stay theme-owned.\n\n| Layer | Owner |\n| --- | --- |\n| Terminal | Theme pack |\n| Chat | Agent UI |";
const LAB_USER_2: &str = "Give the editor equal padding.";
const LAB_ANSWER_2: &str = "Changed `padding` to `24px` so both axes match.";

/// One reference chat scenario's events.
fn lab_conversation(scenario: &str) -> Vec<Value> {
    let empty = matches!(
        scenario,
        "chat-empty" | "chat-references" | "chat-picker" | "chat-activities"
    );
    let running = matches!(scenario, "chat-running" | "chat-approval" | "chat-question");
    let mut events = vec![event(
        0,
        "session.resumed",
        json!({ "title": "Codex" }),
        None,
        None,
    )];
    let push = |events: &mut Vec<Value>,
                at: i64,
                kind: &str,
                payload: Value,
                turn: Option<&str>,
                item: Option<&str>| {
        let sequence = events.len() as i64;
        events.push(event_at(at, sequence, kind, payload, turn, item));
    };
    let t0 = 1_767_225_600_000;
    if matches!(
        scenario,
        "chat-batch-live" | "chat-batch-writing" | "chat-batch-done"
    ) {
        let start = crate::clock::now_ms() - 15_000;
        let turn = Some("batch");
        push(
            &mut events,
            start,
            "turn.started",
            json!({"prompt":"Check the workflow jobs."}),
            turn,
            None,
        );
        for i in 0..36 {
            let live = scenario == "chat-batch-live" && i >= 34;
            let payload = if i < 24 {
                json!({"kind":"command", "tool":"bash", "command":"echo check", "status":"completed", "exitCode":0})
            } else {
                json!({"kind":"tool", "tool":"github.fetch_workflow_job_logs", "label":"Fetch Workflow Job Logs",
                    "status": if live { "running" } else { "completed" }})
            };
            push(
                &mut events,
                start + 100 * i,
                if live {
                    "tool.started"
                } else {
                    "tool.completed"
                },
                payload,
                turn,
                Some(&format!("job-{i}")),
            );
        }
        let text = "The workflow finished. All jobs passed.\n\n";
        if scenario == "chat-batch-writing" {
            push(
                &mut events,
                start + 10_000,
                "assistant.delta",
                json!({"delta": text}),
                turn,
                Some("answer"),
            );
        } else if scenario == "chat-batch-done" {
            push(
                &mut events,
                start + 10_000,
                "assistant.completed",
                json!({"text": text}),
                turn,
                Some("answer"),
            );
            push(
                &mut events,
                start + 11_000,
                "turn.completed",
                json!({"status":"completed"}),
                turn,
                None,
            );
        }
        return events;
    }
    if scenario == "chat-activities" {
        for (id, kind, label, status, category, source) in [
            (
                "a1",
                "provider.activity",
                "Signing in to Codex…",
                "running",
                Some("authentication"),
                None,
            ),
            (
                "a2",
                "provider.notification",
                "The lint-rules extension failed to load.",
                "failed",
                None,
                Some("Pi extension"),
            ),
            (
                "a3",
                "provider.notification",
                "Formatter installed.",
                "completed",
                None,
                Some("Pi extension"),
            ),
            (
                "a4",
                "provider.notification",
                "Workspace indexed: 128 files.",
                "completed",
                None,
                Some("Pi extension"),
            ),
        ] {
            push(
                &mut events,
                t0,
                kind,
                json!({
                    "label": label, "message": label, "status": status, "category": category, "source": source,
                }),
                None,
                Some(id),
            );
        }
    }
    if empty {
        return events;
    }
    let one = Some("turn-1");
    if scenario == "chat-math" {
        let answer = r"用数学公式表达就是：

$$F(n)=F(n-1)+F(n-2)$$

其中 $F(0)=0$，$F(1)=1$。

**它和黄金比例有什么关系？**

令 $\varphi=\frac{1+\sqrt{5}}{2}$，则通项公式是：

$$F_n = \frac{\varphi^n - (1 - \varphi)^n}{\sqrt{5}}$$";
        push(
            &mut events,
            t0,
            "turn.started",
            json!({"prompt":"请解释斐波那契数列。"}),
            one,
            None,
        );
        push(
            &mut events,
            t0 + 2_000,
            "assistant.completed",
            json!({"text":answer}),
            one,
            Some("assistant-1"),
        );
        push(
            &mut events,
            t0 + 2_400,
            "turn.completed",
            json!({"status":"completed"}),
            one,
            None,
        );
        return events;
    }
    push(
        &mut events,
        t0,
        "turn.started",
        json!({ "prompt": LAB_USER_1 }),
        one,
        None,
    );
    push(
        &mut events,
        t0 + 2_000,
        "assistant.completed",
        json!({ "text": LAB_ANSWER_1 }),
        one,
        Some("assistant-1"),
    );
    push(
        &mut events,
        t0 + 2_400,
        "turn.completed",
        json!({ "status": "completed" }),
        one,
        None,
    );
    let t1 = if running {
        crate::clock::now_ms() - 12_000
    } else {
        t0 + 60_000
    };
    let two = Some("turn-2");
    let status = if running { "running" } else { "completed" };
    let settles = if running {
        "tool.started"
    } else {
        "tool.completed"
    };
    push(
        &mut events,
        t1,
        "turn.started",
        json!({ "prompt": LAB_USER_2 }),
        two,
        None,
    );
    push(
        &mut events,
        t1 + 1_000,
        "reasoning.summary.delta",
        json!({
            "delta": "Located the editor surface padding and compared both axes.", "completed": true,
        }),
        two,
        Some("reasoning-1"),
    );
    push(
        &mut events,
        t1 + 1_500,
        "tool.completed",
        json!({ "tool": "compaction", "status": "completed" }),
        two,
        Some("compaction-1"),
    );
    push(
        &mut events,
        t1 + 2_000,
        settles,
        json!({
            "kind": "search", "tool": "grep", "status": status, "input": { "pattern": "padding", "path": "src" },
            "output": "src/markdown-editor.css:42:padding: 12px 24px;\nsrc/editor-shell.css:18:padding-inline: 24px;",
        }),
        two,
        Some("tool-grep"),
    );
    push(
        &mut events,
        t1 + 3_000,
        "tool.completed",
        json!({
            "kind": "command", "tool": "bash", "command": "rg -n padding src/markdown-editor.css",
            "output": "42:  padding: 12px 24px;", "exitCode": 0,
        }),
        two,
        Some("tool-command"),
    );
    push(
        &mut events,
        t1 + 4_000,
        settles,
        json!({
            "kind": "read", "tool": "read", "status": status, "input": { "file_path": "src/markdown-editor.css" },
            "output": ".markdown-editor {\n  padding: 12px 24px;\n}",
        }),
        two,
        Some("tool-read"),
    );
    push(
        &mut events,
        t1 + 5_000,
        "tool.completed",
        json!({
            "kind": "file-change", "tool": "edit",
            "changes": [{ "path": "src/markdown-editor.css", "additions": 1, "deletions": 1,
                "diff": "@@ -42,1 +42,1 @@\n-  padding: 12px 24px;\n+  padding: 24px;" }],
        }),
        two,
        Some("tool-edit"),
    );
    if !running {
        push(
            &mut events,
            t1 + 30_000,
            "assistant.completed",
            json!({ "text": LAB_ANSWER_2 }),
            two,
            Some("assistant-2"),
        );
        push(
            &mut events,
            t1 + 31_000,
            "turn.completed",
            json!({ "status": "completed" }),
            two,
            None,
        );
    }
    // A follow-up whose provider request ended degraded: the recovery dock.
    if scenario == "chat-degraded" {
        let degraded = Some("turn-degraded");
        push(
            &mut events,
            t1 + 40_000,
            "turn.started",
            json!({ "prompt": "Finish it", "recoveryOfTurnId": "turn-original" }),
            degraded,
            None,
        );
        push(
            &mut events,
            t1 + 41_000,
            "assistant.completed",
            json!({ "text": "The stream was cancelled before the answer finished." }),
            degraded,
            Some("assistant-degraded"),
        );
        push(
            &mut events,
            t1 + 42_000,
            "turn.completed",
            json!({
                "status": "completed", "durationMs": 2_000, "completionQuality": "degraded",
                "failureScope": "upstream-request", "failureCode": "CURSOR_HTTP2_STREAM_CANCEL",
                "retryable": true, "transportHealth": "healthy", "sideEffects": "possible",
            }),
            degraded,
            None,
        );
    }
    if scenario == "chat-approval" {
        push(
            &mut events,
            t1 + 6_000,
            "approval.requested",
            json!({
                "requestId": "reference-approval", "title": "Run rg -n padding src", "kind": "command",
                "command": "rg -n padding src", "cwd": "/reference/project",
                "reason": "Search the project for padding declarations",
                "availableDecisions": ["accept", "acceptForSession", "decline", "cancel"],
            }),
            two,
            Some("approval-1"),
        );
    }
    if scenario == "chat-question" {
        push(
            &mut events,
            t1 + 6_000,
            "question.requested",
            json!({
                "requestId": "reference-question",
                "questions": [{
                    "id": "padding", "header": "Padding", "question": "Which padding should the editor use?",
                    "options": [
                        { "label": "24px on every side", "description": "Match the horizontal padding" },
                        { "label": "Keep 12px vertical", "description": "Only widen the sides" },
                    ],
                    "multiSelect": false, "isOther": true,
                }],
            }),
            two,
            Some("question-1"),
        );
    }
    events
}

/// `PICKER_MODELS`: eight models in the picker scenario, so it searches.
fn lab_models(scenario: &str) -> Value {
    let mut models = vec![("gpt-5.4", "GPT-5.4"), ("gpt-5.4-mini", "GPT-5.4 Mini")];
    if scenario == "chat-picker" {
        models.extend([
            ("gpt-5.3-codex", "GPT-5.3 Codex"),
            ("gpt-5.2", "GPT-5.2"),
            ("o4-mini", "o4-mini"),
            ("o3", "o3"),
            ("gpt-4.1", "GPT-4.1"),
            ("gpt-4.1-mini", "GPT-4.1 Mini"),
        ]);
    }
    Value::Array(
        models
            .into_iter()
            .enumerate()
            .map(|(index, (id, label))| {
                json!({
                    "id": id, "model": id, "displayName": label, "description": "", "isDefault": index == 0,
                    "variants": ["low", "medium", "high"], "defaultVariant": "medium",
                })
            })
            .collect(),
    )
}

fn conversation() -> Vec<Value> {
    let turn = Some("turn-1");
    let answer = "The editor uses a **shared document session**.\n\n- Input owns the selection.\n- The session owns persistence.\n- Views consume snapshots.\n\n```rust\nsession.apply(command);\n```";
    #[cfg(feature = "dev-capture")]
    let answer = if std::env::var("PUPPYONE_CAPTURE_SCENARIO")
        .is_ok_and(|steps| steps.split(';').any(|step| step == "chat-fixture:long"))
    {
        // A long answer to check the transcript clip at the composer on both themes.
        format!("{answer}\n\n## Editing a document\n\n{}", [
            "Opening a file creates a document session. The editor and live preview both subscribe to it, so a change in either view appears in the other on the next frame.",
            "### Selection and undo",
            "Each pane tracks its own cursor and selection. Splitting an editor shares the text and undo history while keeping the two scroll positions independent.",
            "When an edit lands above the cursor, the session moves the selection forward by the inserted length. A deletion spanning the cursor moves it to the start of the removed range.",
            "### Saving changes",
            "A save starts with an immutable snapshot. Once the write finishes, the session compares the saved revision with the current revision. Any edits made during the write stay marked as unsaved.",
            "If another app changes the file, the editor can reload a clean document immediately. When local edits exist, it keeps the current buffer and offers a comparison.",
            "### Closing a pane",
            "Closing the preview releases one subscription. The session continues to hold the document while another pane is open. Only the final pane needs to ask about unsaved changes.",
            "### Suggested checks",
            "1. Open the same file in two panes and move the cursors to different paragraphs.\n2. Insert a paragraph in the first pane and undo it in the second.\n3. Save, type again before the write finishes, then close one pane.",
            "The remaining pane should keep its cursor, show the latest text and still indicate that the document contains unsaved changes.",
        ].join("\n\n"))
    } else {
        answer.to_owned()
    };
    vec![
        event(
            1,
            "session.resumed",
            json!({ "title": "Markdown editor review" }),
            None,
            None,
        ),
        event(
            2,
            "turn.started",
            json!({ "prompt": "Review the Markdown editor architecture." }),
            turn,
            None,
        ),
        event(
            3,
            "reasoning.summary.delta",
            json!({ "delta": "Looking for the session boundary and its persistence owner.", "completed": true }),
            turn,
            Some("reasoning-1"),
        ),
        event(
            4,
            "tool.completed",
            json!({ "kind": "command", "tool": "bash", "durationMs": 400, "command": "rg -n \"DocumentSession\" src", "output": "src/editor/session.rs:12:pub struct DocumentSession\nsrc/editor/view.rs:40:session: DocumentSession,", "exitCode": 0 }),
            turn,
            Some("search-1"),
        ),
        event(
            5,
            "tool.completed",
            json!({ "tool": "read", "durationMs": 100, "input": { "path": "src/editor/session.rs" }, "output": "pub struct DocumentSession { … }" }),
            turn,
            Some("read-1"),
        ),
        event(
            6,
            "tool.completed",
            json!({
                "kind": "file-change", "tool": "edit", "durationMs": 200,
                "changes": [{ "path": "src/editor/session.rs", "additions": 4, "deletions": 1,
                    "blocks": [{ "removed": "fn apply(&self)", "added": "fn apply(&mut self, command: Command)" }] }],
            }),
            turn,
            Some("edit-1"),
        ),
        event(
            7,
            "assistant.completed",
            json!({ "text": answer }),
            turn,
            Some("answer-1"),
        ),
        event(
            8,
            "turn.completed",
            json!({ "status": "completed" }),
            turn,
            None,
        ),
    ]
}

/// The recorded session snapshot (`displaySnapshot`).
fn snapshot(events: &[Value], models: &Value, title: Option<&str>) -> Value {
    let reduce = |control: &Value, input: Value| {
        reduce_agent_session_control(control, &input)
            .ok()
            .flatten()
            .unwrap_or_else(|| control.clone())
    };
    let mut control = reduce(
        &create_agent_session_control("fixture-stream", "fixture-epoch", "idle", 0),
        json!({ "type": "adapter.attached" }),
    );
    let mut display = create_agent_projection();
    for event in events {
        display = apply_agent_event(&display, event, ProjectionOptions::default());
        control = reduce(
            &control,
            json!({ "type": "event.accepted", "event": event }),
        );
    }
    let display = project_agent_display_control(&display, &control);
    json!({
        "session": {
            "id": "fixture-session", "runtimeId": "codex", "runtime": { "id": "codex", "displayName": "Codex", "iconKey": "codex" },
            "provider": "codex", "providerSessionId": "fixture-thread", "workspaceRoot": "/visual-reference-only",
            "title": title.unwrap_or("Codex session"), "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z",
            "terminalState": display.get("presentation").map(|p| p["terminalState"].clone()).unwrap_or(Value::Null),
            "selectedModel": models[0]["model"], "selectedMode": "code", "activeTurnId": display.get("runningTurnId").cloned().unwrap_or(Value::Null),
            "lastSequence": events.len(),
        },
        "account": null,
        "providers": [],
        "models": models,
        "modes": modes(),
        "commands": [],
        "capabilities": capabilities(),
        "events": [],
        "partial": false,
        "firstAvailableSequence": 1,
        "lastSequence": events.len(),
        "display": display.to_value(),
        "control": project_agent_control_view(&control),
        "cursor": { "streamId": control["streamId"], "revision": control["revision"] },
    })
}

fn models() -> Value {
    json!([{ "id": "gpt-5-codex", "model": "gpt-5-codex", "displayName": "GPT model with a long name", "description": "", "isDefault": true, "variants": ["low", "medium", "high"], "defaultVariant": "medium" }])
}

fn modes() -> Value {
    json!([
        { "id": "code", "displayName": "Code", "description": "", "isDefault": true },
        { "id": "plan", "displayName": "Plan", "description": "", "isDefault": false },
    ])
}

fn capabilities() -> Value {
    json!({
        "streamingText": true, "structuredToolEvents": true, "commandOutputStreaming": true, "fileChangeEvents": true,
        "manualApprovals": true, "structuredQuestions": true, "resume": true, "fork": false, "steer": false, "queue": false,
        "attachments": true, "contextReferences": true, "modelSelection": true, "modeSelection": true, "slashCommands": false,
        "sessionHistory": true, "usage": true, "accountState": false, "mcp": false, "skills": false, "compaction": false,
        "referenceInputs": {
            "schemaVersion": 1, "workspace": { "files": true, "directories": true },
            "attachments": { "image": { "accepted": true, "mimeTypes": ["image/png"] }, "text": { "accepted": false },
                "audio": { "accepted": false }, "video": { "accepted": false }, "binary": { "accepted": false } },
            "limits": { "maxCount": 32, "maxBytesPerReference": 26_214_400, "maxTotalBytes": 26_214_400 },
            "steer": false, "attachmentOnly": false,
        },
    })
}

fn inspection(models: &Value, ready: bool) -> Value {
    let readiness = if ready {
        json!({
            "runtimeId": "codex", "provider": "codex", "status": "ready", "code": "READY", "version": "0.144.1",
            "minimumVersion": "0.144.1", "message": "ready", "selectable": true,
        })
    } else {
        json!({
            "runtimeId": "codex", "provider": "codex", "status": "installed-not-authenticated",
            "code": "AUTHENTICATION_REQUIRED", "version": "0.144.1", "minimumVersion": "0.144.1",
            "message": "Sign in to Codex.", "selectable": true,
        })
    };
    let runtime = json!({ "id": "codex", "displayName": "Codex", "iconKey": "codex" });
    json!({
        "runtimes": [{ "descriptor": runtime, "readiness": readiness }],
        "selectedRuntimeId": "codex", "runtime": runtime, "readiness": readiness, "account": null,
        "providers": [], "models": models, "modes": modes(), "commands": [], "capabilities": capabilities(), "warnings": [],
    })
}

/// A runtime whose only route is PuppyOne compute: its model is offered once
/// compute is `available`; until then it needs first-use setup.
fn managed_inspection(models: &Value, available: bool) -> Value {
    let mut inspection = inspection(models, true);
    if !available {
        inspection["models"] = json!([]);
        inspection["readiness"]["status"] = json!("setup-required");
        inspection["readiness"]["code"] = json!("RUNTIME_SETUP_REQUIRED");
        inspection["runtimes"][0]["readiness"] = inspection["readiness"].clone();
    }
    inspection["capabilities"]["modelConnections"] = json!(true);
    inspection
}

/// Thread-safe log of operations requested of a fixture port.
#[derive(Clone, Default)]
pub(crate) struct AskedOps(Arc<Mutex<Vec<AgentOperation>>>);

impl AskedOps {
    pub(crate) fn push(&self, op: AgentOperation) {
        self.0.lock().unwrap().push(op);
    }

    #[cfg(test)]
    pub(crate) fn borrow(&self) -> std::sync::MutexGuard<'_, Vec<AgentOperation>> {
        self.0.lock().unwrap()
    }
}

/// Thread-safe boolean toggle shared between tests and a managed fixture port.
#[derive(Clone)]
pub(crate) struct SharedBool(Arc<AtomicBool>);

impl SharedBool {
    #[cfg(test)]
    pub(crate) fn new(value: bool) -> Self {
        Self(Arc::new(AtomicBool::new(value)))
    }

    pub(crate) fn get(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn set(&self, value: bool) {
        self.0.store(value, Ordering::SeqCst);
    }
}

/// Direct handle to a [`FixtureSessionPort`] for test state injection and lab
/// visual setup (replacing the retired `AgentSessionController` fixture hook).
#[derive(Clone)]
pub(crate) struct FixtureHandle(Arc<FixtureSessionPort>);

impl FixtureHandle {
    pub(crate) fn snapshot(&self) -> AgentControllerState {
        self.0.state.lock().unwrap().clone()
    }

    #[cfg(test)]
    pub(crate) fn patch(&self, edit: impl FnOnce(&mut AgentControllerState)) {
        self.0.patch_state(edit);
    }

    #[cfg(test)]
    pub(crate) fn preview_url(&self, id: &str) -> Option<String> {
        self.0.previews.lock().unwrap().get(id).cloned()
    }

    pub(crate) fn set_lab_references(&self, references: Vec<DraftReference>) {
        self.0.patch_state(|s| {
            s.references = references;
        });
    }
}

struct FixtureConfig {
    root: String,
    snapshot: Option<Value>,
    fresh: Value,
    models: Value,
    ready: bool,
    offline: Option<&'static str>,
    managed: Option<SharedBool>,
    asked: AskedOps,
}

type WakeCb = Arc<dyn Fn() + Send + Sync>;

/// Self-contained [`AgentSessionPort`] for visual fixtures, pixel lab
/// scenarios, and `local_panel` component tests — directly owns
/// [`AgentControllerState`] and [`SnapshotDisplayFeed`] with zero legacy
/// `local/engine` dependencies.
pub(crate) struct FixtureSessionPort {
    config: FixtureConfig,
    state: Mutex<AgentControllerState>,
    feed: SnapshotDisplayFeed,
    previews: Mutex<HashMap<String, String>>,
    draft_override: Mutex<Option<DraftOverride>>,
    draft_revision: AtomicU64,
    listeners: Mutex<Vec<(u64, WakeCb)>>,
    next_listener: AtomicU64,
    next_ref: AtomicU64,
}

impl FixtureSessionPort {
    fn new(config: FixtureConfig) -> Arc<Self> {
        let port = Arc::new(Self {
            config,
            state: Mutex::new(AgentControllerState::default()),
            feed: SnapshotDisplayFeed::default(),
            previews: Mutex::default(),
            draft_override: Mutex::default(),
            draft_revision: AtomicU64::new(0),
            listeners: Mutex::default(),
            next_listener: AtomicU64::new(1),
            next_ref: AtomicU64::new(1),
        });
        port.discover();
        port
    }

    fn notify(&self) {
        let listeners: Vec<WakeCb> = self
            .listeners
            .lock()
            .unwrap()
            .iter()
            .map(|(_, cb)| cb.clone())
            .collect();
        for cb in listeners {
            cb();
        }
    }

    fn patch_state(&self, edit: impl FnOnce(&mut AgentControllerState)) {
        let proj = {
            let mut s = self.state.lock().unwrap();
            edit(&mut s);
            s.projection.clone()
        };
        self.feed.publish(&proj);
        self.notify();
    }

    fn apply_snapshot_value(state: &mut AgentControllerState, value: &Value) {
        if let Ok(session) = serde_json::from_value::<SessionMetadata>(value["session"].clone()) {
            state.session = Some(session);
        }
        if let Ok(control) = serde_json::from_value::<SessionControl>(value["control"].clone()) {
            state.control = Some(control);
        }
        if let Ok(display) =
            crate::agent::contract::display_types::AgentDisplay::from_value(&value["display"])
            && let Ok(projection) = AgentProjection::project(&display, None)
        {
            state.projection = projection;
        }
        state.replica_status = ReplicaStatus::Live;
        state.session_preparation = AgentSessionPreparation::Ready;
    }

    fn discover(&self) {
        self.config.asked.push(AgentOperation::DiscoverRuntimes);
        let proj = {
            let mut s = self.state.lock().unwrap();
            s.initialized = true;
            if let Some(message) = self.config.offline {
                s.phase = AgentControllerPhase::Failed;
                s.error = Some(ErrorDescriptor {
                    code: "unknown".into(),
                    detail: Some(message.to_owned()),
                    ..ErrorDescriptor::default()
                });
                s.projection.clone()
            } else {
                let raw_inspection = match &self.config.managed {
                    Some(available) => managed_inspection(&self.config.models, available.get()),
                    None => inspection(&self.config.models, self.config.ready),
                };
                let parsed: RuntimeInspection =
                    serde_json::from_value(raw_inspection).unwrap_or_default();
                let default_model = parsed
                    .models
                    .iter()
                    .find(|m| m.is_default)
                    .or_else(|| parsed.models.first())
                    .map(|m| m.model.clone());
                let default_effort = default_model.as_deref().and_then(|mid| {
                    parsed
                        .models
                        .iter()
                        .find(|m| m.model == mid || m.id == mid)
                        .and_then(|m| m.default_variant.clone())
                });
                let default_mode = parsed.modes.as_ref().and_then(|modes| {
                    modes
                        .iter()
                        .find(|m| m.is_default)
                        .or_else(|| modes.first())
                        .map(|m| m.id.clone())
                });
                s.inspection = Some(parsed);
                s.selected_runtime_id = Some("codex".into());
                s.selected_provider_id = Some("codex".into());
                if s.selected_model.is_none() || default_model.is_none() {
                    s.selected_model = default_model;
                }
                if s.selected_effort.is_none() {
                    s.selected_effort = default_effort;
                }
                if s.selected_mode.is_none() {
                    s.selected_mode = default_mode;
                }
                s.phase = AgentControllerPhase::Ready;
                s.error = None;
                if let Some(snap) = &self.config.snapshot
                    && s.session.is_none()
                {
                    Self::apply_snapshot_value(&mut s, snap);
                }
                s.projection.clone()
            }
        };
        self.feed.publish(&proj);
        self.notify();
    }

    fn prepare_session(&self) {
        self.config.asked.push(AgentOperation::CreateSession);
        let proj = {
            let mut s = self.state.lock().unwrap();
            let target = self.config.snapshot.as_ref().unwrap_or(&self.config.fresh);
            Self::apply_snapshot_value(&mut s, target);
            s.projection.clone()
        };
        self.feed.publish(&proj);
        self.notify();
    }
}

impl AgentSessionPort for FixtureSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        let mut caps = MachineCapabilities::local(
            vec![ProviderCapability::from_catalog(
                "codex",
                "Codex",
                Some("codex".into()),
                vec!["gpt-5.4".into()],
                vec!["agent".into(), "plan".into()],
            )],
            true,
            true,
        );
        caps.reports_session_state = true;
        caps.supports_model_connections = self.config.managed.is_some();
        caps.attachments.staging = true;
        caps
    }

    fn list_sessions(&self, _limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        Ok(Vec::new())
    }

    fn submit(&self, _turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        self.config.asked.push(AgentOperation::StartTurn);
        Err(SessionPortError::unsupported(
            "The visual fixture does not run Agent work.",
        ))
    }

    fn control(
        &self,
        _run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        if let SessionControlAction::SetControls {
            model,
            effort,
            mode,
        } = action
        {
            self.patch_state(|s| {
                if let Some(m) = model {
                    s.selected_model = Some(m);
                }
                if let Some(e) = effort {
                    s.selected_effort = Some(e);
                }
                if let Some(md) = mode {
                    s.selected_mode = Some(md);
                }
            });
            return Ok(DurableRun::default());
        }
        Err(SessionPortError::unsupported(
            "The visual fixture does not run Agent work.",
        ))
    }

    fn status(&self, _session_id: Option<&str>) -> SessionStatus {
        let state = self.state.lock().unwrap().clone();
        let previews: Vec<(String, String)> = self
            .previews
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let draft_override = self.draft_override.lock().unwrap().clone();
        SessionStatus {
            session_id: state.session.as_ref().map(|s| s.id.clone()),
            runtime_id: state.selected_runtime_id.clone(),
            runs_empty:state.projection.turns.is_empty()&&state.projection.messages.is_empty(),
            running: state.running_turn_id().is_some(),
            waiting_approval: !state.projection.approvals.is_empty(),
            waiting_question: !state.projection.questions.is_empty(),
            draft_override,
            reference_previews: previews,
            agent: Some(Box::new(state)),
            ..SessionStatus::default()
        }
    }

    fn sync_draft(&self, text: &str, mentions: &[PromptMention]) {
        let mut s = self.state.lock().unwrap();
        s.draft = text.to_owned();
        s.draft_mentions = mentions.to_vec();
    }

    fn read_display(
        &self,
        _session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        Ok(self.feed.read(after_revision))
    }

    fn subscribe_wake(&self, wake: WakeCb) -> Option<Box<dyn FnOnce() + Send>> {
        let id = self.next_listener.fetch_add(1, Ordering::SeqCst);
        self.listeners.lock().unwrap().push((id, wake));
        Some(Box::new(|| {}))
    }

    fn calls_return_at_once(&self) -> bool {
        true
    }

    fn workspace_root(&self) -> Option<String> {
        Some(self.config.root.clone())
    }

    fn command(&self, command: SessionCommand) -> Result<SessionCommandOutcome, SessionPortError> {
        match command {
            SessionCommand::Discover { .. } | SessionCommand::RefreshModelConnections => {
                self.discover();
                Ok(SessionCommandOutcome::Done)
            }
            SessionCommand::Prepare => {
                self.prepare_session();
                Ok(SessionCommandOutcome::Accepted(true))
            }
            SessionCommand::StartModelConnection { model } => {
                self.patch_state(|s| {
                    s.selected_model = Some(model);
                });
                Ok(SessionCommandOutcome::Done)
            }
            SessionCommand::StageFiles { files } => {
                self.config.asked.push(AgentOperation::StageReferences);
                let mut refs = Vec::new();
                let mut previews = Vec::new();
                for file in files {
                    let id = format!(
                        "error-{}",
                        self.next_ref.fetch_add(1, Ordering::SeqCst)
                    );
                    if file.mime.starts_with("image/") {
                        if let Some(path) = file.path.clone() {
                            previews.push((id.clone(), path));
                        } else if let Some(bytes) = file.bytes.as_ref() {
                            let encoded = base64::engine::general_purpose::STANDARD
                                .encode(bytes.as_slice());
                            previews
                                .push((id.clone(), format!("data:{};base64,{encoded}", file.mime)));
                        }
                    }
                    let mut error = ReferenceError::new(
                        "STAGE_FAILED",
                        "The visual fixture does not run Agent work.",
                    );
                    error.retryable = Some(true);
                    refs.push(DraftReference {
                        id,
                        kind: ReferenceKind::StagedAttachment,
                        status: ReferenceStatus::Error,
                        display_name: file.name,
                        mime: Some(file.mime),
                        size: Some(file.size),
                        error: Some(error),
                        ..DraftReference::default()
                    });
                }
                {
                    let mut guard = self.previews.lock().unwrap();
                    for (k, v) in previews {
                        guard.insert(k, v);
                    }
                }
                self.patch_state(|s| s.references.extend(refs));
                Ok(SessionCommandOutcome::Added(0))
            }
            SessionCommand::AddWorkspacePaths { paths } => {
                self.config
                    .asked
                    .push(AgentOperation::ResolveWorkspaceReferences);
                let mut added = 0usize;
                let mut refs = Vec::new();
                let mut previews = Vec::new();
                let root_path = Path::new(&self.config.root);
                for raw in paths {
                    let candidate = Path::new(&raw);
                    let rel = candidate
                        .strip_prefix(root_path)
                        .ok()
                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_else(|| raw.clone());
                    let display_name = Path::new(&rel)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&rel)
                        .to_owned();
                    let mime = po_client::features::chat_session::mime_for(&display_name);
                    let id = format!(
                        "fixture-ws-{}",
                        self.next_ref.fetch_add(1, Ordering::SeqCst)
                    );
                    if mime.starts_with("image/") {
                        previews.push((id.clone(), raw.clone()));
                    }
                    refs.push(DraftReference {
                        id,
                        kind: ReferenceKind::WorkspaceEntry,
                        status: ReferenceStatus::Error,
                        display_name,
                        relative_path: Some(rel),
                        mime: Some(mime.to_owned()),
                        error: Some(ReferenceError::new(
                            "RESOLVE_FAILED",
                            "The visual fixture does not run Agent work.",
                        )),
                        ..DraftReference::default()
                    });
                    added += 1;
                }
                {
                    let mut guard = self.previews.lock().unwrap();
                    for (k, v) in previews {
                        guard.insert(k, v);
                    }
                }
                self.patch_state(|s| s.references.extend(refs));
                Ok(SessionCommandOutcome::Added(added))
            }
            SessionCommand::AddPathText { text } => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return Ok(SessionCommandOutcome::Accepted(false));
                }
                let revision = self.draft_revision.fetch_add(1, Ordering::SeqCst) + 1;
                let (next_text, mentions) = {
                    let mut s = self.state.lock().unwrap();
                    if !s.draft.is_empty() && !s.draft.ends_with([' ', '\n']) {
                        s.draft.push(' ');
                    }
                    s.draft.push_str(trimmed);
                    (s.draft.clone(), s.draft_mentions.clone())
                };
                *self.draft_override.lock().unwrap() = Some(DraftOverride {
                    revision,
                    text: next_text,
                    mentions,
                });
                self.notify();
                Ok(SessionCommandOutcome::Accepted(true))
            }
            SessionCommand::RetryReference { .. } => {
                self.config.asked.push(AgentOperation::StageReferences);
                self.notify();
                Ok(SessionCommandOutcome::Done)
            }
            SessionCommand::RemoveReference { id } => {
                self.previews.lock().unwrap().remove(&id);
                self.patch_state(|s| s.references.retain(|r| r.id != id));
                Ok(SessionCommandOutcome::Done)
            }
            _ => Ok(SessionCommandOutcome::Done),
        }
    }
}

/// The lab's UI state, applied once the conversation shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct LabState {
    picker: bool,
    expand_command: bool,
    references: bool,
}

impl UnifiedChatConversation {
    fn fixture(config: FixtureConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let port = FixtureSessionPort::new(config);
        let handle = FixtureHandle(port.clone());
        let mut panel = Self::over_port(port, None, window, cx);
        panel.fixture_engine = Some(Rc::new(handle));
        panel
    }

    /// Tests and captures: the fixture handle behind this chat.
    pub(crate) fn fixture_handle(&self) -> Option<FixtureHandle> {
        self.fixture_engine
            .as_ref()?
            .downcast_ref::<FixtureHandle>()
            .cloned()
    }

    /// A panel over the recorded conversation (`populated`) or a fresh chat.
    pub(crate) fn visual_fixture(
        populated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let events = conversation();
        let models = models();
        #[cfg(feature = "dev-capture")]
        let (models, root) = {
            let mut models = models;
            let steps = std::env::var("PUPPYONE_CAPTURE_SCENARIO").unwrap_or_default();
            if steps.split(';').any(|step| step == "preset-fixture") {
                models[0]["displayName"] = json!("GPT-5.5");
            }
            let root = if steps.split(';').any(|step| step == "location-fixture") {
                crate::platform::paths::home_dir().join("code").join("puppyone").to_string_lossy().into_owned()
            } else {
                "/visual-reference-only".to_owned()
            };
            (models, root)
        };
        #[cfg(not(feature = "dev-capture"))]
        let root = "/visual-reference-only".into();
        Self::fixture(
            FixtureConfig {
                root,
                snapshot: populated
                    .then(|| snapshot(&events, &models, Some("Markdown editor review"))),
                fresh: snapshot(&events[..1], &models, None),
                models,
                ready: true,
                offline: None,
                managed: None,
                asked: AskedOps::default(),
            },
            window,
            cx,
        )
    }

    /// Tests: a fresh chat seeded with `prompt` (none when empty), over a
    /// runtime that is `ready`, still needs sign-in, or whose discovery fails
    /// `offline`; every operation it asked of the runtime.
    #[cfg(test)]
    pub(crate) fn seeded_fixture(
        ready: bool,
        offline: Option<&'static str>,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Self, AskedOps) {
        Self::seeded_fixture_at("/visual-reference-only", ready, offline, prompt, window, cx)
    }

    /// Tests: [`Self::seeded_fixture`] for a chat of the workspace at `root`.
    #[cfg(test)]
    pub(crate) fn seeded_fixture_at(
        root: &str,
        ready: bool,
        offline: Option<&'static str>,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Self, AskedOps) {
        let events = lab_conversation("chat-empty");
        let models = models();
        let asked = AskedOps::default();
        let mut panel = Self::fixture(
            FixtureConfig {
                root: root.to_owned(),
                snapshot: None,
                fresh: snapshot(&events[..1], &models, None),
                models,
                ready,
                offline,
                managed: None,
                asked: asked.clone(),
            },
            window,
            cx,
        );
        let trimmed = crate::text::trim(prompt);
        if !trimmed.is_empty() {
            panel.session.set_draft(trimmed.to_owned());
            panel.setup.seed_armed = true;
        }
        (panel, asked)
    }

    /// Tests: a fresh chat over a runtime that routes through PuppyOne
    /// compute (`managed_inspection`); every operation it asked of the
    /// runtime.
    #[cfg(test)]
    pub(crate) fn managed_fixture(
        available: SharedBool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Self, AskedOps) {
        let events = lab_conversation("chat-empty");
        let models = json!([{
            "id": "test-model", "model": "mc_paid/test-model", "connectionId": "mc_paid",
            "displayName": "Test model", "description": "PuppyOne", "isDefault": true,
        }]);
        let mut fresh = snapshot(&events[..1], &models, None);
        fresh["capabilities"]["modelConnections"] = json!(true);
        let asked = AskedOps::default();
        let panel = Self::fixture(
            FixtureConfig {
                root: "/visual-reference-only".into(),
                snapshot: None,
                fresh,
                models,
                ready: true,
                offline: None,
                managed: Some(available),
                asked: asked.clone(),
            },
            window,
            cx,
        );
        (panel, asked)
    }

    /// The pixel lab's chat `scenario` (`tools/workbench-scenarios.json`).
    pub(crate) fn lab_fixture(scenario: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let models = lab_models(scenario);
        let events = lab_conversation(scenario);
        let mut panel = Self::fixture(
            FixtureConfig {
                root: "/visual-reference-only".into(),
                snapshot: Some(snapshot(&events, &models, Some("Codex"))),
                fresh: snapshot(&events[..1], &models, None),
                models,
                ready: true,
                offline: None,
                managed: None,
                asked: AskedOps::default(),
            },
            window,
            cx,
        );
        panel.setup.lab = Some(LabState {
            picker: scenario == "chat-picker",
            expand_command: scenario == "chat-tool-expanded",
            references: scenario == "chat-references",
        });
        panel
    }

    /// Applies the lab's UI state once its conversation is attached.
    pub(super) fn apply_lab_state(&mut self, cx: &mut Context<Self>) {
        let Some((lab, handle)) = self.setup.lab.clone().zip(self.fixture_handle()) else {
            return;
        };
        let state = handle.snapshot();
        if state.session.is_none() {
            return;
        }
        if lab.picker {
            self.pickers
                .update(cx, |p, cx| p.lab_open(AgentSessionControlId::Model, cx));
        }
        if lab.expand_command && !self.transcript.update(cx, |t, cx| t.lab_expand_command(cx)) {
            return;
        }
        if lab.references {
            let mentions: Vec<PromptMention> = serde_json::from_value(
                json!([{ "referenceId": "ref-file", "start": 0, "end": 10 }]),
            )
            .unwrap_or_default();
            let references: Vec<DraftReference> = serde_json::from_value(json!([
                { "id": "ref-image", "kind": "staged-attachment", "token": "lab", "displayName": "screenshot.png", "mime": "image/png", "size": 256, "status": "ready" },
                { "id": "ref-file", "kind": "workspace-entry", "entryType": "file", "relativePath": "README.md", "displayName": "README.md", "status": "ready" },
            ]))
            .unwrap_or_default();
            handle.set_lab_references(references);
            self.session
                .set_draft_document("@README.md ".into(), mentions);
        }
        self.setup.lab = None;
        cx.notify();
    }

    /// Dev captures (`chat-sync-fixture:<variant>`): rich Slack conversation
    /// variants (`on`, `off`, `kyoto-approval`, `kyoto-threads`, `kyoto-off`,
    /// `kyoto-long`).
    pub(crate) fn visual_fixture_chat_sync_variant(
        variant: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        use crate::agent::contract::session_port::{
            AgentSessionPort, DisplayRead, DurableRun, DurableRunState, DurableToolCall,
            MachineCapabilities, RunEvent, RunSessions, RunSource, SessionControlAction,
            SessionPortError, SessionStatus, SessionSummary, SessionVisibility, SubmitTurn,
        };
        use crate::features::chat_session::{
            ChatMessageOrigin, ChatSyncState, UnifiedSessionController,
        };
        use std::cell::Cell;
        use std::collections::HashMap;
        use std::sync::Arc;

        let variant = variant.to_owned();
        let initial_synced = !matches!(variant.as_str(), "off" | "kyoto-off");
        let channel_name: String = match variant.as_str() {
            "kyoto-approval" | "kyoto-threads" | "kyoto-off" => "#kyoto-trip".into(),
            "kyoto-long" => "#kyoto-spring-2026-family-itinerary-planning-channel".into(),
            _ => "#launch".into(),
        };
        let runs: Vec<DurableRun> = match variant.as_str() {
            "kyoto-approval" => vec![
                DurableRun {
                    id: "run-slack-1".into(),
                    session_id: "sess-kyoto-3".into(),
                    request_id: "req-slack-1".into(),
                    prompt: "[Slack · #kyoto-trip · 小林]\n把第三天改成岚山，再看看嵯峨野小火车要不要预约"
                        .into(),
                    state: DurableRunState::Succeeded,
                    sequence: 2,
                    assistant_text: "改好了：竹林 → 天龙寺 → 渡月桥。小火车旺季要提前一个月在网上订。"
                        .into(),
                    created_at: "2026-12-08T00:00:00Z".into(),
                    updated_at: "2026-12-08T00:01:00Z".into(),
                    sender_id: Some("user-lin".into()),
                    sender_name: Some("小林".into()),
                    visibility: SessionVisibility::Project,
                    ..Default::default()
                },
                DurableRun {
                    id: "run-slack-2".into(),
                    session_id: "sess-kyoto-3".into(),
                    request_id: "req-slack-2".into(),
                    prompt: "[Slack · #kyoto-trip · 阿杰]\n酒店也换到岚山附近吧".into(),
                    state: DurableRunState::WaitingApproval,
                    sequence: 4,
                    tools: vec![DurableToolCall {
                        call_id: "call-rm-1".into(),
                        name: "要删掉 旧酒店.md".into(),
                        input: json!({"path": "旧酒店.md"}),
                        state: "waiting".into(),
                        output_text: String::new(),
                        media: Vec::new(),
                        is_error: false,
                        text_offset: None,
                        origin: None,
                    }],
                    created_at: "2026-12-08T00:02:00Z".into(),
                    updated_at: "2026-12-08T00:02:30Z".into(),
                    sender_id: Some("user-lin".into()),
                    sender_name: Some("小林".into()),
                    visibility: SessionVisibility::Project,
                    ..Default::default()
                },
            ],
            "kyoto-threads" | "kyoto-off" | "kyoto-long" => vec![
                DurableRun {
                    id: "run-slack-3".into(),
                    session_id: "sess-kyoto-1".into(),
                    request_id: "req-slack-3".into(),
                    prompt: "[Slack · #kyoto-trip · 阿杰]\n小火车帮我订第三天上午的，4 个人".into(),
                    state: DurableRunState::Succeeded,
                    sequence: 2,
                    assistant_text: "第三天上午有两班还有 4 个连座：9:02 和 10:02。订哪一班？".into(),
                    created_at: "2026-12-08T00:00:00Z".into(),
                    updated_at: "2026-12-08T00:01:00Z".into(),
                    sender_id: Some("user-lin".into()),
                    sender_name: Some("小林".into()),
                    visibility: SessionVisibility::Project,
                    ..Default::default()
                },
                DurableRun {
                    id: "run-slack-4".into(),
                    session_id: "sess-kyoto-1".into(),
                    request_id: "req-slack-4".into(),
                    prompt: "[Slack · #kyoto-trip · 小雨]\n10:02 吧，早上去竹林".into(),
                    state: DurableRunState::Succeeded,
                    sequence: 4,
                    assistant_text: "好的，已记下 10:02 这班，出发前先逛竹林小径。".into(),
                    created_at: "2026-12-08T00:02:00Z".into(),
                    updated_at: "2026-12-08T00:03:00Z".into(),
                    sender_id: Some("user-lin".into()),
                    sender_name: Some("小林".into()),
                    visibility: SessionVisibility::Project,
                    ..Default::default()
                },
            ],
            _ => vec![DurableRun {
                id: "run-slack-1".into(),
                session_id: "sess-slack-1".into(),
                request_id: "req-slack-1".into(),
                prompt: "[Slack · #launch · Alex]\nUpdate pricing.md to $29".into(),
                state: DurableRunState::Succeeded,
                sequence: 2,
                assistant_text: "Updated `pricing.md` monthly price to $29.".into(),
                created_at: "2026-12-08T00:00:00Z".into(),
                updated_at: "2026-12-08T00:01:00Z".into(),
                sender_id: Some("user-alex".into()),
                sender_name: Some("Alex".into()),
                visibility: SessionVisibility::Project,
                ..Default::default()
            }],
        };
        let session_id = runs
            .first()
            .map(|r| r.session_id.clone())
            .unwrap_or_else(|| "sess-slack-1".into());
        let origin_entries: Vec<(String, String)> = match variant.as_str() {
            "kyoto-approval" => vec![
                ("run-slack-1".into(), "小林".into()),
                ("run-slack-2".into(), "阿杰".into()),
            ],
            "kyoto-threads" | "kyoto-off" | "kyoto-long" => vec![
                ("run-slack-3".into(), "阿杰".into()),
                ("run-slack-4".into(), "小雨".into()),
            ],
            _ => vec![("run-slack-1".into(), "Alex".into())],
        };

        struct ChatSyncLabPort {
            sessions: RunSessions,
            runs: Vec<DurableRun>,
        }
        impl AgentSessionPort for ChatSyncLabPort {
            fn capabilities(&self) -> MachineCapabilities {
                MachineCapabilities::cloud_computer(Vec::new())
            }
            fn list_sessions(
                &self,
                _limit: usize,
            ) -> Result<Vec<SessionSummary>, SessionPortError> {
                Ok(Vec::new())
            }
            fn submit(&self, _turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
                Err(SessionPortError::unsupported("lab fixture"))
            }
            fn control(
                &self,
                _run_id: &str,
                _action: SessionControlAction,
            ) -> Result<DurableRun, SessionPortError> {
                Err(SessionPortError::unsupported("lab fixture"))
            }
            fn status(&self, session_id: Option<&str>) -> SessionStatus {
                self.sessions.status(session_id)
            }
            fn read_display(
                &self,
                session_id: Option<&str>,
                after_revision: u64,
            ) -> Result<DisplayRead, SessionPortError> {
                self.sessions.read_display(self, session_id, after_revision)
            }
        }
        impl RunSource for ChatSyncLabPort {
            fn get_runs(&self, _session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
                Ok(self.runs.clone())
            }
            fn poll_events(
                &self,
                _run_id: &str,
                _after_seq: u64,
            ) -> Result<Vec<RunEvent>, SessionPortError> {
                Ok(Vec::new())
            }
        }

        let (wake, rx) = po_contracts::wake::Wake::channel();
        let controller = UnifiedSessionController::new(
            Arc::new(ChatSyncLabPort {
                sessions: RunSessions::new(Some("user-lin".into())),
                runs,
            }),
            Some(session_id),
            Some("user-lin".into()),
            wake,
        );
        let mut conv = Self::new(controller, rx, None, window, cx);
        let synced_flag = Rc::new(Cell::new(initial_synced));
        let flag_read = synced_flag.clone();
        let provider = Rc::new(move |_sid: &str, _cx: &gpui::App| {
            let sync = Some(ChatSyncState {
                project_id: "project-a".into(),
                platform_wire: "slack".into(),
                app_name: "Slack".into(),
                logo_asset: "integrations/slack.png",
                logo_fills: false,
                chat_name: channel_name.clone(),
                synced: flag_read.get(),
                active: true,
                can_toggle: true,
                can_approve_in_chat: true,
            });
            let mut origins = HashMap::new();
            for (run_id, asker) in &origin_entries {
                origins.insert(
                    run_id.clone(),
                    ChatMessageOrigin {
                        platform_wire: "slack".into(),
                        app_name: "Slack".into(),
                        logo_asset: "integrations/slack.png",
                        logo_fills: false,
                        asker_label: asker.clone(),
                        chat_name: channel_name.clone(),
                    },
                );
            }
            (sync, origins)
        });
        let weak = cx.weak_entity();
        let on_toggle = Rc::new(
            move |_sid: &str, next: bool, window: &mut Window, cx: &mut gpui::App| {
                synced_flag.set(next);
                let _ = weak.update(cx, |s, cx| s.refresh_chat_sync(window, cx));
            },
        );
        conv.set_chat_sync_hooks(provider, on_toggle, window, cx);
        conv
    }
}
