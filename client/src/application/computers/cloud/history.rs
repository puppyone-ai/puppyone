//! Owner-only read-only cloud chat history projection (step 17g).
//!
//! Converts persisted `host_chat_record_sessions` / `host_chat_record_events`
//! rows returned by `/hosts/devices/{device_id}/chat-history/*` into
//! [`SessionSummary`] and [`DurableRun`] timelines so sleeping cloud computers
//! render lists and transcripts without waking the VM.
use crate::agent::contract::chat_replay;
use crate::agent::contract::session_port::{
    DurableActivity, DurableRun, DurableRunState, DurableToolCall, SessionPortError,
    SessionPortErrorCode, SessionSummary, SessionVisibility, ToolOrigin,
};
use crate::cloud_access::computers::{
    ServerChatEventRecord, ServerChatEventsPage, ServerChatSessionRecord,
};
use crate::cloud_access::services::Error as ServiceError;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The project exists independently of its machine's power state and history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputeStatus {
    Unknown,
    Running,
    Waking,
    Asleep,
}

pub struct SessionList {
    pub compute: ComputeStatus,
    /// No update on outage; an authoritative empty answer removes a stale link.
    pub registration: Option<Option<String>>,
    /// A failure to finish paging cannot publish a partial directory.
    pub rows: Option<Vec<ServerChatSessionRecord>>,
}

/// Read status and paginated history without waking compute or probing CLIs.
pub fn list_sessions(
    client: &crate::cloud_access::computers::Client,
    project: &str,
) -> SessionList {
    let status = client.status(project);
    let compute = match &status {
        Ok(Some(wb)) if wb.is_running() => ComputeStatus::Running,
        Ok(Some(wb)) if wb.is_waking() => ComputeStatus::Waking,
        Ok(Some(wb)) if wb.operation_error().is_some() => ComputeStatus::Unknown,
        Ok(_) => ComputeStatus::Asleep,
        Err(_) => ComputeStatus::Unknown,
    };
    let denied = |e: &ServiceError| crate::application::account::directory_refused(e.status_code());
    let registration = match &status {
        Ok(wb) => Some(wb.as_ref().and_then(|w| w.server_device_id.clone())),
        Err(error) if denied(error) => Some(None),
        Err(_) => None,
    };
    let result = status.and_then(|wb| {
        let Some(device) = wb.and_then(|wb| wb.server_device_id) else {
            return Ok(vec![]);
        };
        let mut seen = std::collections::HashSet::new();
        let mut rows = Vec::new();
        const PAGE: usize = 100;
        for offset in (0..).step_by(PAGE) {
            let page = client.server_chat_page(&device, PAGE, offset)?;
            let previous = seen.len();
            let full = page.len() >= PAGE;
            for record in page {
                if seen.insert(record.id.clone()) && record.archived_at.is_none() {
                    rows.push(record);
                }
            }
            if !full {
                break;
            }
            if previous == seen.len() {
                return Err(ServiceError::Invalid("Server history cursor"));
            }
        }
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(rows)
    });
    let rows = match result {
        Ok(rows) => Some(rows),
        Err(error) if denied(&error) => Some(vec![]),
        Err(_) => None,
    };
    SessionList {
        compute,
        registration,
        rows,
    }
}

/// Maps one persisted cloud chat-history session record to [`SessionSummary`].
pub fn session_record_to_summary(record: &ServerChatSessionRecord) -> SessionSummary {
    let provider_id = (!record.provider_id.trim().is_empty()).then(|| record.provider_id.clone());
    SessionSummary {
        project_id: None,
        history_only: false,
        id: record.id.clone(),
        title: record
            .title
            .as_ref()
            .filter(|t| !t.trim().is_empty())
            .cloned(),
        provider_id,
        visibility: SessionVisibility::Private,
        owner_user_id: None,
        owner_name: None,
        updated_at: if record.updated_at.is_empty() {
            record.created_at.clone()
        } else {
            record.updated_at.clone()
        },
        archived: record.archived_at.is_some(),
    }
}

/// Maps HTTP errors from the owner-only read-only history endpoints into
/// [`SessionPortError`] without triggering a compute wake fallback.
pub(crate) fn map_history_error(error: ServiceError) -> SessionPortError {
    match error.status_code() {
        Some(401 | 403) => SessionPortError::new(
            SessionPortErrorCode::PermissionDenied,
            "Access to this cloud computer's chat history was denied.",
            false,
        ),
        Some(404) => SessionPortError::not_found("Chat session was not found."),
        _ => SessionPortError::unavailable("Unable to read cloud chat history right now."),
    }
}

