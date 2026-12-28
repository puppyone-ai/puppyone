//! `transcript/display-projection.mjs`: the canonical typed-part timeline
//! (turns, parts, rows) every event revises after the legacy collections.
use super::content_readers::{activity_id, pick_safe_activity_detail, read_provider_message};
use super::provider_activity_policy::{classify_provider_activity, is_transcript_activity};
use super::provider_notice_policy::{
    is_non_diagnostic_provider_status_message, legacy_provider_connection_update,
    provider_activity_identity,
};
use super::transcript_indexes::{Projection, entry, revise};
use super::turn_lifecycle::agent_turn_terminal_state;
use super::turn_timing::{parse_agent_event_time, read_agent_turn_duration_ms};
use crate::agent::contract::display_types::Entry;
use crate::agent::contract::dto::{EventPayload, TurnTerminalPayload};
use crate::agent::contract::js::{self, Obj};
use crate::agent::contract::types::AgentEventView;
use crate::text;
use serde_json::{Map, Value};

/// `options` of the projection: hydration reads legacy connection warnings
/// as connection state.
#[derive(Clone, Copy, Default)]
pub struct ProjectionOptions {
    pub legacy_provider_connection_warnings: bool,
}

fn payload_restored(event: &Value, typed: Option<&EventPayload>) -> bool {
    match typed {
        Some(EventPayload::TurnStarted(p)) => p.restored,
        Some(
            EventPayload::TurnCompleted(p)
            | EventPayload::TurnFailed(p)
            | EventPayload::TurnInterrupted(p),
        ) => p.restored,
        Some(EventPayload::UserMessage(p)) => p.restored,
        Some(EventPayload::AssistantDelta(p) | EventPayload::AssistantCompleted(p)) => p.restored,
        Some(EventPayload::ReasoningSummaryDelta(p)) => p.restored,
        _ => js::truthy_opt(event.field("restored")),
    }
}

/// `projectTypedPart(projection, event, typed, options)`.
pub fn project_typed_part(
    projection: &mut Projection,
    event: &Value,
    typed: Option<&EventPayload>,
    options: ProjectionOptions,
) {
    if matches!(typed, Some(EventPayload::ProviderConnectionUpdated(_))) {
        return;
    }
    let auxiliary = matches!(typed, Some(EventPayload::ProviderNotification(_)))
        || (matches!(typed, Some(EventPayload::ProviderActivity(_)))
            && !is_transcript_activity(&classify_provider_activity(event)));
    let turn = if auxiliary {
        None
    } else {
        update_turn(projection, event, typed)
    };
    let Some(part) = part_for_event(projection, event, typed, options) else {
        return;
    };
    let (d, indexes) = projection.split();
    let id = js::str_or_empty(part.get("id")).to_string();
    let existing_index = indexes.parts.get(&id).copied();
    let sequence = existing_index
        .and_then(|i| d.parts[i].get("sequence").cloned())
        .or_else(|| part.get("sequence").cloned())
        .unwrap_or(Value::Null);
    let mut projected = Obj::from(&part)
        .set("sequence", sequence)
        .set("updatedSequence", event.sequence())
        .build();
    stamp_part_timing(
        &mut projected,
        existing_index.and_then(|i| d.parts.get(i)),
        event,
        typed,
    );
    let projected = entry(projected);
    match existing_index {
        Some(index) => d.parts[index] = projected.clone(),
        None => {
            indexes.parts.insert(id.clone(), d.parts.len());
            d.parts.push(projected.clone());
        }
    }
    if let Some(turn) = turn {
        let includes = turn
            .get("partIds")
            .and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().any(|p| p.as_str() == Some(id.as_str())));
        if !includes {
            let turn_id = js::str_or_empty(turn.get("id"));
            if let Some(turn_index) = indexes.turns.get(turn_id).copied() {
                d.turns[turn_index] = revise(&turn, |t| {
                    let mut ids = t
                        .get("partIds")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    ids.push(Value::from(id.as_str()));
                    t.insert("partIds".into(), Value::Array(ids));
                });
            }
        }
    }
    // Usage is session metadata, not visible transcript content. Keep the typed
    // part for consumers that need it, but never allocate virtual-list geometry.
    let kind = projected.get("kind").cloned().unwrap_or(Value::Null);
    if kind == "usage" || !is_transcript_activity(&projected) {
        return;
    }
    let row_id = format!("row:{id}");
    let row_index = indexes.rows.get(&row_id).copied();
    let row_sequence = row_index
        .and_then(|i| d.rows[i].get("sequence").cloned())
        .or_else(|| projected.get("sequence").cloned())
        .unwrap_or(Value::Null);
    let row = entry(
        Obj::new()
            .set("id", row_id.clone())
            .set("partId", id)
            .set(
                "turnId",
                projected.get("turnId").cloned().unwrap_or(Value::Null),
            )
            .set("kind", kind)
            .set("sequence", row_sequence)
            .set("updatedSequence", event.sequence())
            .set("estimatedHeight", estimate_part_height(&projected))
            .build(),
    );
    match row_index {
        Some(index) => d.rows[index] = row,
        None => {
            indexes.rows.insert(row_id, d.rows.len());
            d.rows.push(row);
        }
    }
}

