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
    Some(library.normalized())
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
            session.title = title.clone();
            session.updated_at_ms = text("updatedAt").and_then(crate::clock::date_parse);
            session.saved = Some(RetainedItem::Chat {
                runtime,
                thread: Some(thread.to_owned()),
                title,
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
mod unit_tests {
    use super::*;
    use crate::agent::contract::runtime::Runtime;
    use crate::app::sessions::{arrangement::Arrangement, library::Place};

    fn session(title: &str) -> Session {
        let mut c = Session::draft(None);
        c.title = title.into();
        c.saved = Some(RetainedItem::Chat {
            runtime: Runtime::from_static("codex").to_provider_id(),
            thread: Some(format!("thread-{title}")),
            title: title.into(),
            runtime_id: Some("codex".into()),
        });
        c
    }

    fn card(title: &str) -> Card {
        Card::of(Machine::Local, None, session(title))
    }

    fn titles(library: &Library, place: &Place) -> Vec<String> {
        library
            .cards
            .iter()
            .filter(|c| c.place() == *place)
            .filter_map(|c| c.title().map(str::to_owned))
            .collect()
    }

    #[test]
    fn cards_saved_without_a_layout_read_as_columns() {
        let mut l = Library::default();
        let a = card("a");
        let ia = a.id.clone();
        l.insert_first(a);
        assert!(l.add_session(&ia, session("b"), None));
        let mut saved = to_saved(&l).unwrap();
        saved["cards"][0].as_object_mut().unwrap().remove("layout");
        let back = read_library(saved).unwrap();
        let card = back.card(&ia).unwrap();
        let ids: Vec<&str> = card.sessions.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(card.layout(), Arrangement::columns(ids).unwrap());
        let names: Vec<&str> = card.sessions.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn a_card_keeps_saving_its_sessions_as_chats() {
        let mut l = Library::default();
        let a = card("a");
        let ia = a.id.clone();
        l.insert_first(a);
        let saved = to_saved(&l).unwrap();
        assert_eq!(saved["cards"][0]["chats"][0]["title"], "a");
        assert!(saved["cards"][0].get("sessions").is_none());
        let back = read_library(saved).unwrap();
        assert_eq!(back.card(&ia).unwrap().sessions.len(), 1);
    }

    #[test]
    fn a_folded_space_is_saved_folded() {
        let mut l = Library::default();
        let work = l.add_space(Machine::Local, "Work".into());
        let home = l.add_space(Machine::Local, "Home".into());
        l.insert_first(card("a"));
        assert!(l.fold_space(&work, true));
        assert!(!l.fold_space(&work, true), "already folded");
        let saved = to_saved(&l).unwrap();
        let back = read_library(saved.clone()).unwrap();
        assert!(back.space(&work).unwrap().folded);
        assert!(!back.space(&home).unwrap().folded);
        let open_space = saved["spaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == home.as_str())
            .unwrap();
        assert!(
            open_space.get("folded").is_none(),
            "an open Space saves as before"
        );
    }

    #[test]
    fn earlier_conversations_come_in_newest_first_with_their_folders() {
        let home = PathBuf::from("/Users/me");
        let records = serde_json::json!({ "version": 2, "records": [
            { "sessionId": "a", "workspaceRoot": "/Users/me/project", "runtimeId": "codex",
              "title": "Fix login", "origin": "puppyone", "updatedAt": "2026-11-29T10:00:00Z" },
            { "sessionId": "b", "workspaceRoot": "/Users/me", "runtimeId": "claude",
              "title": "Weekly report", "origin": "puppyone", "updatedAt": "2026-11-30T10:00:00Z" },
            { "sessionId": "c", "workspaceRoot": "/Users/me", "runtimeId": "codex",
              "title": "From the terminal", "origin": "external", "updatedAt": "2026-11-30T11:00:00Z" },
            { "sessionId": "d", "workspaceRoot": "/Users/me", "runtimeId": "codex",
              "title": "Gone", "origin": "puppyone", "updatedAt": "2026-11-30T12:00:00Z",
              "archivedAt": "2026-11-30T12:30:00Z" }
        ]});
        let cards = import_conversations(&records, &home);
        let names: Vec<&str> = cards.iter().map(|c| c.title().unwrap()).collect();
        assert_eq!(names, ["Weekly report", "Fix login"]);
        assert_eq!(cards[0].sessions[0].folder, None);
        assert_eq!(
            cards[1].sessions[0].folder.as_deref(),
            Some(Path::new("/Users/me/project"))
        );
        assert!(matches!(
            &cards[0].sessions[0].saved,
            Some(RetainedItem::Chat { runtime, thread: Some(t), .. }) if runtime == "claude" && t == "b"
        ));
        let stand_in = serde_json::json!({ "records": [
            { "sessionId": "e", "workspaceRoot": "/Users/me", "runtimeId": "codex",
              "runtime": { "displayName": "Codex" }, "title": "Codex session",
              "origin": "puppyone", "updatedAt": "2026-11-30T10:00:00Z" }
        ]});
        let named = import_conversations(&stand_in, &home);
        assert!(named[0].title().unwrap().starts_with("Codex · "));
    }

    #[test]
    fn panels_round_trip_alongside_a_chat_without_a_runtime_or_provider() {
        let mut library = Library::default();
        let card = card("chat");
        let id = card.id.clone();
        library.insert_first(card);
        let mut session = Session::draft(None);
        let item = RetainedItem::Panel {
            package: "desk".into(),
            panel: "poster".into(),
            instance: "42".into(),
        };
        session.saved = Some(item.clone());
        let session_id = session.id.clone();
        assert!(library.add_session(&id, session, None));
        let restored = read_library(to_saved(&library).unwrap()).unwrap();
        assert_eq!(restored.card(&id).unwrap().sessions.len(), 2);
        assert_eq!(
            restored.session(&session_id).unwrap().saved.as_ref(),
            Some(&item)
        );
        assert_eq!(item.provider_icon_key(), None);
        assert!(!item.is_removed_provider());
    }

    #[test]
    fn saved_library_leaves_new_sessions_out_and_reads_version_one() {
        let mut l = Library::default();
        let a = card("a");
        let ia = a.id.clone();
        l.insert_first(a);
        assert!(l.add_session(&ia, Session::draft(None), None));
        l.insert_first(Card::of(Machine::Local, None, Session::draft(None)));
        let mut b = card("b");
        b.space = Some("gone".into());
        l.cards.push(b);
        let back = read_library(to_saved(&l).unwrap()).unwrap();
        let loose = Place::loose(Machine::Local);
        assert_eq!(titles(&back, &loose), ["a", "b"]);
        assert_eq!(back.card(&ia).unwrap().sessions.len(), 1);
        assert!(read_library(serde_json::json!({ "version": 9 })).is_none());

        let v1 = serde_json::json!({ "version": 1, "spaces": [], "archived": [], "elements": [
            { "id": "e1", "machine": "local", "space": null, "folder": "/tmp", "title": "Old",
              "chat": { "Chat": { "runtime": "Codex", "thread": "t1", "title": "Old", "runtime_id": "codex" } } }
        ]});
        let migrated = read_library(v1).unwrap();
        let card = migrated.card("e1").unwrap();
        assert_eq!(card.title(), Some("Old"));
        assert_eq!(card.sessions[0].folder.as_deref(), Some(Path::new("/tmp")));
        assert!(!card.sessions[0].is_draft());
    }

    #[test]
    fn v2_local_libraries_migrate_and_v3_roundtrips_cloud_machines() {
        // v2 saved JSON with `"machine": "local"` loads losslessly under v3.
        let v2 = serde_json::json!({
            "version": 2,
            "spaces": [{ "id": "sp1", "name": "Sprint", "machine": "local" }],
            "cards": [{
                "id": "c1",
                "machine": "local",
                "space": "sp1",
                "chats": [{
                    "id": "s1",
                    "folder": "/tmp/repo",
                    "title": "Fix bug",
                    "saved": { "Chat": { "runtime": "Codex", "thread": "t1", "title": "Fix bug", "runtime_id": "codex" } }
                }]
            }],
            "archived": []
        });
        let restored_v2 = read_library(v2).unwrap();
        assert_eq!(restored_v2.spaces_of(&Machine::Local).count(), 1);
        assert_eq!(restored_v2.card("c1").unwrap().machine, Machine::Local);

        // v3 saves and restores Cloud Machines (`Personal Machine` / `Team Machine`) with `cloud_project`.
        let mut l = Library::default();
        let team = Machine::cloud("org-team-42");
        let space = l.add_space(team.clone(), "Release".into());
        let mut s = Session::cloud_draft("proj-cloud-7");
        s.title = "Deploy check".into();
        s.saved = session("Deploy check").saved;
        let card = Card::of(team.clone(), Some(space.clone()), s);
        let card_id = card.id.clone();
        l.insert_first(card);

        let saved = to_saved(&l).unwrap();
        assert_eq!(saved["version"], 3);
        assert_eq!(saved["spaces"][0]["machine"], "cloud:org-team-42");
        assert_eq!(saved["cards"][0]["machine"], "cloud:org-team-42");
        assert_eq!(
            saved["cards"][0]["chats"][0]["cloud_project"],
            "proj-cloud-7"
        );

        let back = read_library(saved).unwrap();
        assert_eq!(back.spaces_of(&team).count(), 1);
        let restored = back.card(&card_id).unwrap();
        assert_eq!(restored.machine, team);
        assert_eq!(restored.space.as_deref(), Some(space.as_str()));
        assert_eq!(
            restored.sessions[0].cloud_project.as_deref(),
            Some("proj-cloud-7")
        );
    }
}
