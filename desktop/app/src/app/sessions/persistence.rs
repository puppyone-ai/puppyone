//! JSON persistence & v1/conversation import for the Agent View's [`Library`].
//! Isolated here so view and store modules never manipulate untyped JSON.
use super::library::{Card, Library, Machine, Session, VERSION, legacy};
use crate::features::agent_bench::RetainedItem;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Reads a saved library value (migrating v1 one-session-per-row entries into
/// cards).
pub(super) fn read_library(saved: Value) -> Option<Library> {
    let version = saved.get("version").and_then(|v| v.as_u64())?;
    let library = match version {
        1 => serde_json::from_value::<legacy::Library>(saved)
            .ok()?
            .into_cards(),
        2 | 3 => serde_json::from_value::<Library>(saved).ok()?,
        _ => return None,
    };
    let mut library = library.normalized();
    for card in &mut library.cards {
        if card.single_chat().is_some()
            && let Some(name) = card.name.take().filter(|name| !name.trim().is_empty())
        {
            let chat = &mut card.sessions[0];
            chat.title = name;
            chat.import_name = true;
        }
    }
    Some(library)
}

/// Serializes `library` for storage, dropping unsent drafts and empty cards.
pub(super) fn to_saved(library: &Library) -> Option<Value> {
    let mut saved = library.clone();
    saved.version = VERSION;
    for card in &mut saved.cards {
        card.retain(|c| !c.is_draft());
    }
    saved.cards.retain(|c| !c.sessions.is_empty());
    serde_json::to_value(saved).ok()
}

/// Reads a `sessionId -> updated_at_ms` map from `agent-runtime/conversations.json`
/// so already-saved local libraries that predate `updated_at_ms` get their real
/// timestamps backfilled off the main thread.
pub(super) fn read_conversation_timestamps_bytes(
    bytes: &[u8],
) -> std::collections::HashMap<String, i64> {
    let Ok(records) = serde_json::from_slice::<Value>(bytes) else {
        return std::collections::HashMap::new();
    };
    records
        .get("records")
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let thread = r.get("sessionId").and_then(|v| v.as_str())?;
            let at = r
                .get("updatedAt")
                .and_then(|v| v.as_str())
                .and_then(crate::clock::date_parse)?;
            Some((thread.to_owned(), at))
        })
        .collect()
}

/// Imports earlier conversations from raw JSON bytes of
/// `agent-runtime/conversations.json`.
pub(super) fn import_conversations_bytes(bytes: &[u8], home: &Path) -> Option<Vec<Card>> {
    let records: Value = serde_json::from_slice(bytes).ok()?;
    Some(import_conversations(&records, home))
}

/// The app's own conversations before the sidebar kept a library
/// (`agent-runtime/conversations.json`), newest first, one loose card each:
/// each session keeps its folder (none when it worked in `home`). Archived ones
/// stay out.
pub(super) fn import_conversations(records: &Value, home: &Path) -> Vec<Card> {
    use crate::agent::contract::runtime::Runtime;
    let mut found: Vec<(&str, Card)> = records
        .get("records")
        .and_then(|r| r.as_array())
        .into_iter()
        .flatten()
        .filter(|r| r.get("origin").and_then(|o| o.as_str()) == Some("puppyone"))
        .filter(|r| r.get("archivedAt").is_none_or(|a| a.is_null()))
        .filter_map(|r| {
            let text = |key: &str| r.get(key).and_then(|v| v.as_str());
            let (thread, runtime_id) = (text("sessionId")?, text("runtimeId")?);
            let local_id =
                crate::features::local_agents::local_agent_id_for_agent_chat_runtime(runtime_id);
            let runtime = Runtime::from_icon_key(&local_id)
                .unwrap_or(Runtime::PUPPYONE)
                .to_provider_id();
            let folder = text("workspaceRoot")
                .map(PathBuf::from)
                .filter(|root| root != home);
            let mut title = text("title").unwrap_or_default().trim().to_owned();
            let stand_in = title
                .strip_suffix(" session")
                .map(|name| name.strip_prefix("New ").unwrap_or(name).to_owned());
            if (title.is_empty() || stand_in.is_some())
                && let Some(at) = text("updatedAt").and_then(crate::clock::date_parse)
            {
                let agent = stand_in.unwrap_or_else(|| {
                    r.get("runtime")
                        .and_then(|r| r.get("displayName"))
                        .and_then(|n| n.as_str())
                        .unwrap_or("Agent")
                        .to_owned()
                });
                title = format!(
                    "{agent} · {}",
                    crate::platform::locale_format::month_day_time(at)
                );
            }
            let mut session = Session::draft(folder);
            session.title = title;
            session.updated_at_ms = text("updatedAt").and_then(crate::clock::date_parse);
            session.saved = Some(RetainedItem::Chat {
                runtime,
                thread: Some(thread.to_owned()),
                runtime_id: Some(runtime_id.to_owned()),
            });
            Some((
                text("updatedAt").unwrap_or_default(),
                Card::of(Machine::Local, None, session),
            ))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(a.0));
    found.into_iter().map(|(_, c)| c).collect()
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/sessions/persistence.rs"]
mod unit_tests;
