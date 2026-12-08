//! `cloudAgentProjection.ts`: hosted runs as the shared Agent display, so
//! the hosted chat renders through the same transcript, approval dock and
//! composer as a local one.
use crate::agent::contract::display_types::AgentDisplay;
use crate::agent::contract::dto::AgentProjection;
use crate::workspace::cloud::agent::{Run, Tool};
use serde_json::{Value, json};

/// `terminalState(run)`.
fn terminal_state(run: &Run) -> Option<&'static str> {
    match run.state.as_str() {
        "succeeded" => Some("completed"),
        "stopped" => Some("interrupted"),
        "failed" => Some("failed"),
        _ => None,
    }
}

/// `runPhase(run)`.
fn run_phase(run: Option<&Run>) -> &'static str {
    match run {
        Some(run) if run.state == "waiting_approval" => "waiting",
        Some(run) if run.active() => "running",
        _ => "ready",
    }
}

/// `presentationState(run)`.
fn presentation_state(run: Option<&Run>) -> &'static str {
    let Some(run) = run else {
        return "idle";
    };
    if run.state == "outcome_unknown" {
        return "outcome-unknown";
    }
    if run.active() {
        return "running";
    }
    terminal_state(run).unwrap_or("idle")
}

/// `toolKind(tool)`.
fn tool_kind(tool: &Tool) -> &'static str {
    match tool.name.as_str() {
        "bash" => "command",
        "write" | "edit" => "file-change",
        _ => "tool",
    }
}

/// `toolOutput(tool)`.
fn tool_output(tool: &Tool) -> String {
    let text: Vec<&str> = tool
        .result
        .iter()
        .flat_map(|result| result.content.iter())
        .filter(|part| part["type"] == "text")
        .map(|part| part["text"].as_str().unwrap_or_default())
        .collect();
    let text = text.join("\n");
    if text.is_empty() && tool.state == "rejected" {
        return "You declined this tool call. The Agent can continue with another approach.".into();
    }
    text
}

