//! Chat records kept by the Cloud (Supabase, behind the Cloud's records
//! API) for an Agent that runs on a cloud computer: the same
//! [`ChatRecords`] port the local `chats.sqlite` store serves
//! (ADR-026: a record lives where its Agent runs).
//!
//! The wire is JSON over HTTPS under one base URL per device
//! (`…/hosts/devices/<device>/chat-records`); every request is signed by
//! the caller ([`SignRequest`], the device key). Event columns are derived
//! here exactly as the local store derives them, so both stores hold the
//! same rows; the Cloud keeps the store's rules (contiguous sequences, an
//! exact retry is a no-op, a deleted session is hidden, `sandboxed` is
//! only ever raised).
//!
//! | Port call | Request |
//! | --- | --- |
//! | `create_session` | `PUT sessions/<id>` |
//! | `update_session` | `PATCH sessions/<id>` |
//! | `append_events` | `POST sessions/<id>/events` → `{last_sequence}` |
//! | `get_session` | `GET sessions/<id>` (404 = none) |
//! | `load_session_with_events` | `GET sessions/<id>/events` |
//! | `list_sessions` | `GET sessions?…` → `{sessions}` |
//! | `find_by_provider_session` | `GET provider-sessions/<provider>/<id>` |
//! | `archive_session` / `soft_delete_session` | `POST sessions/<id>/archive` / `…/delete` |
//! | `purge_session` | `DELETE sessions/<id>` |
use super::chat_record_store::{WriteError, prepare_event_row};
use crate::agent::application::ports::{
    ChatEventRecord, ChatRecordStoreHealth, ChatRecords, ChatSessionPatch, ChatSessionRecord,
    ListChatSessionsQuery, LoadedChatRecord, Pending,
};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};

/// Signs one request: `(method, path with query, body)` → headers.
pub type SignRequest = Arc<dyn Fn(&str, &str, &[u8]) -> Vec<(String, String)> + Send + Sync>;

/// Where the Cloud keeps this device's chat records.
#[derive(Clone)]
pub struct RemoteRecordsEndpoint {
    /// `https://…/api/v1/hosts/devices/<device>/chat-records`.
    pub base_url: String,
    pub sign: SignRequest,
    pub client: reqwest::Client,
}

impl RemoteRecordsEndpoint {
    /// `base_url` with requests signed by `sign`, over a client with the
    /// system's proxy settings (PAC / WPAD / OS settings; loopback direct).
    pub fn new(base_url: String, sign: SignRequest) -> Self {
        let client = crate::platform::proxy::system(reqwest::Client::builder())
            .build()
            .unwrap_or_default();
        Self {
            base_url,
            sign,
            client,
        }
    }
}

/// The [`ChatRecords`] port over the Cloud's records API.
#[derive(Clone)]
pub struct RemoteChatRecords {
    endpoint: Arc<RemoteRecordsEndpoint>,
    health: Arc<Mutex<ChatRecordStoreHealth>>,
}

impl RemoteChatRecords {
    pub fn new(endpoint: RemoteRecordsEndpoint) -> Self {
        Self {
            endpoint: Arc::new(endpoint),
            health: Arc::new(Mutex::new(ChatRecordStoreHealth::Ready)),
        }
    }