fn update_turn(
    projection: &mut Projection,
    event: &Value,
    typed: Option<&EventPayload>,
) -> Option<Entry> {
    let turn_id = event.turn_id().filter(|t| !t.is_empty())?.to_string();
    let restored = payload_restored(event, typed);
    let (d, indexes) = projection.split();
    let turn_index = match indexes.turns.get(&turn_id).copied() {
        Some(index) => index,
        None => {
            let turn = Obj::new()
                .set("id", turn_id.clone())
                .set(
                    "status",
                    if restored {
                        "outcome-unknown"
                    } else {
                        "running"
                    },
                )
                .set("startedAtSequence", event.sequence())
                // Main's replay observation time is not native execution time.
                .set(
                    "startedAtMs",
                    if restored {
                        None
                    } else {
                        parse_agent_event_time(event.get("emittedAt"))
                    },
                )
                .set("userWaitStartedAtMs", Value::Null)
                .set("userWaitDurationMs", 0)
                .set("completedAtSequence", Value::Null)
                .set("durationMs", Value::Null)
                .set("partIds", Value::Array(Vec::new()))
                .build();
            indexes.turns.insert(turn_id.clone(), d.turns.len());
            d.turns.push(entry(turn));
            d.turns.len() - 1
        }
    };
    let mut turn: Map<String, Value> = d.turns[turn_index].as_object().cloned().unwrap_or_default();
    let mut changed = false;
    if let Some(EventPayload::TurnStarted(started)) = typed
        && let Some(recovery) = started.recovery_of_turn_id.as_deref()
        && !recovery.is_empty()
    {
        turn.insert("recoveryOfTurnId".into(), recovery.into());
        changed = true;
    }
    let event_at_ms = parse_agent_event_time(event.get("emittedAt"));
    if matches!(
        typed,
        Some(EventPayload::ApprovalRequested(_) | EventPayload::QuestionRequested(_))
    ) && js::nullish(turn.get("userWaitStartedAtMs"))
        && let Some(at) = event_at_ms
    {
        turn.insert("userWaitStartedAtMs".into(), at.into());
        changed = true;
    }
    let same_turn =
        |entry: &Entry| entry.get("turnId").and_then(Value::as_str) == Some(turn_id.as_str());
    if matches!(
        typed,
        Some(EventPayload::ApprovalResolved(_) | EventPayload::QuestionResolved(_))
    ) && !d.approvals.iter().any(same_turn)
        && !d.questions.iter().any(same_turn)
    {
        changed |= close_agent_turn_user_wait(&mut turn, event_at_ms);
    }
    if let Some(terminal_state) = agent_turn_terminal_state(event) {
        close_agent_turn_user_wait(&mut turn, event_at_ms);
        let started_at_ms = turn.get("startedAtMs").and_then(Value::as_i64);
        let terminal_payload = match typed {
            Some(
                EventPayload::TurnCompleted(p)
                | EventPayload::TurnFailed(p)
                | EventPayload::TurnInterrupted(p),
            ) => Some(p),
            _ => None,
        };
        turn.insert("status".into(), terminal_state.into());
        turn.insert("completedAtSequence".into(), event.sequence().into());
        turn.insert(
            "durationMs".into(),
            read_agent_turn_duration_ms(
                terminal_payload
                    .and_then(|p| p.duration_ms.as_ref())
                    .or_else(|| event.field("durationMs")),
                started_at_ms,
                event.get("emittedAt"),
            )
            .into(),
        );
        if terminal_state == "completed" {
            if let Some(p) = terminal_payload {
                completed_turn_quality(&mut turn, p);
            } else {
                completed_turn_quality(
                    &mut turn,
                    &TurnTerminalPayload {
                        raw: event.payload().clone(),
                        ..Default::default()
                    },
                );
            }
        }
        changed = true;
    }
    if changed {
        d.turns[turn_index] = entry(Value::Object(turn));
    }
    Some(d.turns[turn_index].clone())
}