/// Extracts inline image media blocks returned by a Cloud tool call
/// (`{ type: "image", mimeType | mime_type, data }`) so desktop clients can
/// render tool screenshots without dropping binary content.
fn tool_media(tool: &Tool) -> Vec<Value> {
    tool.result
        .iter()
        .flat_map(|result| result.content.iter())
        .filter(|part| part["type"].as_str() == Some("image"))
        .filter_map(|part| {
            let raw_data = part["data"]
                .as_str()
                .or_else(|| part["dataBase64"].as_str())
                .or_else(|| part["data_base64"].as_str())?
                .trim();
            if raw_data.is_empty() {
                return None;
            }
            let (inferred_mime, data_base64) = if let Some(rest) = raw_data.strip_prefix("data:")
                && let Some((header, body)) = rest.split_once(";base64,")
            {
                (Some(header), body.trim())
            } else {
                (None, raw_data)
            };
            let mime_type = part["mimeType"]
                .as_str()
                .or_else(|| part["mime_type"].as_str())
                .or(inferred_mime)
                .unwrap_or("image/png")
                .trim();
            if !mime_type.to_ascii_lowercase().starts_with("image/") || data_base64.is_empty() {
                return None;
            }
            let alt = part["alt"]
                .as_str()
                .or_else(|| part["name"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            Some(json!({
                "mimeType": mime_type,
                "dataBase64": data_base64,
                "alt": alt,
            }))
        })
        .collect()
}

/// `toolStatus(tool)`.
fn tool_status(tool: &Tool) -> &'static str {
    match tool.state.as_str() {
        "completed" => match &tool.result {
            Some(result) if result.is_error => {
                let code = result
                    .details
                    .as_ref()
                    .and_then(|d| d["code"].as_str())
                    .unwrap_or_default();
                if matches!(
                    code,
                    "tool_permission_denied" | "tool_approval_denied" | "tool_unavailable"
                ) {
                    "blocked"
                } else {
                    "failed"
                }
            }
            _ => "completed",
        },
        "rejected" => "cancelled",
        "waiting" => "waiting-for-user",
        _ => "running",
    }
}

/// `projectCloudAgentRuns(runs)`.
#[cfg(test)]
pub fn project_cloud_agent_runs(runs: &[Run]) -> AgentProjection {
    project_cloud_agent_runs_with_context(runs, None, false)
}

/// Projects hosted runs into the shared Agent display, optionally attaching
/// per-message speaker identity when the conversation is a shared team channel
/// or contains messages from multiple teammates.
pub fn project_cloud_agent_runs_with_context(
    runs: &[Run],
    current_user: Option<&str>,
    shared: bool,
) -> AgentProjection {
    let mut messages = Vec::new();
    let mut activities = Vec::new();
    let mut approvals = Vec::new();
    let mut turns = Vec::new();
    let current = runs.last();
    let active = current.is_some_and(Run::active);
    let distinct_senders = {
        let mut seen = std::collections::HashSet::new();
        for run in runs {
            if let Some(uid) = run.user_id.as_deref().filter(|s| !s.is_empty()) {
                seen.insert(uid);
            }
        }
        seen.len()
    };
    let show_senders = shared || runs.iter().any(Run::is_shared) || distinct_senders > 1;
    let mut prev_sender: Option<&str> = None;
    for (index, run) in runs.iter().enumerate() {
        let sequence = index as u64 * 1000;
        let updated = sequence + run.sequence;
        let is_self = current_user
            .filter(|me| !me.is_empty())
            .and_then(|me| run.user_id.as_deref().map(|uid| uid == me));
        let resolved_name = run
            .sender_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                if is_self == Some(true) {
                    Some("You".into())
                } else {
                    run.user_id
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|uid| uid.chars().take(8).collect())
                }
            });
        let sender_name = if show_senders {
            resolved_name.clone()
        } else {
            None
        };
        let sender_id = if show_senders {
            run.user_id.clone()
        } else {
            None
        };
        let sender_is_self = if show_senders { is_self } else { None };
        let run_uid = run.user_id.as_deref().filter(|s| !s.is_empty());
        let handoff_by = if index > 0
            && let (Some(prev), Some(curr)) = (prev_sender, run_uid)
            && prev != curr
        {
            resolved_name.clone()
        } else {
            None
        };
        if run_uid.is_some() {
            prev_sender = run_uid;
        }
        let user_created_at_ms = crate::clock::date_parse(&run.created_at);
        let assistant_created_at_ms =
            crate::clock::date_parse(&run.updated_at).or(user_created_at_ms);
        let mut part_ids = vec![format!("{}:user", run.id)];
        messages.push(json!({
            "turnId": run.id, "itemId": null, "updatedSequence": updated,
            "id": format!("{}:user", run.id), "role": "user", "submissionId": run.request_id,
            "senderId": sender_id, "senderName": sender_name, "senderIsSelf": sender_is_self,
            "handoffBy": handoff_by, "createdAtMs": user_created_at_ms,
            "text": run.prompt, "streaming": false, "terminalState": null, "sequence": sequence + 1,
        }));
        for (tool_index, tool) in run.tools.iter().flatten().enumerate() {
            let mut detail = if tool.input.is_object() {
                tool.input.clone()
            } else {
                json!({})
            };
            detail["tool"] = Value::from(tool.name.as_str());
            let at = sequence + 2 + tool_index as u64;
            let media = tool_media(tool);
            part_ids.push(format!("{}:{}", run.id, tool.call_id));
            activities.push(json!({
                "turnId": run.id, "itemId": null, "updatedSequence": updated,
                "id": format!("{}:{}", run.id, tool.call_id), "kind": tool_kind(tool),
                "label": tool.name, "status": tool_status(tool), "detail": detail,
                "output": tool_output(tool), "media": media, "sequence": at,
            }));
            if Some(&run.id) == current.map(|c| &c.id) && run.active() && tool.state == "waiting" {
                approvals.push(json!({
                    "requestId": tool.call_id, "turnId": run.id, "itemId": tool.call_id,
                    "kind": if tool.name == "bash" { "command" } else { "file-change" },
                    "title": tool.name,
                    "command": tool.input["command"].as_str(),
                    "cwd": null, "commandActions": [], "networkApprovalContext": null,
                    "grantRoot": tool.input["path"].as_str(),
                    "policyChangeRequested": false, "reason": null,
                    "availableDecisions": ["accept", "decline"], "sequence": at,
                }));
            }
        }
        // `addReply`.
        if let Some(text) = run.snapshot.text.as_deref().filter(|t| !t.is_empty()) {
            part_ids.push(format!("{}:assistant", run.id));
            messages.push(json!({
                "turnId": run.id, "itemId": null, "updatedSequence": updated,
                "id": format!("{}:assistant", run.id), "role": "assistant", "text": text,
                "streaming": run.active(), "terminalState": terminal_state(run),
                "createdAtMs": assistant_created_at_ms,
                "sequence": sequence + 999,
            }));
        }
        // Each run is a turn, listed with how it went.
        let status = if run.state == "outcome_unknown" {
            "outcome-unknown"
        } else if run.active() {
            "running"
        } else {
            terminal_state(run).unwrap_or("completed")
        };
        turns.push(json!({
            "id": run.id,
            "status": status,
            "startedAtSequence": sequence,
            "completedAtSequence": (!run.active()).then_some(sequence + 999),
            "partIds": part_ids,
        }));
    }
    let full = runs.len() == 100;
    let value = json!({
        "schemaVersion": 1,
        "sessionState": if current.is_some() { "active" } else { "empty" },
        "lastSequence": runs.iter().map(|run| run.sequence).sum::<u64>(),
        "history": { "coverage": if full { "partial" } else { "complete" }, "reason": if full { Value::from("read-limit") } else { Value::Null } },
        "displayWindow": { "truncated": full },
        "missingRanges": [],
        "messages": messages,
        "activities": activities,
        "approvals": approvals,
        "questions": [], "turns": turns, "parts": [], "rows": [],
        "connectionStatus": null,
        "runningTurnId": if active { current.map(|run| Value::from(run.id.as_str())).unwrap_or(Value::Null) } else { Value::Null },
        "terminalState": current.and_then(terminal_state),
        "usage": null,
        "presentation": {
            "phase": run_phase(current),
            "terminalState": presentation_state(current),
            "pendingPrompt": null,
            "submitting": false,
            "stopping": current.is_some_and(|run| run.stop_requested),
        },
    });
    let display =
        AgentDisplay::from_value(&value).expect("the hosted projection has every collection");
    AgentProjection::project(&display, None).expect("the hosted projection reads as a display")
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    /// `cloudAgentProjection`: a tool's own error is the tool's status, never
    /// the Run's: denied tools read as blocked, failed ones as failed, declined
    /// ones as cancelled, whether the Run still runs or has succeeded.
    #[test]
    fn tool_errors_stay_on_their_tools_while_the_run_runs_or_succeeds() {
        for state in ["running", "succeeded"] {
            let run: Run = serde_json::from_value(json!({
                "id": "run", "project_id": "p", "agent_id": "a", "session_id": "s", "request_id": "r",
                "prompt": "Read files", "state": state, "sequence": 1, "stop_requested": false,
                "snapshot": {"text": "Continuing"}, "publication": null,
                "created_at": "2026-10-10T00:00:00Z", "updated_at": "2026-10-10T00:00:00Z",
                "tools": [
                    {"call_id": "denied", "name": "write", "input": {"path": "/recovery/test"}, "state": "completed",
                     "result": {"isError": true, "details": {"code": "tool_permission_denied", "recoverable": true},
                                "content": [{"type": "text", "text": "Permission denied"}]}},
                    {"call_id": "failed", "name": "bash", "input": {"command": "false"}, "state": "completed",
                     "result": {"isError": true, "content": [{"type": "text", "text": "Exit code 1"}]}},
                    {"call_id": "declined", "name": "bash", "input": {"command": "touch nope"}, "state": "rejected"},
                    {"call_id": "good", "name": "read", "input": {"path": "file.md"}, "state": "completed",
                     "result": {"content": []}}
                ]
            }))
            .unwrap();
            let projection = project_cloud_agent_runs(&[run]);
            let statuses: Vec<&str> = projection
                .activities
                .iter()
                .map(|a| a.status.as_str())
                .collect();
            assert_eq!(
                statuses,
                ["blocked", "failed", "cancelled", "completed"],
                "{state}"
            );
            assert_eq!(projection.activities[0].output, "Permission denied");
            assert!(projection.activities[2].output.contains("declined"));
            let presentation = projection.presentation.as_ref().unwrap();
            let turn = &projection.turns[0];
            assert_eq!(turn.id, "run");
            assert_eq!(turn.part_ids.len(), 6, "prompt, four tools, reply");
            if state == "succeeded" {
                assert_eq!(presentation.terminal_state, "completed");
                assert_eq!(projection.running_turn_id, None);
                assert_eq!(turn.status, "completed");
            } else {
                assert_eq!(presentation.terminal_state, "running");
                assert_eq!(projection.running_turn_id.as_deref(), Some("run"));
                assert_eq!(turn.status, "running");
            }
        }
    }

    #[test]
    fn shared_team_channel_projects_sender_names_and_self_vs_teammate_flags() {
        let alice: Run = serde_json::from_value(json!({
            "id": "run-1", "project_id": "p", "agent_id": "a", "session_id": "s", "request_id": "req-1",
            "user_id": "user-alice", "sender_name": "Alice", "session_visibility": "project",
            "prompt": "Check API latency", "state": "succeeded", "sequence": 2, "stop_requested": false,
            "snapshot": {"text": "Latency looks healthy."}, "publication": null,
            "created_at": "2026-12-02T05:00:00Z", "updated_at": "2026-12-02T05:00:01Z"
        }))
        .unwrap();
        let bob: Run = serde_json::from_value(json!({
            "id": "run-2", "project_id": "p", "agent_id": "a", "session_id": "s", "request_id": "req-2",
            "user_id": "user-bob", "sender_name": "Bob", "session_visibility": "project",
            "prompt": "Now check error rate", "state": "running", "sequence": 1, "stop_requested": false,
            "snapshot": {"text": ""}, "publication": null,
            "created_at": "2026-12-02T05:01:00Z", "updated_at": "2026-12-02T05:01:01Z"
        }))
        .unwrap();

        let projection =
            project_cloud_agent_runs_with_context(&[alice.clone(), bob], Some("user-bob"), true);
        let user_msgs: Vec<_> = projection
            .messages
            .iter()
            .filter(|m| m.role == "user")
            .collect();
        assert_eq!(user_msgs.len(), 2);
        assert_eq!(user_msgs[0].sender_name.as_deref(), Some("Alice"));
        assert_eq!(user_msgs[0].sender_is_self, Some(false));
        assert_eq!(user_msgs[0].handoff_by, None);
        assert_eq!(user_msgs[1].sender_name.as_deref(), Some("Bob"));
        assert_eq!(user_msgs[1].sender_is_self, Some(true));
        assert_eq!(
            user_msgs[1].handoff_by.as_deref(),
            Some("Bob"),
            "switching sender from Alice to Bob emits a handoff notice"
        );

        // Private single-user session omits sender badges completely.
        let mut private = alice;
        private.session_visibility = Some("private".into());
        let private_proj =
            project_cloud_agent_runs_with_context(&[private], Some("user-alice"), false);
        assert_eq!(private_proj.messages[0].sender_name, None);
        assert_eq!(private_proj.messages[0].sender_is_self, None);
        assert_eq!(private_proj.messages[0].handoff_by, None);
    }

    #[test]
    fn tool_output_image_blocks_are_preserved_on_projected_activities() {
        let run: Run = serde_json::from_value(json!({
            "id": "run-img", "project_id": "p", "agent_id": "a", "session_id": "s", "request_id": "r",
            "prompt": "Capture screenshot", "state": "succeeded", "sequence": 3, "stop_requested": false,
            "snapshot": {"text": "Done"}, "publication": null,
            "created_at": "2026-12-04T00:00:00Z", "updated_at": "2026-12-04T00:00:02Z",
            "tools": [
                {
                    "call_id": "shot-1",
                    "name": "screenshot",
                    "input": {"path": "docs/preview.png"},
                    "state": "completed",
                    "result": {
                        "content": [
                            {"type": "text", "text": "Captured 1280x720"},
                            {"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo=", "alt": "Preview"},
                            {"type": "image", "data": "data:image/jpeg;base64,/9j/4AAQ"}
                        ]
                    }
                }
            ]
        }))
        .unwrap();

        let projection = project_cloud_agent_runs(&[run]);
        assert_eq!(projection.activities.len(), 1);
        let activity = &projection.activities[0];
        assert_eq!(activity.output, "Captured 1280x720");
        assert_eq!(activity.media.len(), 2);
        assert_eq!(activity.media[0].mime_type, "image/png");
        assert_eq!(activity.media[0].data_base64, "iVBORw0KGgo=");
        assert_eq!(activity.media[0].alt.as_deref(), Some("Preview"));
        assert_eq!(activity.media[1].mime_type, "image/jpeg");
        assert_eq!(activity.media[1].data_base64, "/9j/4AAQ");

        let part = crate::agent::contract::dto::Part::of_activity(activity);
        assert_eq!(part.media.len(), 2);
        assert_eq!(part.media[0].mime_type, "image/png");
    }
}