    /// One call; `Ok(None)` when the Cloud answers 404.
    fn call(
        &self,
        method: reqwest::Method,
        segments: Vec<String>,
        query: Vec<(&'static str, String)>,
        body: Option<Value>,
    ) -> Pending<Option<Value>> {
        let endpoint = self.endpoint.clone();
        let health = self.health.clone();
        Box::pin(async move {
            let invalid = |e: &dyn std::fmt::Display| AgentError::new(format!("Invalid chat records URL: {e}"));
            let mut url = reqwest::Url::parse(endpoint.base_url.trim_end_matches('/'))
                .map_err(|e| invalid(&e))?;
            url.path_segments_mut()
                .map_err(|_| invalid(&"not a base URL"))?
                .extend(segments.iter());
            if !query.is_empty() {
                url.query_pairs_mut().extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
            }
            let bytes = match &body {
                Some(body) => serde_json::to_vec(body)
                    .map_err(|e| AgentError::new(format!("Invalid chat record: {e}")))?,
                None => Vec::new(),
            };
            let signed_path = match url.query() {
                Some(query) => format!("{}?{query}", url.path()),
                None => url.path().to_string(),
            };
            let mut request = endpoint.client.request(method.clone(), url);
            for (name, value) in (endpoint.sign)(method.as_str(), &signed_path, &bytes) {
                request = request.header(name, value);
            }
            if body.is_some() {
                request = request
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(bytes);
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(error) => {
                    let reason = format!("The Cloud's chat records are unreachable: {error}");
                    set_health(&health, ChatRecordStoreHealth::Unavailable { reason: reason.clone() });
                    return Err(AgentError::new(reason));
                }
            };
            set_health(&health, ChatRecordStoreHealth::Ready);
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            if status == reqwest::StatusCode::NOT_FOUND {
                return Ok(None);
            }
            if !status.is_success() {
                let detail = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v.get("detail").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or(text);
                return Err(AgentError::new(format!(
                    "The Cloud refused the chat record ({}): {detail}",
                    status.as_u16()
                )));
            }
            if text.trim().is_empty() {
                return Ok(Some(Value::Null));
            }
            serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| AgentError::new(format!("The Cloud's chat record is malformed: {e}")))
        })
    }
}

fn set_health(health: &Mutex<ChatRecordStoreHealth>, value: ChatRecordStoreHealth) {
    if let Ok(mut health) = health.lock() {
        *health = value;
    }
}

impl ChatRecords for RemoteChatRecords {
    fn can_reconnect(&self) -> bool {
        true
    }

    fn health(&self) -> ChatRecordStoreHealth {
        self.health
            .lock()
            .map(|health| health.clone())
            .unwrap_or(ChatRecordStoreHealth::Ready)
    }

    fn create_session(&self, session: ChatSessionRecord) -> Pending<()> {
        let call = self.call(
            reqwest::Method::PUT,
            vec!["sessions".into(), session.id.clone()],
            vec![],
            Some(session_to_json(&session)),
        );
        Box::pin(async move { call.await.map(|_| ()) })
    }

    fn update_session(&self, session_id: String, patch: ChatSessionPatch) -> Pending<()> {
        let call = self.call(
            reqwest::Method::PATCH,
            vec!["sessions".into(), session_id.clone()],
            vec![],
            Some(patch_to_json(&patch)),
        );
        Box::pin(async move {
            match call.await? {
                Some(_) => Ok(()),
                None => Err(AgentError::new(format!("Unknown chat session: {session_id}"))),
            }
        })
    }