fn completed_turn_quality(turn: &mut Map<String, Value>, payload: &TurnTerminalPayload) {
    if payload.completion_quality.as_deref() != Some("degraded") {
        turn.insert("completionQuality".into(), "complete".into());
        turn.shift_remove("recovery");
        return;
    }
    let pick_allowed = |candidate: Option<&str>, allowed: &[&str], fallback: &str| -> String {
        candidate
            .filter(|v| allowed.contains(v))
            .unwrap_or(fallback)
            .to_string()
    };
    let failure_scope = pick_allowed(
        payload.failure_scope.as_deref(),
        &["child-task", "tool", "upstream-request", "turn"],
        "turn",
    );
    let transport_health = pick_allowed(
        payload.transport_health.as_deref(),
        &["healthy", "recovering", "exited", "unknown"],
        "unknown",
    );
    let side_effects = pick_allowed(
        payload.raw.get("sideEffects").and_then(Value::as_str),
        &["none", "possible", "confirmed", "unknown"],
        "unknown",
    );
    let code = payload.failure_code.as_deref().unwrap_or("");
    let diagnostic = payload.diagnostic.as_deref().unwrap_or("");
    turn.insert("completionQuality".into(), "degraded".into());
    turn.insert(
        "recovery".into(),
        Obj::new()
            .set("kind", "degraded-completion")
            .set("failureScope", failure_scope)
            .set(
                "code",
                if code.is_empty() {
                    "DEGRADED_COMPLETION"
                } else {
                    code
                },
            )
            .set("retryable", payload.retryable)
            .set("transportHealth", transport_health)
            .set("sideEffects", side_effects)
            .opt("diagnostic", (!diagnostic.is_empty()).then_some(diagnostic))
            .build(),
    );
}

fn close_agent_turn_user_wait(turn: &mut Map<String, Value>, event_at_ms: Option<i64>) -> bool {
    let Some(wait_started_at_ms) = turn.get("userWaitStartedAtMs").and_then(Value::as_i64) else {
        return false;
    };
    let elapsed = match event_at_ms {
        Some(at) if at >= wait_started_at_ms => at - wait_started_at_ms,
        _ => 0,
    };
    let previous = turn
        .get("userWaitDurationMs")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    turn.insert("userWaitStartedAtMs".into(), Value::Null);
    turn.insert("userWaitDurationMs".into(), (previous + elapsed).into());
    true
}