#[derive(Default)]
struct TurnBuilder {
    run: DurableRun,
    text_slots: HashMap<String, String>,
    text_order: Vec<String>,
    /// Messages said in full, with how many tools had run by then.
    said: HashMap<String, usize>,
    tool_order: Vec<String>,
    tools: HashMap<String, DurableToolCall>,
}

/// Incremental state folding append-only `host_chat_record_events` for one
/// session into [`DurableRun`]s.
#[derive(Default)]
pub(crate) struct CloudHistoryFold {
    pub loaded: bool,
    pub refresh_requested: bool,
    pub last_sequence: u64,
    turn_order: Vec<String>,
    turns: HashMap<String, TurnBuilder>,
    session_last_state: Option<String>,
}

impl CloudHistoryFold {
    /// Applies one incrementally fetched page (`sequence > self.last_sequence`)
    /// and returns `true` if any new event or state update changed the fold.
    pub(crate) fn apply_page(&mut self, page: &ServerChatEventsPage) -> bool {
        let mut changed = !self.loaded;
        self.loaded = true;
        if page.session.last_state != self.session_last_state {
            self.session_last_state = page.session.last_state.clone();
            changed = true;
        }
        let mut events: Vec<&ServerChatEventRecord> = page.events.iter().collect();
        chat_replay::order_history(&mut events, |e| e.sequence);

        let provider_id =
            (!page.session.provider_id.trim().is_empty()).then(|| page.session.provider_id.clone());

        for event in events {
            if event.sequence <= self.last_sequence {
                continue;
            }
            self.last_sequence = event.sequence;
            changed = true;

            let envelope = as_object(&event.envelope);
            let payload = extract_payload(envelope);
            let kind = if !event.kind.is_empty() {
                event.kind.as_str()
            } else {
                envelope.get("type").and_then(Value::as_str).unwrap_or("")
            };
            let Some(turn_id) = first_non_empty(&[
                event.turn_id.as_deref(),
                envelope.get("turnId").and_then(Value::as_str),
                payload.get("turnId").and_then(Value::as_str),
            ]) else {
                continue;
            };

            let turn_id = turn_id.to_owned();
            if !self.turns.contains_key(&turn_id) {
                let request_id = first_non_empty(&[
                    payload.get("submissionId").and_then(Value::as_str),
                    payload.get("requestId").and_then(Value::as_str),
                    payload.get("request_id").and_then(Value::as_str),
                ])
                .unwrap_or(&turn_id)
                .to_owned();
                let created_at = if !event.emitted_at.is_empty() {
                    event.emitted_at.clone()
                } else {
                    page.session.created_at.clone()
                };
                self.turn_order.push(turn_id.clone());
                self.turns.insert(
                    turn_id.clone(),
                    TurnBuilder {
                        run: DurableRun {
                            id: turn_id.clone(),
                            session_id: page.session.id.clone(),
                            request_id,
                            provider_id: provider_id.clone(),
                            prompt: payload
                                .get("prompt")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                            state: DurableRunState::Running,
                            sequence: event.sequence,
                            visibility: SessionVisibility::Private,
                            created_at: created_at.clone(),
                            updated_at: created_at,
                            ..DurableRun::default()
                        },
                        ..TurnBuilder::default()
                    },
                );
            }

            if let Some(builder) = self.turns.get_mut(&turn_id) {
                builder.run.sequence = builder.run.sequence.max(event.sequence);
                if !event.emitted_at.is_empty() {
                    builder.run.updated_at = event.emitted_at.clone();
                }
                apply_event_to_turn(builder, event, payload, kind);
            }
        }

        self.last_sequence = self.last_sequence.max(page.last_sequence);
        if let Some(last_id) = self.turn_order.last()
            && let Some(builder) = self.turns.get_mut(last_id)
            && builder.run.state == DurableRunState::Running
            && let Some(raw_state) = self.session_last_state.as_deref()
        {
            let mapped = map_run_state(raw_state, builder.run.state);
            if mapped != builder.run.state {
                builder.run.state = mapped;
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn runs(&self) -> Vec<DurableRun> {
        self.turn_order
            .iter()
            .filter_map(|id| self.turns.get(id).map(|b| b.run.clone()))
            .collect()
    }

    pub(crate) fn has_active_turn(&self) -> bool {
        self.turn_order
            .last()
            .and_then(|id| self.turns.get(id))
            .is_some_and(|b| b.run.state.is_active())
    }
}

fn as_object(value: &Value) -> &Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    value
        .as_object()
        .unwrap_or_else(|| EMPTY.get_or_init(Map::new))
}

fn extract_payload(envelope: &Map<String, Value>) -> &Map<String, Value> {
    if let Some(payload) = envelope.get("payload").and_then(Value::as_object)
        && !payload.is_empty()
    {
        return payload;
    }
    envelope
}

/// Why something failed, in the words an event carries.
fn failure_words(payload: &serde_json::Map<String, Value>) -> Option<String> {
    let nested = payload
        .get("error")
        .and_then(Value::as_object)
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str);
    first_non_empty(&[
        payload.get("errorMessage").and_then(Value::as_str),
        payload.get("error_message").and_then(Value::as_str),
        payload.get("message").and_then(Value::as_str),
        payload.get("error").and_then(Value::as_str),
        nested,
    ])
    .map(|words| words.trim().to_owned())
    .filter(|words| !words.is_empty())
}

fn first_non_empty<'a>(candidates: &[Option<&'a str>]) -> Option<&'a str> {
    candidates.iter().flatten().copied().find(|s| !s.is_empty())
}