    fn append_events(
        &self,
        session_id: String,
        start_sequence: i64,
        events: Vec<Value>,
        session_patch: Option<ChatSessionPatch>,
    ) -> Pending<i64> {
        let rows: Result<Vec<Value>, AgentError> = events
            .iter()
            .map(|event| {
                let row = prepare_event_row(event).map_err(|error| match error {
                    WriteError::Logic(message) | WriteError::Storage(message) => {
                        AgentError::new(message)
                    }
                })?;
                Ok(json!({
                    "schema_version": row.schema_version,
                    "kind": row.kind,
                    "turn_id": row.turn_id,
                    "item_id": row.item_id,
                    "emitted_at": row.emitted_at,
                    "envelope": event,
                }))
            })
            .collect();
        let rows = match rows {
            Ok(rows) => rows,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let call = self.call(
            reqwest::Method::POST,
            vec!["sessions".into(), session_id.clone(), "events".into()],
            vec![],
            Some(json!({
                "start_sequence": start_sequence,
                "events": rows,
                "session_patch": session_patch.as_ref().map(patch_to_json),
            })),
        );
        Box::pin(async move {
            let answer = call
                .await?
                .ok_or_else(|| AgentError::new(format!("Cannot append events to unknown session: {session_id}")))?;
            answer
                .get("last_sequence")
                .and_then(Value::as_i64)
                .ok_or_else(|| AgentError::new("The Cloud did not say where the record ends."))
        })
    }

    fn get_session(
        &self,
        session_id: String,
        workspace_root: Option<String>,
    ) -> Pending<Option<ChatSessionRecord>> {
        let call = self.call(
            reqwest::Method::GET,
            vec!["sessions".into(), session_id.clone()],
            workspace_root.map(|root| ("workspace_root", root)).into_iter().collect(),
            None,
        );
        Box::pin(async move {
            match call.await? {
                Some(value) => session_from_json(&value).map(Some),
                None => Ok(None),
            }
        })
    }

    fn load_session_with_events(
        &self,
        session_id: String,
        workspace_root: Option<String>,
    ) -> Pending<Option<LoadedChatRecord>> {
        let call = self.call(
            reqwest::Method::GET,
            vec!["sessions".into(), session_id.clone(), "events".into()],
            workspace_root.map(|root| ("workspace_root", root)).into_iter().collect(),
            None,
        );
        Box::pin(async move {
            let Some(value) = call.await? else {
                return Ok(None);
            };
            let session = session_from_json(value.get("session").unwrap_or(&Value::Null))?;
            let events = value
                .get("events")
                .and_then(Value::as_array)
                .map(|events| {
                    events
                        .iter()
                        .map(|event| event_from_json(&session.id, event))
                        .collect::<AgentResult<Vec<_>>>()
                })
                .transpose()?
                .unwrap_or_default();
            Ok(Some(LoadedChatRecord { session, events }))
        })
    }

    fn list_sessions(&self, query: ListChatSessionsQuery) -> Pending<Vec<ChatSessionRecord>> {
        let mut params = vec![];
        if let Some(root) = query.workspace_root {
            params.push(("workspace_root", root));
        }
        if let Some(provider) = query.provider_id {
            params.push(("provider_id", provider));
        }
        if query.include_archived {
            params.push(("include_archived", "true".to_string()));
        }
        if query.include_deleted {
            params.push(("include_deleted", "true".to_string()));
        }
        if let Some(limit) = query.limit {
            params.push(("limit", limit.to_string()));
        }
        if query.offset > 0 {
            params.push(("offset", query.offset.to_string()));
        }
        let call = self.call(reqwest::Method::GET, vec!["sessions".into()], params, None);
        Box::pin(async move {
            let value = call.await?.unwrap_or(Value::Null);
            value
                .get("sessions")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().map(session_from_json).collect())
                .unwrap_or_else(|| Ok(vec![]))
        })
    }

    fn find_by_provider_session(
        &self,
        provider_id: String,
        provider_session_id: String,
    ) -> Pending<Option<ChatSessionRecord>> {
        let call = self.call(
            reqwest::Method::GET,
            vec!["provider-sessions".into(), provider_id, provider_session_id],
            vec![],
            None,
        );
        Box::pin(async move {
            match call.await? {
                Some(value) => session_from_json(&value).map(Some),
                None => Ok(None),
            }
        })
    }

    fn archive_session(&self, session_id: String, archived_at: String) -> Pending<()> {
        let call = self.call(
            reqwest::Method::POST,
            vec!["sessions".into(), session_id, "archive".into()],
            vec![],
            Some(json!({ "archived_at": archived_at })),
        );
        Box::pin(async move { call.await.map(|_| ()) })
    }

    fn soft_delete_session(&self, session_id: String, deleted_at: String) -> Pending<()> {
        let call = self.call(
            reqwest::Method::POST,
            vec!["sessions".into(), session_id, "delete".into()],
            vec![],
            Some(json!({ "deleted_at": deleted_at })),
        );
        Box::pin(async move { call.await.map(|_| ()) })
    }

    fn purge_session(&self, session_id: String) -> Pending<()> {
        let call = self.call(
            reqwest::Method::DELETE,
            vec!["sessions".into(), session_id.clone()],
            vec![],
            None,
        );
        Box::pin(async move { call.await.map(|_| ()) })
    }
}