fn part_for_event(
    projection: &mut Projection,
    event: &Value,
    typed: Option<&EventPayload>,
    options: ProjectionOptions,
) -> Option<Value> {
    let turn_value = event.turn_value();
    let message_turn =
        |message: &Value| message.get("turnId").cloned().unwrap_or(Value::Null) == turn_value;
    let revised_at = |message: &Value| {
        message
            .get("updatedSequence")
            .filter(|v| !v.is_null())
            .or(message.get("sequence"))
            .and_then(Value::as_i64)
            == Some(event.sequence())
    };
    match typed {
        Some(EventPayload::TurnStarted(_)) => {
            let turn_id = event.turn_id().filter(|t| !t.is_empty())?.to_string();
            let (d, indexes) = projection.split();
            indexes
                .messages_by_turn
                .get(&turn_id)?
                .iter()
                .filter_map(|index| d.messages.get(*index))
                .find(|message| message.get("role") == Some(&Value::from("user")))
                .map(|message| message_part(message))
        }
        Some(EventPayload::AssistantDelta(_) | EventPayload::AssistantCompleted(_)) => {
            let base_id = format!(
                "assistant:{}",
                event
                    .item_id()
                    .or(event.turn_id())
                    .map(str::to_string)
                    .unwrap_or_else(|| event.sequence().to_string())
            );
            let item = event.item_id();
            projection
                .d
                .messages
                .iter()
                .rev()
                .find(|message| {
                    message.get("role") == Some(&Value::from("assistant"))
                        && message_turn(message)
                        && match item {
                            Some(item) => {
                                message.get("itemId").and_then(Value::as_str) == Some(item)
                            }
                            None => {
                                message.get("id").and_then(Value::as_str) == Some(base_id.as_str())
                            }
                        }
                        && revised_at(message)
                })
                .map(|message| message_part(message))
        }
        Some(EventPayload::UserMessage(_)) => {
            let item = event.item_id();
            projection
                .d
                .messages
                .iter()
                .rev()
                .find(|message| {
                    message.get("role") == Some(&Value::from("user"))
                        && message_turn(message)
                        && match item {
                            Some(item) => {
                                message.get("itemId").and_then(Value::as_str) == Some(item)
                            }
                            None => {
                                message.get("updatedSequence").and_then(Value::as_i64)
                                    == Some(event.sequence())
                            }
                        }
                        && revised_at(message)
                })
                .map(|message| message_part(message))
        }
        Some(
            EventPayload::ReasoningSummaryDelta(_)
            | EventPayload::PlanUpdated(_)
            | EventPayload::CommandOutputDelta(_)
            | EventPayload::FileChangeUpdated(_)
            | EventPayload::ProviderActivity(_)
            | EventPayload::ProviderNotification(_)
            | EventPayload::ToolStarted(_)
            | EventPayload::ToolProgress(_)
            | EventPayload::ToolCompleted(_),
        ) => activity_part_at(projection, &activity_id(event)),
        Some(EventPayload::ProviderWarning(diag) | EventPayload::ProviderError(diag)) => {
            let label = read_provider_message(diag.raw.get("message"));
            if options.legacy_provider_connection_warnings
                && legacy_provider_connection_update(event, &label).is_some()
            {
                return None;
            }
            if !label.is_empty() && is_non_diagnostic_provider_status_message(&label) {
                return None;
            }
            let fallback = if matches!(typed, Some(EventPayload::ProviderError(_))) {
                "error"
            } else {
                "warning"
            };
            let identity = provider_activity_identity(
                projection,
                event,
                if label.is_empty() { fallback } else { &label },
            );
            activity_part_at(projection, &identity.id)
        }
        Some(EventPayload::UsageUpdated(metrics)) => Some(
            Obj::new()
                .set("id", "usage:current")
                .set("turnId", turn_value.clone())
                .set("itemId", event.item_value())
                .set("kind", "usage")
                .set("usage", metrics.to_value())
                .set("sequence", event.sequence())
                .set("updatedSequence", event.sequence())
                .build(),
        ),
        Some(EventPayload::ApprovalRequested(p)) => {
            blocker_part(event, &turn_value, "permission", &p.request_id, false)
        }
        Some(EventPayload::ApprovalResolved(p)) => {
            blocker_part(event, &turn_value, "permission", &p.request_id, true)
        }
        Some(EventPayload::QuestionRequested(p)) => {
            blocker_part(event, &turn_value, "question", &p.request_id, false)
        }
        Some(EventPayload::QuestionResolved(p)) => {
            blocker_part(event, &turn_value, "question", &p.request_id, true)
        }
        Some(
            EventPayload::SessionStarted(_)
            | EventPayload::SessionResumed(_)
            | EventPayload::SessionUpdated(_)
            | EventPayload::SessionClosed(_)
            | EventPayload::TurnCompleted(_)
            | EventPayload::TurnFailed(_)
            | EventPayload::TurnInterrupted(_)
            | EventPayload::ProviderConnectionUpdated(_),
        ) => None,
        None => {
            let event_type = event.event_type();
            if event_type.starts_with("session.") || event_type.starts_with("turn.") {
                return None;
            }
            Some(
                Obj::new()
                    .set(
                        "id",
                        format!(
                            "unknown:{event_type}:{}",
                            event
                                .item_id()
                                .map(str::to_string)
                                .unwrap_or_else(|| event.sequence().to_string())
                        ),
                    )
                    .set("turnId", turn_value.clone())
                    .set("itemId", event.item_value())
                    .set("kind", "unknown")
                    .set("eventType", event_type)
                    .set("label", "")
                    .set("labelCode", "unsupported-event")
                    .set("sequence", event.sequence())
                    .set("updatedSequence", event.sequence())
                    .build(),
            )
        }
    }
}