/// Use the same Server spelling for directory hints and the detailed event fold.
pub fn map_run_state(raw: &str, fallback: DurableRunState) -> DurableRunState {
    chat_replay::history_state(raw)
        .map(DurableRunState::from_wire)
        .unwrap_or(fallback)
}

fn upsert_text_slot(builder: &mut TurnBuilder, item: &str, text: &str, append: bool) {
    // An Agent may name every message of a turn alike. What comes after one was
    // said in full, or after a tool that followed it, is its next message.
    let mut key = item.to_owned();
    while let Some(&tools) = builder.said.get(&key) {
        if !append && tools == builder.tool_order.len() {
            break;
        }
        key.push('+');
    }
    let key = key.as_str();
    if !builder.text_slots.contains_key(key) {
        builder.text_order.push(key.to_owned());
    }
    if !append {
        builder.said.insert(key.to_owned(), builder.tool_order.len());
    }
    let next = if append {
        let mut s = builder.text_slots.get(key).cloned().unwrap_or_default();
        s.push_str(text);
        s
    } else {
        text.to_owned()
    };
    builder.text_slots.insert(key.to_owned(), next);
    let mut joined = String::new();
    for slot in &builder.text_order {
        if let Some(piece) = builder.text_slots.get(slot) {
            if slot.ends_with('+') {
                joined.push_str("\n\n");
            }
            joined.push_str(piece);
        }
    }
    builder.run.assistant_text = joined;
    if builder.text_order.last().is_some_and(|id| id == key) {
        use crate::agent::contract::session_port::ReplyPhase;
        builder.run.reply_phase = Some(if append {
            ReplyPhase::Streaming
        } else {
            ReplyPhase::Completed
        });
    }
}

fn map_tool_state(raw: Option<&str>, kind: &str) -> &'static str {
    let lower = raw.unwrap_or_default().trim().to_ascii_lowercase();
    if lower == "waiting" || lower == "waiting_approval" || kind.contains("approval_requested") {
        return "waiting";
    }
    match lower.as_str() {
        "cancelled" | "canceled" | "interrupted" | "stopped" => return "interrupted",
        "unknown" | "outcome-unknown" => return "unknown",
        "blocked" | "waiting-for-user" => return "blocked",
        "pending" | "queued" => return "pending",
        _ => {}
    }
    if lower == "approved" {
        return "approved";
    }
    if lower == "rejected" || lower == "declined" {
        return "rejected";
    }
    if matches!(
        lower.as_str(),
        "completed" | "succeeded" | "failed" | "error" | "done"
    ) || kind.ends_with(".completed")
        || kind.ends_with(".failed")
    {
        return if lower == "failed" || lower == "error" || kind.ends_with(".failed") {
            "failed"
        } else {
            "completed"
        };
    }
    "executing"
}

