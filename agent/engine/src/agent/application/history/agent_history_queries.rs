//! `application/history/agent-history-queries.mjs`: History queries
//! receive only catalog and native discovery capabilities.
use super::super::agent_input_policy::{normalize_runtime_id, require_workspace_root};
use super::super::ports::{ChatRecords, ChatSessionRecord, HistoryCatalog, ListChatSessionsQuery};
use super::history_operation::{history_failure, observe_history_operation};
use super::native_conversation_indexer::NativeConversationIndexer;
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::contract::js::{self, Obj};
use crate::agent::domain::agent_conversation_metadata::public_session_record;
use crate::agent::storage::legacy_session_format::resolve_persisted_runtime_id;
use crate::agent::runtime::sender::Sender;
use crate::agent::runtime::tasks::{Canceller, spawn_after};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone)]
pub struct AgentHistoryQueries {
    catalog: Rc<dyn HistoryCatalog>,
    indexer: NativeConversationIndexer,
    records: Option<Rc<dyn ChatRecords>>,
}

impl AgentHistoryQueries {
    pub fn new(catalog: Rc<dyn HistoryCatalog>, indexer: NativeConversationIndexer) -> Self {
        Self {
            catalog,
            indexer,
            records: None,
        }
    }

    /// History also lists the conversations recorded in `chats.sqlite`; an
    /// archived catalog or native entry for the same conversation is hidden.
    pub fn with_chat_records(mut self, records: Option<Rc<dyn ChatRecords>>) -> Self {
        self.records = records;
        self
    }

    /// Recorded conversations of `workspace_root`. An unreadable store lists
    /// none, so the archived catalog still shows.
    async fn recorded(
        &self,
        workspace_root: &str,
        runtime_id: Option<String>,
        include_archived: bool,
    ) -> Vec<ChatSessionRecord> {
        let Some(records) = &self.records else {
            return Vec::new();
        };
        records
            .list_sessions(ListChatSessionsQuery {
                workspace_root: Some(workspace_root.to_string()),
                provider_id: runtime_id,
                include_archived,
                ..Default::default()
            })
            .await
            .unwrap_or_default()
    }