fn blocker_part(
    event: &Value,
    turn_value: &Value,
    kind: &'static str,
    request_id: &str,
    resolved: bool,
) -> Option<Value> {
    if request_id.is_empty() {
        return None;
    }
    Some(
        Obj::new()
            .set("id", format!("{kind}:{request_id}"))
            .set("turnId", turn_value.clone())
            .set("itemId", event.item_value())
            .set("kind", kind)
            .set("requestId", request_id)
            .set("state", if resolved { "resolved" } else { "pending" })
            .set("sequence", event.sequence())
            .set("updatedSequence", event.sequence())
            .build(),
    )
}

fn activity_part_at(projection: &mut Projection, id: &str) -> Option<Value> {
    let index = projection.indexes().activities.get(id).copied()?;
    projection
        .d
        .activities
        .get(index)
        .map(|activity| activity_part(activity))
}

fn message_part(message: &Value) -> Value {
    let role = message.get("role").cloned().unwrap_or(Value::Null);
    Obj::from(message).set("kind", role).build()
}

fn activity_part(activity: &Value) -> Value {
    let detail = pick_safe_activity_detail(activity.get("detail").unwrap_or(&Value::Null));
    Obj::from(activity).set("detail", detail).build()
}

fn stamp_part_timing(
    projected: &mut Value,
    existing: Option<&Entry>,
    event: &Value,
    typed: Option<&EventPayload>,
) {
    let is_assistant = matches!(
        typed,
        Some(EventPayload::AssistantDelta(_) | EventPayload::AssistantCompleted(_))
    );
    let is_blocker = matches!(
        typed,
        Some(
            EventPayload::ApprovalRequested(_)
                | EventPayload::ApprovalResolved(_)
                | EventPayload::QuestionRequested(_)
                | EventPayload::QuestionResolved(_)
        )
    );
    if !is_assistant && !is_blocker {
        return;
    }
    let Some(part_map) = projected.as_object_mut() else {
        return;
    };
    let existing_detail = existing
        .and_then(|e| e.get("detail"))
        .and_then(Value::as_object)
        .cloned();
    let at_ms = parse_agent_event_time(event.get("emittedAt"));
    if existing_detail.is_none() && at_ms.is_none() {
        return;
    }
    let mut detail = existing_detail.unwrap_or_default();
    if let Some(at_ms) = at_ms {
        detail
            .entry("startedAtMs".to_string())
            .or_insert_with(|| Value::from(at_ms));
        if matches!(
            typed,
            Some(
                EventPayload::AssistantCompleted(_)
                    | EventPayload::ApprovalResolved(_)
                    | EventPayload::QuestionResolved(_)
            )
        ) {
            detail.insert("completedAtMs".to_string(), Value::from(at_ms));
        }
    }
    part_map.insert("detail".to_string(), Value::Object(detail));
}

fn estimate_part_height(part: &Value) -> i64 {
    match part.get("kind").and_then(Value::as_str).unwrap_or("") {
        "user" => 64,
        "assistant" => {
            let length = text::len16(js::str_or_empty(part.get("text"))) as i64;
            640.min(50 + ((length + 63) / 64) * 20)
        }
        "turn-summary" => 32,
        "permission" | "question" | "usage" => 36,
        _ => 42,
    }
}
