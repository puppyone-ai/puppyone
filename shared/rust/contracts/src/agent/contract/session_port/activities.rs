//! The native display has one activity collection. Only actual calls enter
//! the tool lifecycle. The same conversion is used on subscription and resume.
use super::{DurableActivity, DurableToolCall, ToolOrigin, stream::offsets_for_turn};
use crate::agent::contract::{activity_semantics::is_tool_activity, dto::AgentProjection};
use serde_json::json;

pub fn turn_activities(
    projection: &AgentProjection,
    in_turn: &dyn Fn(Option<&str>) -> bool,
) -> (Vec<DurableToolCall>, Vec<DurableActivity>) {
    let offset_before = offsets_for_turn(projection, in_turn);
    let mut tools = Vec::new();
    let mut activities = Vec::new();
    for a in projection
        .activities
        .iter()
        .filter(|a| in_turn(a.turn_id.as_deref()))
    {
        let offset = offset_before(a.sequence);
        if !is_tool_activity(a.as_ref()) {
            activities.push(DurableActivity {
                activity: (**a).clone(),
                text_offset: offset,
            });
            continue;
        }
        tools.push(DurableToolCall {
            call_id: a.item_id.clone().unwrap_or_else(|| a.id.clone()),
            name: a.label.clone(),
            input: json!(a.detail),
            state: match a.status.as_str() {
                "running" | "in-progress" => "executing",
                "cancelled" | "canceled" => "rejected",
                "completed" | "succeeded" => "completed",
                "queued" | "pending" => "pending",
                "waiting-for-user" | "blocked" => "blocked",
                "failed" | "error" => "failed",
                "interrupted" => "interrupted",
                _ => "unknown",
            }
            .into(),
            output_text: a.output.clone(),
            media: a.media.clone(),
            is_error: matches!(a.status.as_str(), "failed" | "error"),
            text_offset: Some(offset),
            origin: Some(Box::new(ToolOrigin {
                kind: a.kind.clone(),
                label_code: a.label_code.clone(),
                sequence: a.sequence,
                created_at_ms: a.created_at_ms,
                approval: None,
            })),
        });
    }
    // Channel 1 answers requests by call_id. A standalone permission keeps
    // that address but must never acquire its own execution or success row.
    for a in projection
        .approvals
        .iter()
        .filter(|a| in_turn(Some(&a.turn_id)))
    {
        if let Some(tool) = tools.iter_mut().find(|t| t.call_id == a.request_id) {
            tool.state = "waiting".into();
            if let Some(origin) = &mut tool.origin {
                origin.approval = Some((**a).clone());
            }
        } else {
            tools.push(DurableToolCall {
                call_id: a.request_id.clone(),
                name: a.title.clone(),
                input: json!({"command": a.command, "path": a.grant_root}),
                state: "waiting".into(),
                text_offset: Some(offset_before(a.sequence)),
                origin: Some(Box::new(ToolOrigin {
                    kind: "permission".into(),
                    sequence: a.sequence,
                    approval: Some((**a).clone()),
                    ..Default::default()
                })),
                ..Default::default()
            });
        }
    }
    (tools, activities)
}