/// A session row on the wire.
pub fn session_to_json(session: &ChatSessionRecord) -> Value {
    json!({
        "id": session.id,
        "workspace_root": session.workspace_root,
        "provider_id": session.provider_id,
        "provider_session_id": session.provider_session_id,
        "title": session.title,
        "title_source": session.title_source,
        "model": session.model,
        "selection": session.selection,
        "sandboxed": session.sandboxed,
        "source_scope_id": session.source_scope_id,
        "last_state": session.last_state,
        "last_sequence": session.last_sequence,
        "created_at": session.created_at,
        "updated_at": session.updated_at,
        "archived_at": session.archived_at,
        "deleted_at": session.deleted_at,
    })
}

/// A patch on the wire: an absent key leaves its column alone, `null`
/// clears it.
pub fn patch_to_json(patch: &ChatSessionPatch) -> Value {
    let mut map = Map::new();
    let mut put = |key: &str, value: Value| {
        map.insert(key.to_string(), value);
    };
    if let Some(value) = &patch.provider_session_id {
        put("provider_session_id", json!(value));
    }
    if let Some(value) = &patch.title {
        put("title", json!(value));
    }
    if let Some(value) = &patch.title_source {
        put("title_source", json!(value));
    }
    if let Some(value) = &patch.model {
        put("model", json!(value));
    }
    if let Some(value) = &patch.selection {
        put("selection", value.clone());
    }
    if let Some(value) = patch.sandboxed {
        put("sandboxed", json!(value));
    }
    if let Some(value) = &patch.source_scope_id {
        put("source_scope_id", json!(value));
    }
    if let Some(value) = &patch.last_state {
        put("last_state", json!(value));
    }
    if let Some(value) = &patch.updated_at {
        put("updated_at", json!(value));
    }
    if let Some(value) = &patch.archived_at {
        put("archived_at", json!(value));
    }
    if let Some(value) = &patch.deleted_at {
        put("deleted_at", json!(value));
    }
    Value::Object(map)
}

fn text(value: &Value, key: &str) -> AgentResult<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| AgentError::new(format!("The Cloud's chat record has no `{key}`.")))
}

fn optional_text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

/// A session row from the wire.
pub fn session_from_json(value: &Value) -> AgentResult<ChatSessionRecord> {
    Ok(ChatSessionRecord {
        id: text(value, "id")?,
        workspace_root: text(value, "workspace_root")?,
        provider_id: text(value, "provider_id")?,
        provider_session_id: optional_text(value, "provider_session_id"),
        title: text(value, "title")?,
        title_source: text(value, "title_source")?,
        model: optional_text(value, "model"),
        selection: value
            .get("selection")
            .filter(|selection| selection.is_object())
            .cloned()
            .unwrap_or_else(|| json!({})),
        sandboxed: value.get("sandboxed").and_then(Value::as_bool).unwrap_or(false),
        source_scope_id: optional_text(value, "source_scope_id"),
        last_state: text(value, "last_state")?,
        last_sequence: value.get("last_sequence").and_then(Value::as_i64).unwrap_or(0),
        created_at: text(value, "created_at")?,
        updated_at: text(value, "updated_at")?,
        archived_at: optional_text(value, "archived_at"),
        deleted_at: optional_text(value, "deleted_at"),
    })
}

fn event_from_json(session_id: &str, value: &Value) -> AgentResult<ChatEventRecord> {
    Ok(ChatEventRecord {
        session_id: session_id.to_string(),
        sequence: value
            .get("sequence")
            .and_then(Value::as_i64)
            .ok_or_else(|| AgentError::new("The Cloud's chat event has no `sequence`."))?,
        schema_version: value.get("schema_version").and_then(Value::as_i64).unwrap_or(1),
        kind: text(value, "kind")?,
        turn_id: optional_text(value, "turn_id"),
        item_id: optional_text(value, "item_id"),
        emitted_at: text(value, "emitted_at")?,
        envelope: value.get("envelope").cloned().unwrap_or(Value::Null),
    })
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/integration/po_agent/storage/remote_chat_records_tests.rs"]
mod integration_tests;