fn apply_event_to_turn(
    builder: &mut TurnBuilder,
    event: &ServerChatEventRecord,
    payload: &Map<String, Value>,
    kind: &str,
) {
    // A later event can add missing content, but it cannot revive the turn.
    if builder.run.state.is_terminal()
        && (kind.starts_with("turn.") || kind == "approval.requested")
    {
        return;
    }
    match kind {
        "turn.started" => {
            if let Some(prompt) = payload.get("prompt").and_then(Value::as_str)
                && !prompt.is_empty()
            {
                builder.run.prompt = prompt.to_owned();
            }
            if let Some(req_id) = first_non_empty(&[
                payload.get("submissionId").and_then(Value::as_str),
                payload.get("requestId").and_then(Value::as_str),
                payload.get("request_id").and_then(Value::as_str),
            ]) {
                builder.run.request_id = req_id.to_owned();
            }
            let raw = payload
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default();
            builder.run.state = map_run_state(raw, DurableRunState::Running);
        }
        "user.message" => {
            if builder.run.prompt.is_empty()
                && let Some(text) = first_non_empty(&[
                    payload.get("text").and_then(Value::as_str),
                    payload.get("content").and_then(Value::as_str),
                ])
            {
                builder.run.prompt = text.to_owned();
            }
        }
        "assistant.delta" | "text.delta" | "assistant.text_delta" => {
            if let Some(delta) = first_non_empty(&[
                payload.get("delta").and_then(Value::as_str),
                payload.get("text").and_then(Value::as_str),
            ]) {
                let slot = event.item_id.as_deref().unwrap_or("assistant:default");
                upsert_text_slot(builder, slot, delta, true);
            }
        }
        "assistant.completed" | "assistant.message" => {
            let slot = event.item_id.as_deref().unwrap_or("assistant:default");
            if let Some(text) = first_non_empty(&[
                payload.get("text").and_then(Value::as_str),
                payload.get("content").and_then(Value::as_str),
            ]) {
                upsert_text_slot(builder, slot, text, false);
            } else if builder.text_order.last().is_some_and(|id| id.trim_end_matches('+') == slot) {
                builder.run.reply_phase =
                    Some(crate::agent::contract::session_port::ReplyPhase::Completed);
            }
        }
        "turn.waiting_approval" | "approval.requested" => {
            builder.run.state = DurableRunState::WaitingApproval;
        }
        "turn.completed" | "turn.failed" | "turn.stopped" | "turn.cancelled"
        | "turn.interrupted" => {
            let fallback = match kind {
                "turn.completed" => DurableRunState::Succeeded,
                "turn.failed" => DurableRunState::Failed,
                _ => DurableRunState::Stopped,
            };
            let raw = payload
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or_default();
            builder.run.state = map_run_state(raw, fallback);
            if builder.run.state == DurableRunState::Stopped {
                builder.run.stop_requested = true;
            }
            if let Some(code) = first_non_empty(&[
                payload.get("errorCode").and_then(Value::as_str),
                payload.get("error_code").and_then(Value::as_str),
                payload.get("code").and_then(Value::as_str),
            ]) {
                builder.run.error_code = Some(code.to_owned());
            }
            if builder.run.state != DurableRunState::Failed {
                builder.run.error_message = None;
            } else if let Some(reason) = failure_words(payload) {
                builder.run.error_message = Some(reason);
            }
        }
        // What the Agent said went wrong; a failed end without words of its
        // own keeps these.
        "provider.error" => {
            if let Some(reason) = failure_words(payload) {
                builder.run.error_message = Some(reason);
            }
        }
        "reasoning.summary.delta" | "plan.updated" => {
            use crate::agent::contract::dto::Activity;
            let plan = kind == "plan.updated";
            let activity_kind = if plan { "plan" } else { "reasoning" };
            let id = format!(
                "{activity_kind}:{}",
                event
                    .item_id
                    .as_deref()
                    .or_else(|| event.envelope.get("itemId").and_then(Value::as_str))
                    .unwrap_or("current")
            );
            let previous = builder
                .run
                .activities
                .iter_mut()
                .find(|r| r.activity.id == id);
            let mut detail = if plan { payload.clone() } else { Map::new() };
            if !plan {
                // Only a public summary delta may be displayed. An ACP
                // boundary carries no text, even if other fields are present.
                let boundary = payload.get("boundary") == Some(&Value::Bool(true));
                let mut summary = previous
                    .as_ref()
                    .and_then(|r| r.activity.detail.text("delta"))
                    .unwrap_or_default()
                    .to_owned();
                if !boundary {
                    summary.push_str(
                        payload
                            .get("delta")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                    );
                }
                detail.insert("delta".into(), Value::String(summary));
                detail.insert("boundary".into(), Value::Bool(boundary));
            }
            let status = if payload.get("completed") == Some(&Value::Bool(true))
                || payload.get("status").and_then(Value::as_str) == Some("completed")
            {
                "completed"
            } else {
                "running"
            };
            let detail = serde_json::from_value(Value::Object(detail)).unwrap_or_default();
            if let Some(record) = previous {
                record.activity.detail = detail;
                record.activity.status = status.into();
            } else {
                builder.run.activities.push(DurableActivity {
                    text_offset: builder.run.assistant_text.len() as u64,
                    activity: Activity {
                        id,
                        turn_id: Some(builder.run.id.clone()),
                        item_id: event.item_id.clone(),
                        kind: activity_kind.into(),
                        sequence: event.sequence as i64,
                        label_code: Some(
                            if plan {
                                "plan-updated"
                            } else {
                                "reasoning-summary"
                            }
                            .into(),
                        ),
                        detail,
                        status: status.into(),
                        ..Default::default()
                    },
                });
            }
        }
        _ if kind.starts_with("tool.")
            || (kind.starts_with("item.")
                && (payload.contains_key("tool")
                    || payload.contains_key("toolName")
                    || matches!(
                        payload.get("kind").and_then(Value::as_str),
                        Some("tool" | "command" | "file-change")
                    ))) =>
        {
            let src = payload
                .get("tool")
                .and_then(Value::as_object)
                .filter(|m| !m.is_empty())
                .unwrap_or(payload);
            let call_id = first_non_empty(&[
                src.get("callId").and_then(Value::as_str),
                src.get("call_id").and_then(Value::as_str),
                event.item_id.as_deref(),
                event.envelope.get("itemId").and_then(Value::as_str),
            ])
            .map(str::to_owned)
            .unwrap_or_else(|| format!("tool-{}", event.sequence));
            let existing = builder.tools.get(&call_id).cloned();
            let name = first_non_empty(&[
                src.get("name").and_then(Value::as_str),
                src.get("toolName").and_then(Value::as_str),
                src.get("tool").and_then(Value::as_str),
                existing.as_ref().map(|t| t.name.as_str()),
            ])
            .unwrap_or("tool")
            .to_owned();
            let input = src
                .get("input")
                .or_else(|| src.get("arguments"))
                .cloned()
                .or_else(|| existing.as_ref().map(|t| t.input.clone()))
                .unwrap_or(Value::Null);
            let state = map_tool_state(
                first_non_empty(&[
                    src.get("state").and_then(Value::as_str),
                    src.get("status").and_then(Value::as_str),
                ]),
                kind,
            )
            .to_owned();
            let output_text = first_non_empty(&[
                src.get("outputText").and_then(Value::as_str),
                src.get("output_text").and_then(Value::as_str),
                src.get("output").and_then(Value::as_str),
                src.get("text").and_then(Value::as_str),
                src.get("error").and_then(Value::as_str),
            ])
            .map(str::to_owned)
            .or_else(|| existing.as_ref().map(|t| t.output_text.clone()))
            .unwrap_or_default();
            let is_error = src
                .get("isError")
                .or_else(|| src.get("is_error"))
                .and_then(Value::as_bool)
                .unwrap_or_else(|| {
                    kind.ends_with(".failed")
                        || src
                            .get("error")
                            .and_then(Value::as_str)
                            .is_some_and(|e| !e.is_empty())
                });
            let origin = existing
                .as_ref()
                .and_then(|t| t.origin.clone())
                .or_else(|| {
                    let kind = src.get("kind").and_then(Value::as_str)?;
                    matches!(kind, "tool" | "command" | "file-change").then(|| {
                        Box::new(ToolOrigin {
                            kind: kind.to_owned(),
                            sequence: event.sequence as i64,
                            ..Default::default()
                        })
                    })
                });
            let text_offset = existing
                .as_ref()
                .and_then(|t| t.text_offset)
                .or(Some(builder.run.assistant_text.len() as u64));
            if !builder.tools.contains_key(&call_id) {
                builder.tool_order.push(call_id.clone());
            }
            builder.tools.insert(
                call_id.clone(),
                DurableToolCall {
                    call_id,
                    name,
                    input,
                    state: state.clone(),
                    output_text,
                    media: existing.map(|t| t.media).unwrap_or_default(),
                    is_error,
                    text_offset,
                    origin,
                },
            );
            builder.run.tools = builder
                .tool_order
                .iter()
                .filter_map(|id| builder.tools.get(id).cloned())
                .collect();
            if !builder.run.state.is_terminal()
                && (kind.contains("approval_requested") || state == "waiting")
            {
                builder.run.state = DurableRunState::WaitingApproval;
            }
        }
        _ => {}
    }
}
