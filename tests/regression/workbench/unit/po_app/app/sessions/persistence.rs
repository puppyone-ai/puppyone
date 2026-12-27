use super::*;
use crate::agent::contract::runtime::Runtime;
use crate::app::sessions::{arrangement::Arrangement, library::Place};

fn session(title: &str) -> Session {
    let mut c = Session::draft(None);
    c.title = title.into();
    c.saved = Some(RetainedItem::Chat {
        runtime: Runtime::from_static("codex").to_provider_id(),
        thread: Some(format!("thread-{title}")),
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
fn chat_title_upgrades_an_old_manual_label_without_serializing_a_second_title() {
    let mut original = Library::default();
    let mut row = card("Host summary");
    row.name = Some("My name".into());
    original.insert_first(row);
    let mut old = to_saved(&original).unwrap();
    old["cards"][0]["chats"][0]["saved"]["Chat"]["title"] = "Stale prompt".into();
    let mut library = read_library(old).unwrap();
    let chat = library.cards[0].sessions[0].clone();
    assert_eq!(chat.title, "My name");
    assert!(chat.import_name);
    assert!(library.cards[0].name.is_none());
    assert!(!library.cards[0].sessions[0].set_record_title("Old summary"));
    // Offline before the acknowledgement. Retry the same write on restart.
    let pending = to_saved(&library).unwrap();
    assert!(
        pending["cards"][0]["chats"][0]["saved"]["Chat"]
            .get("title")
            .is_none()
    );
    let mut restored = read_library(pending).unwrap();
    assert!(restored.accept_chat_title(&chat, "My name".into()));
    let saved = to_saved(&restored).unwrap();
    assert_eq!(saved.to_string().matches("My name").count(), 1);
    assert!(!saved.to_string().contains("import_name"));
    assert_eq!(
        read_library(saved).unwrap().cards[0].title(),
        Some("My name")
    );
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
fn legacy_client_origin_is_ignored_without_changing_a_split_card_or_its_agent() {
    let mut library = Library::default();
    let a = card("a");
    let id = a.id.clone();
    library.insert_first(a);
    assert!(library.add_session(&id, session("b"), None));
    let expected = to_saved(&library).unwrap();
    let mut legacy = expected.clone();
    legacy["cards"][0]["chats"][1]["remote_initiated"] = true.into();
    let restored = read_library(legacy).unwrap();
    assert_eq!(restored.card(&id), library.card(&id));
    assert_eq!(to_saved(&restored).unwrap(), expected);
}

#[test]
fn peer_updates_reuse_local_chats_and_never_mark_their_origin() {
    use crate::features::computers::LocalRemoteSessionInfo;
    use po_client::application::computers::session_status::RemoteSessionState;

    let mut library = Library::default();
    let mut existing = card("existing");
    existing.sessions[0].folder = Some(PathBuf::from("/work"));
    library.insert_first(existing);
    let before = to_saved(&library).unwrap();
    let update = |id: &str| LocalRemoteSessionInfo {
        session_id: id.into(),
        workspace_root: PathBuf::from("/work"),
        state: RemoteSessionState::Running,
        occurred_at: String::new(),
    };
    assert!(!library.reconcile_local_server_sessions(&[update("thread-existing")]));
    assert_eq!(to_saved(&library).unwrap(), before);

    let observations = [update("thread-existing"), update("thread-new")];
    assert!(library.reconcile_local_server_sessions(&observations));
    assert!(!library.reconcile_local_server_sessions(&observations));
    let saved = to_saved(&library).unwrap();
    let restored = read_library(saved.clone()).unwrap();
    assert_eq!(restored.cards.len(), 2);
    assert_eq!(restored.cards[0], library.cards[0]);
    let new = &restored.cards[1].sessions[0];
    assert_eq!(new.machine(), Machine::Local);
    assert_eq!(new.folder.as_deref(), Some(Path::new("/work")));
    assert_eq!(new.thread_id(), Some("thread-new"));
    assert!(
        saved["cards"][1]["chats"][0]
            .get("remote_initiated")
            .is_none()
    );
}

#[test]
fn recent_sends_survive_restore_without_rewriting_legacy_order_or_spaces() {
    let mut library = Library::default();
    library.insert_last(card("first"));
    library.insert_last(card("second"));
    let legacy = to_saved(&library).unwrap();
    let mut library = read_library(legacy).unwrap();
    let first = library.cards[0].sessions[0].id.clone();
    let second = library.cards[1].sessions[0].id.clone();
    assert_eq!(library.session(&first).unwrap().sent_order, None);
    assert!(library.record_send(&second));
    let place = Place::loose(Machine::Local);
    assert_eq!(titles(&library, &place), ["second", "first"]);
    library.session_mut(&first).unwrap().updated_at_ms = Some(i64::MAX);
    let mut restored = read_library(to_saved(&library).unwrap()).unwrap();
    assert_eq!(restored.session(&second).unwrap().sent_order, Some(1));
    assert_eq!(restored.session(&first).unwrap().sent_order, None);
    assert_eq!(titles(&restored, &place), ["second", "first"]);
    assert!(restored.record_send(&first));
    assert_eq!(restored.session(&first).unwrap().sent_order, Some(2));
    assert_eq!(titles(&restored, &place), ["first", "second"]);
    let dragged = restored.card_of(&second).unwrap().id.clone();
    assert!(restored.move_to(&dragged, place.clone(), None));
    assert_eq!(titles(&restored, &place), ["second", "first"]);
    assert_eq!(restored.session(&second).unwrap().sent_order, Some(1));
    assert!(restored.spaces.is_empty());
}

#[test]
fn a_folded_space_is_saved_folded() {
    let mut l = Library::default();
    let work = l.add_session_group(Machine::Local, "Work".into());
    let home = l.add_session_group(Machine::Local, "Home".into());
    l.insert_first(card("a"));
    assert!(l.fold_session_group(&work, true));
    assert!(!l.fold_session_group(&work, true), "already folded");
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
    assert_eq!(restored_v2.session_groups_of(&Machine::Local).count(), 1);
    assert_eq!(restored_v2.card("c1").unwrap().machine, Machine::Local);

    // v3 saves and restores Cloud Machines (`Personal Machine` / `Team Machine`) with `cloud_project`.
    let mut l = Library::default();
    let team = Machine::cloud("org-team-42");
    let space = l.add_session_group(team.clone(), "Release".into());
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
    assert_eq!(back.session_groups_of(&team).count(), 1);
    let restored = back.card(&card_id).unwrap();
    assert_eq!(restored.machine, team);
    assert_eq!(restored.space.as_deref(), Some(space.as_str()));
    assert_eq!(
        restored.sessions[0].cloud_project.as_deref(),
        Some("proj-cloud-7")
    );
}