    /// `history.listSessions(sender, request, workspaceRoot)`.
    pub async fn list_sessions(
        &self,
        sender: &Sender,
        request: &Value,
        workspace_root: &str,
    ) -> AgentResult<Value> {
        require_workspace_root(Some(workspace_root))?;
        let runtime_id = normalize_runtime_id(request.get("runtimeId"));
        let discover = js::truthy_opt(request.get("discoverNative"));
        let discovery = match (&runtime_id, discover) {
            (Some(runtime_id), true) => {
                self.indexer
                    .refresh(
                        workspace_root,
                        runtime_id,
                        request.get("cursor").cloned().unwrap_or(Value::Null),
                        request
                            .get("scanId")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        request.get("limit").cloned(),
                        Some(sender.id()),
                    )
                    .await
            }
            _ => json!({
                "runtimeId": runtime_id, "status": "not-requested", "nextCursor": null, "scanId": null,
                "indexed": 0, "warnings": [],
            }),
        };
        let controller = Canceller::new();
        let timeout = {
            let controller = controller.clone();
            spawn_after(Duration::from_millis(2_000), move || {
                controller.cancel(history_failure(
                    "History catalog read timed out.",
                    None,
                    None,
                ))
            })
        };
        let include_archived = js::truthy_opt(request.get("includeArchived"));
        let catalog = self.catalog.clone();
        let read = async {
            let records = if catalog.supports_list_page() {
                let options = Obj::new()
                    .set(
                        "runtimeId",
                        if discover { None } else { runtime_id.clone() },
                    )
                    .set("includeArchived", include_archived)
                    .set(
                        "cursor",
                        request.get("catalogCursor").cloned().unwrap_or(Value::Null),
                    )
                    .build();
                catalog
                    .list_page(workspace_root.to_string(), options)
                    .await?
            } else {
                let options =
                    json!({ "runtimeId": runtime_id, "includeArchived": include_archived });
                Value::Array(catalog.list(workspace_root.to_string(), options).await?)
            };
            let coverage = catalog.get_coverage().await?;
            Ok((records, coverage))
        };
        let result = observe_history_operation(read, &controller.signal()).await;
        timeout.abort();
        let (records, coverage) = result?;
        let (mut sessions, next_cursor, excluded) = match records {
            Value::Array(sessions) => (sessions, None, None),
            page => (
                page["sessions"].as_array().cloned().unwrap_or_default(),
                Some(page.get("nextCursor").cloned().unwrap_or(Value::Null)),
                page.get("excludedSessionIds")
                    .filter(|e| js::truthy(e))
                    .cloned(),
            ),
        };
        if let Some(discovered) = discovery.get("sessions").and_then(Value::as_array) {
            sessions = discovered
                .iter()
                .filter(|record| include_archived || !js::truthy_opt(record.get("archivedAt")))
                .cloned()
                .collect();
        }
        // One conversation, one entry: the record hides an archived catalog or
        // native entry of the same conversation, and the recorded rows lead
        // the first catalog page.
        let recorded = self
            .recorded(
                workspace_root,
                if discover { None } else { runtime_id.clone() },
                include_archived,
            )
            .await;
        let recorded_ids: HashSet<&str> = recorded.iter().map(|r| r.id.as_str()).collect();
        let recorded_natives: HashSet<(&str, &str)> = recorded
            .iter()
            .filter_map(|r| Some((r.provider_id.as_str(), r.provider_session_id.as_deref()?)))
            .collect();
        sessions.retain(|record| {
            let id = record["sessionId"].as_str().unwrap_or("");
            let native = record["providerSessionId"].as_str().map(|native| {
                let runtime = resolve_persisted_runtime_id(record, runtime_id.as_deref());
                recorded_natives.contains(&(runtime.as_str(), native))
            });
            !recorded_ids.contains(id) && native != Some(true)
        });
        let first_catalog_page = !discover
            && request
                .get("catalogCursor")
                .is_none_or(|cursor| !js::truthy(cursor));
        if first_catalog_page {
            let mut merged: Vec<Value> = recorded.iter().map(history_record_from_row).collect();
            merged.append(&mut sessions);
            sessions = merged;
        }
        let mut public_discovery = discovery.clone();
        js::delete(&mut public_discovery, "sessions");
        let hidden = match &self.records {
            Some(records) => records
                .history_only(workspace_root.to_owned())
                .await
                .unwrap_or_default(),
            None => Default::default(),
        };
        let sessions = sessions
            .iter()
            .filter_map(|record| {
                let resolved = resolve_persisted_runtime_id(record, runtime_id.as_deref());
                let mut item =
                    public_session_record(&js::with(record, "runtimeId", resolved)).ok()?;
                if record["sessionId"]
                    .as_str()
                    .is_some_and(|id| hidden.contains(id))
                {
                    item["historyOnly"] = Value::Bool(true);
                }
                Some(item)
            })
            .collect::<Vec<_>>();
        let mut out = Obj::new();
        if let Some(next) = next_cursor {
            out = out
                .set("catalogNextCursor", next)
                .set("sessionListKind", "page");
        }
        Ok(out
            .opt("excludedSessionIds", excluded)
            .opt("catalogCoverage", js::truthy(&coverage).then_some(coverage))
            .set("sessions", sessions)
            .set(
                "warnings",
                discovery
                    .get("warnings")
                    .cloned()
                    .unwrap_or_else(|| json!([])),
            )
            .set("discovery", public_discovery)
            .build())
    }
}

/// A `chats.sqlite` row in the catalog record shape the history list reads.
fn history_record_from_row(row: &ChatSessionRecord) -> Value {
    let selection = |key: &str| row.selection[key].as_str().map(str::to_string);
    Obj::new()
        .set("sessionId", row.id.as_str())
        .set("workspaceRoot", row.workspace_root.as_str())
        .set("runtimeId", row.provider_id.as_str())
        .set("providerSessionId", row.provider_session_id.clone())
        .set("sourceScopeId", row.source_scope_id.clone())
        .set("title", row.title.as_str())
        .set("titleSource", row.title_source.as_str())
        .set("createdAt", row.created_at.as_str())
        .set("updatedAt", row.updated_at.as_str())
        .opt("archivedAt", row.archived_at.clone())
        .set("terminalState", row.last_state.as_str())
        .set("selectedModel", row.model.clone())
        .set("selectedEffort", selection("selectedEffort"))
        .set("selectedMode", selection("selectedMode"))
        .set("lastSequence", row.last_sequence)
        .set("origin", "puppyone")
        .set("availability", "available")
        .build()
}
