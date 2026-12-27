use super::*;
use crate::agent::contract::runtime::Runtime;
use crate::app::sessions::arrangement::Arrangement;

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
        .rows(place)
        .map(|c| c.title().unwrap_or_default().to_owned())
        .collect()
}
fn sessions(library: &Library, card: &str) -> Vec<String> {
    library
        .card(card)
        .unwrap()
        .sessions
        .iter()
        .map(|c| c.title.clone())
        .collect()
}

#[test]
fn applying_server_groups_preserves_layout_and_fold_and_publishes_only_user_edits() {
    use crate::app::sessions::projects::ProjectView;
    use po_contracts::agent::contract::chat_directory::{
        ChatProject, ProjectDirectory, ProjectEdit, ProjectKind,
    };
    use po_contracts::agent::contract::session_port::SessionSummary;
    let mut library = Library::default();
    let mut row = card("notes");
    row.sessions[0].folder = Some("/work".into());
    let id = row.id.clone();
    let original = row.sessions.clone();
    library.insert_first(row);
    let mut view = ProjectView::default();
    let (wake, _rx) = async_channel::bounded(1);
    view.wake = Some(wake);
    let index = ProjectDirectory {
        projects: vec![ChatProject {
            id: "project".into(),
            name: "Review".into(),
            kind: ProjectKind::Custom,
        }],
        sessions: vec![SessionSummary {
            id: "thread-notes".into(),
            project_id: Some("project".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    view.install(&Machine::Local, &mut library, index.clone());
    library.fold_session_group("project", true);
    view.capture(&Machine::Local, &library);
    assert!(view.pending.is_empty());
    view.install(&Machine::Local, &mut library, index);
    assert!(library.space("project").unwrap().folded);
    assert_eq!(library.card(&id).unwrap().space.as_deref(), Some("project"));
    library.rename_session_group("project", "New");
    library.move_to(&id, Place::loose(Machine::Local), None);
    view.capture(&Machine::Local, &library);
    view.capture(&Machine::Local, &library);
    assert_eq!(
        view.pending,
        vec![
            ProjectEdit::Rename {
                id: "project".into(),
                name: "New".into()
            },
            ProjectEdit::Assign {
                session: "thread-notes".into(),
                project: None
            }
        ]
    );
    assert_eq!(library.card(&id).unwrap().sessions, original);
}

#[test]
fn history_confirms_a_status_card_without_moving_it_or_overwriting_another_path() {
    use crate::agent::contract::session_port::SessionSummary;
    use po_client::application::computers::session_status::RemoteSessionEntry;
    use po_client::application::computers::session_status::RemoteSessionState;
    let mut library = Library::default();
    let status = RemoteSessionEntry {
        device_id: "studio".into(),
        folder_id: "notes".into(),
        session_id: "one".into(),
        state: RemoteSessionState::Running,
        generation: 1,
        revision: 1,
        occurred_at: String::new(),
        title: None,
    };
    library.reconcile_remote_server_sessions("studio", &[status], |_| false);
    let id = library.cards[0].id.clone();
    assert!(library.cards[0].is_remote_placeholder());
    let history = [SessionSummary {
        id: "one".into(),
        title: Some("From Windows".into()),
        provider_id: Some("on-windows".into()),
        ..Default::default()
    }];
    assert!(!library.merge_remote_history("studio", "other", &history));
    assert!(library.cards[0].is_remote_placeholder());
    assert!(library.merge_remote_history("studio", "notes", &history));
    assert!(!library.cards[0].is_remote_placeholder());
    assert!(!library.merge_remote_history("studio", "notes", &history));
    assert!(!library.merge_remote_history("studio", "notes", &[]));
    assert!(
        !library
            .reconcile_remote_server_sessions("studio", &[], |_| false)
            .0
    );
    assert_eq!(library.cards.len(), 1);
    let card = library.card(&id).unwrap();
    assert_eq!(card.title(), Some("From Windows"));
    assert!(matches!(
        &card.sessions[0].saved,
        Some(RetainedItem::Chat {runtime_id: Some(id), ..}) if id == "on-windows"
    ));
    assert!(library.merge_remote_history("second", "notes", &history));
    assert_eq!(library.cards.len(), 2);
    assert_eq!(library.cards[1].machine, Machine::remote("second"));
    assert!(library.remove_card(&id));
    let mut restored: Library =
        serde_json::from_slice(&serde_json::to_vec(&library).unwrap()).unwrap();
    assert!(!restored.merge_remote_history("studio", "notes", &history));
    assert_eq!(restored.cards.len(), 1);
    assert_eq!(restored.cards[0].machine, Machine::remote("second"));
}

#[test]
fn history_ignores_invalid_and_archived_entries_and_leaves_drafts_alone() {
    use crate::agent::contract::session_port::SessionSummary;
    let mut library = Library::default();
    let draft = Card::of(
        Machine::remote("pc"),
        None,
        Session::remote_draft("pc", "home"),
    );
    library.cards.push(draft.clone());
    let history = [
        SessionSummary::default(),
        SessionSummary {
            id: "archived".into(),
            archived: true,
            ..Default::default()
        },
        SessionSummary {
            id: "new".into(),
            ..Default::default()
        },
    ];
    assert!(library.merge_remote_history("pc", "home", &history));
    assert_eq!(library.cards.len(), 2);
    assert_eq!(library.cards[0], draft);
    assert_eq!(library.cards[1].sessions[0].thread_id(), Some("new"));
    assert!(!draft.is_remote_placeholder());
    assert!(!library.cards[1].is_remote_placeholder());
    assert!(
        !library
            .reconcile_remote_server_sessions("pc", &[], |_| false)
            .0
    );
}

#[test]
fn status_updates_cannot_retarget_an_existing_conversation() {
    use po_client::application::computers::session_status::RemoteSessionEntry;
    use po_client::application::computers::session_status::RemoteSessionState;
    let mut library = Library::default();
    let mut entry = RemoteSessionEntry {
        device_id: "studio".into(),
        folder_id: "notes".into(),
        session_id: "one".into(),
        state: RemoteSessionState::Running,
        generation: 1,
        revision: 1,
        occurred_at: String::new(),
        title: Some("Original".into()),
    };
    assert!(
        library
            .reconcile_remote_server_sessions("studio", &[entry.clone()], |_| false)
            .0
    );
    assert!(!library.cards[0].is_remote_placeholder());
    entry.folder_id = "other".into();
    entry.title = Some("Unrelated".into());
    assert!(
        !library
            .reconcile_remote_server_sessions("studio", &[entry], |_| false)
            .0
    );
    let session = &library.cards[0].sessions[0];
    assert_eq!(session.remote_folder.as_deref(), Some("notes"));
    assert_eq!(session.title, "Original");
    let id = session.id.clone();
    assert!(
        !library
            .reconcile_remote_server_sessions("studio", &[], |s| s == id)
            .0
    );
    let (changed, removed) = library.reconcile_remote_server_sessions("studio", &[], |_| false);
    assert!(changed);
    assert_eq!(removed, vec![id]);
    assert!(library.cards.is_empty());
}

#[test]
fn new_cards_come_first_in_their_place() {
    let mut l = Library::default();
    l.insert_first(card("a"));
    l.insert_first(card("b"));
    let space = l.add_session_group(Machine::Local, "work".into());
    let mut c = card("c");
    c.space = Some(space.clone());
    l.insert_first(c);
    let loose = Place::loose(Machine::Local);
    assert_eq!(titles(&l, &loose), ["b", "a"]);
    let in_space = Place {
        machine: Machine::Local,
        space: Some(space),
    };
    assert_eq!(titles(&l, &in_space), ["c"]);
}

#[test]
fn chat_title_has_no_single_card_override() {
    let mut l = Library::default();
    let c = card("?");
    let card_id = c.id.clone();
    l.insert_first(c);
    assert_eq!(l.card(&card_id).unwrap().title(), Some("?"));

    // Async auto-summary updates session.title -> sidebar card title updates live.
    l.card_mut(&card_id).unwrap().sessions[0].title = "排查 OAuth 刷新死锁".into();
    assert_eq!(
        l.card(&card_id).unwrap().title(),
        Some("排查 OAuth 刷新死锁")
    );

    assert!(!l.rename_card(&card_id, "Separate label"));
    let chat = l.card(&card_id).unwrap().sessions[0].clone();
    assert!(l.accept_chat_title(&chat, "登录死锁专项".into()));
    let row = l.card(&card_id).unwrap();
    assert_eq!(row.title(), Some("登录死锁专项"));
    assert!(row.name.is_none());
    assert_eq!(row.title(), row.sessions[0].chat_title());
    let mut stale = chat;
    stale.folder = Some("/another".into());
    assert!(!l.accept_chat_title(&stale, "Stale".into()));
}

#[test]
fn cards_move_between_places_and_before_others() {
    let mut l = Library::default();
    let space = l.add_session_group(Machine::Local, "work".into());
    let (a, b, c) = (card("a"), card("b"), card("c"));
    let (ia, ib, ic) = (a.id.clone(), b.id.clone(), c.id.clone());
    l.insert_first(c);
    l.insert_first(b);
    l.insert_first(a);
    let loose = Place::loose(Machine::Local);
    let in_space = Place {
        machine: Machine::Local,
        space: Some(space.clone()),
    };
    assert!(l.move_to(&ic, loose.clone(), Some(&ia)));
    assert_eq!(titles(&l, &loose), ["c", "a", "b"]);
    assert!(l.move_to(&ia, in_space.clone(), None));
    assert!(l.move_to(&ib, in_space.clone(), Some(&ia)));
    assert_eq!(titles(&l, &in_space), ["b", "a"]);
    assert!(l.move_to(&ib, loose.clone(), None));
    assert_eq!(titles(&l, &loose), ["b", "c"]);
    let nowhere = Place {
        machine: Machine::Local,
        space: Some("missing".into()),
    };
    assert!(!l.move_to(&ib, nowhere, None));
}

#[test]
fn sessions_team_up_rearrange_and_come_out() {
    let mut l = Library::default();
    let (a, b, c) = (card("a"), card("b"), card("c"));
    let (ia, ib, ic) = (a.id.clone(), b.id.clone(), c.id.clone());
    let session_b = b.sessions[0].id.clone();
    l.insert_first(c);
    l.insert_first(b);
    l.insert_first(a);
    // Card b's session joins card a, and card b goes.
    assert!(l.merge(&ib, &ia, None));
    assert!(l.card(&ib).is_none());
    assert_eq!(sessions(&l, &ia), ["a", "b"]);
    // Card c's session moves in on b's left; c, left empty, goes.
    let session_c = l.card(&ic).unwrap().sessions[0].id.clone();
    assert!(l.move_session(&session_c, &ia, Some((&session_b, Edge::Left))));
    assert!(l.card(&ic).is_none());
    assert_eq!(sessions(&l, &ia), ["a", "c", "b"]);
    // Rearranged within the card: b under c, then c last again.
    assert!(l.move_session(&session_b, &ia, Some((&session_c, Edge::Bottom))));
    assert_eq!(sessions(&l, &ia), ["a", "c", "b"]);
    assert!(matches!(
        l.card(&ia).unwrap().layout(),
        Arrangement::Split { ref parts, .. } if parts.len() == 2
    ));
    assert!(l.move_session(&session_b, &ia, Some((&session_c, Edge::Left))));
    assert_eq!(sessions(&l, &ia), ["a", "b", "c"]);
    // Nothing lands on itself.
    assert!(!l.move_session(&session_b, &ia, Some((&session_b, Edge::Top))));
    // Taken out: a card of its own right after the one it left.
    let out = l.take_out(&session_b, None).unwrap();
    assert_eq!(sessions(&l, &ia), ["a", "c"]);
    let loose = Place::loose(Machine::Local);
    assert_eq!(titles(&l, &loose), ["a", "b"]);
    assert_eq!(sessions(&l, &out), ["b"]);
    // A session alone in its card has nothing to come out of.
    assert!(l.take_out(&session_b, None).is_none());
    // A full card takes no more.
    for n in 0..4 {
        assert!(l.add_session(&ia, session(&format!("n{n}")), None));
    }
    assert!(!l.add_session(&ia, session("too many"), None));
    assert!(!l.merge(&out, &ia, None));
}

#[test]
fn removing_card_and_space_drops_them_directly() {
    let mut l = Library::default();
    let space = l.add_session_group(Machine::Local, "work".into());
    let other = l.add_session_group(Machine::Local, "home".into());
    let mut a = card("a");
    a.space = Some(space.clone());
    let ia = a.id.clone();
    l.insert_first(a);
    let mut b = card("b");
    b.space = Some(other.clone());
    l.insert_first(b);
    l.insert_first(Card::of(
        Machine::Local,
        Some(other.clone()),
        Session::draft(None),
    ));

    assert!(l.remove_card(&ia));
    assert!(l.card(&ia).is_none());
    assert!(!l.remove_card(&ia));
    assert!(l.remove_session_group(&other));
    assert_eq!(l.spaces.len(), 1);
    assert!(l.cards.is_empty(), "the Space's cards leave with it");
    assert!(l.dismissed_cloud.is_empty());
}

#[test]
fn cloud_and_local_machines_keep_independent_spaces_and_cards() {
    let mut l = Library::default();
    let personal = Machine::cloud("org-personal");
    let team = Machine::cloud("org-team");

    let local_space = l.add_session_group(Machine::Local, "Local work".into());
    let cloud_space = l.add_session_group(personal.clone(), "Cloud sprint".into());
    let team_space = l.add_session_group(team.clone(), "Team launch".into());

    let local_card = Card::of(Machine::Local, Some(local_space.clone()), session("l1"));
    let cloud_session = {
        let mut s = Session::cloud_draft("proj-1");
        s.title = "c1".into();
        s.saved = session("c1").saved;
        s
    };
    let cloud_card = Card::of(personal.clone(), Some(cloud_space.clone()), cloud_session);
    let local_id = local_card.id.clone();
    let cloud_id = cloud_card.id.clone();
    l.insert_first(local_card);
    l.insert_first(cloud_card);

    assert_eq!(l.session_groups_of(&Machine::Local).count(), 1);
    assert_eq!(l.session_groups_of(&personal).count(), 1);
    assert_eq!(l.session_groups_of(&team).count(), 1);
    assert_eq!(
        l.session_groups_of(&personal).next().unwrap().name,
        "Cloud sprint"
    );
    assert_eq!(
        l.session_groups_of(&team).next().unwrap().name,
        "Team launch"
    );

    // Cards cannot be moved or merged across different Machines.
    assert!(!l.move_to(
        &local_id,
        Place {
            machine: personal.clone(),
            space: Some(cloud_space.clone()),
        },
        None,
    ));
    assert!(!l.move_to(
        &cloud_id,
        Place {
            machine: team.clone(),
            space: Some(team_space),
        },
        None,
    ));
    assert!(!l.merge(&local_id, &cloud_id, None));

    // Moving within the same Cloud Machine works identically to Local.
    assert!(l.move_to(&cloud_id, Place::loose(personal.clone()), None));
    assert_eq!(l.card(&cloud_id).unwrap().space, None);
    assert_eq!(l.card(&cloud_id).unwrap().machine, personal);

    // `move_session` and `take_out_at` also enforce the same-machine invariant.
    let local_session_id = l.card(&local_id).unwrap().sessions[0].id.clone();
    let cloud_session_id = l.card(&cloud_id).unwrap().sessions[0].id.clone();
    assert!(!l.move_session(&local_session_id, &cloud_id, None));
    assert!(!l.move_session(&cloud_session_id, &local_id, None));
    assert!(
        l.take_out_at(
            &cloud_session_id,
            Some(Place::loose(Machine::Local)),
            CardPlacement::Last,
        )
        .is_none()
    );
}

#[test]
fn take_out_at_inserts_between_cards_and_repositions_standalone_cards() {
    let mut l = Library::default();
    let loose = Place::loose(Machine::Local);
    let (a, b, c, d) = (card("a"), card("b"), card("c"), card("d"));
    let (ia, ib, ic, id) = (a.id.clone(), b.id.clone(), c.id.clone(), d.id.clone());
    let session_b = b.sessions[0].id.clone();
    l.insert_first(d);
    l.insert_first(c);
    l.insert_first(b);
    l.insert_first(a);
    // Combine `b` into `a` -> `[a+b, c, d]`.
    assert!(l.merge(&ib, &ia, None));
    assert_eq!(titles(&l, &loose), ["a", "c", "d"]);

    // Extract `b` BEFORE `d` (between `c` and `d`) -> `[a, c, b, d]`.
    let new_b = l
        .take_out_at(
            &session_b,
            Some(loose.clone()),
            CardPlacement::Before(id.clone()),
        )
        .unwrap();
    assert_ne!(new_b, ia);
    assert_eq!(titles(&l, &loose), ["a", "c", "b", "d"]);
    assert_eq!(sessions(&l, &ia), ["a"]);
    assert_eq!(sessions(&l, &new_b), ["b"]);

    // Re-combine `b` back into `a`, then extract `b` right BEFORE its own
    // multi-pane card `a` -> `[b, a, c, d]`.
    assert!(l.move_session(&session_b, &ia, None));
    assert_eq!(titles(&l, &loose), ["a", "c", "d"]);
    let new_b2 = l
        .take_out_at(
            &session_b,
            Some(loose.clone()),
            CardPlacement::Before(ia.clone()),
        )
        .unwrap();
    assert_eq!(titles(&l, &loose), ["b", "a", "c", "d"]);

    // Dragging already-standalone `b` AFTER `c` repositions it in place
    // (preserving its card id) -> `[a, c, b, d]`.
    let moved = l
        .take_out_at(
            &session_b,
            Some(loose.clone()),
            CardPlacement::After(ic.clone()),
        )
        .unwrap();
    assert_eq!(moved, new_b2);
    assert_eq!(titles(&l, &loose), ["a", "c", "b", "d"]);

    // Dropping already-standalone `b` at the exact gap it already occupies is a no-op.
    assert!(
        l.take_out_at(
            &session_b,
            Some(loose.clone()),
            CardPlacement::Before(id.clone())
        )
        .is_none()
    );
    assert!(
        l.take_out_at(
            &session_b,
            Some(loose.clone()),
            CardPlacement::After(ic.clone())
        )
        .is_none()
    );
    assert!(
        l.take_out_at(
            &session_b,
            Some(loose.clone()),
            CardPlacement::Before(new_b2.clone())
        )
        .is_none()
    );

    // Moving standalone `b` to `Last` puts it at the end -> `[a, c, d, b]`.
    let moved_last = l
        .take_out_at(&session_b, Some(loose.clone()), CardPlacement::Last)
        .unwrap();
    assert_eq!(moved_last, new_b2);
    assert_eq!(titles(&l, &loose), ["a", "c", "d", "b"]);
}

#[test]
fn reconcile_cloud_sessions_preserves_spaces_splits_and_removals() {
    let mut l = Library::default();
    let machine = Machine::cloud("project-a");
    let server_sessions = vec![
        po_client::cloud_access::chat_metadata::Session {
            id: "srv-team".into(),
            agent_id: "agent-1".into(),
            title: Some("Team Channel".into()),
            mode: "cloud_pi".into(),
            visibility: Some("project".into()),
            owner_user_id: None,
            owner_name: None,
            updated_at: "2026-12-03T02:00:00Z".into(),
        },
        po_client::cloud_access::chat_metadata::Session {
            id: "srv-priv".into(),
            agent_id: "agent-1".into(),
            title: Some("Private Review".into()),
            mode: "cloud_pi".into(),
            visibility: Some("private".into()),
            owner_user_id: None,
            owner_name: None,
            updated_at: "2026-12-03T01:00:00Z".into(),
        },
    ];

    assert!(l.reconcile_cloud_sessions("project-a", &server_sessions));
    let loose = Place::loose(machine.clone());
    let rows: Vec<&Card> = l.rows(&loose).collect();
    assert_eq!(rows.len(), 2);
    let team_card_id = rows
        .iter()
        .find(|c| c.sessions[0].thread_id() == Some("srv-team"))
        .unwrap()
        .id
        .clone();
    let priv_card_id = rows
        .iter()
        .find(|c| c.sessions[0].thread_id() == Some("srv-priv"))
        .unwrap()
        .id
        .clone();
    assert!(l.card(&team_card_id).unwrap().sessions[0].shared);
    assert!(!l.card(&priv_card_id).unwrap().sessions[0].shared);

    // User creates a Cloud Space, files Team Channel into it, and merges Private Review as a split pane.
    let space = l.add_session_group(machine.clone(), "Release Ops".into());
    assert!(l.move_to(
        &team_card_id,
        Place {
            machine: machine.clone(),
            space: Some(space.clone()),
        },
        None,
    ));
    assert!(l.merge(&priv_card_id, &team_card_id, None));
    assert_eq!(l.card(&team_card_id).unwrap().sessions.len(), 2);

    // Reconciling again with an updated server title updates in place WITHOUT breaking the Space or split Card.
    let mut updated = server_sessions.clone();
    updated[0].title = Some("Team Channel v2".into());
    assert!(l.reconcile_cloud_sessions("project-a", &updated));
    assert_eq!(l.cards.len(), 1);
    let card = l.card(&team_card_id).unwrap();
    assert_eq!(card.space.as_deref(), Some(space.as_str()));
    assert_eq!(card.sessions.len(), 2);
    assert_eq!(card.sessions[0].title, "Team Channel v2");

    // Removing the Card suppresses zombie re-insertion on future server polls.
    assert!(l.remove_card(&team_card_id));
    assert!(l.cards.is_empty());
    assert!(!l.reconcile_cloud_sessions("project-a", &updated));
    assert!(l.cards.is_empty());
}

#[test]
fn rehome_card_moves_unsent_draft_to_target_machine_and_space() {
    let mut l = Library::default();
    let draft = Card::of(Machine::Local, None, Session::draft(None));
    let id = draft.id.clone();
    l.insert_first(draft);

    let cloud = Machine::cloud("project-a");
    let cloud_space = l.add_session_group(cloud.clone(), "Sprint".into());
    assert!(l.rehome_card(&id, cloud.clone(), Some(cloud_space.clone())));
    let moved = l.card(&id).unwrap();
    assert_eq!(moved.machine, cloud);
    assert_eq!(moved.space.as_deref(), Some(cloud_space.as_str()));
    assert_eq!(l.rows(&Place::loose(Machine::Local)).count(), 0);
    assert_eq!(
        l.rows(&Place {
            machine: cloud,
            space: Some(cloud_space),
        })
        .count(),
        1
    );
}

#[test]
fn cloud_reconcile_tracks_owners_and_prunes_locked_teammate_tasks() {
    let mut l = Library::default();
    let sessions = vec![
        po_client::cloud_access::chat_metadata::Session {
            id: "alice-task".into(),
            agent_id: "agent-1".into(),
            title: Some("Alice's report".into()),
            mode: "cloud_pi".into(),
            visibility: Some("project".into()),
            owner_user_id: Some("user-alice".into()),
            owner_name: Some("Alice".into()),
            updated_at: "2026-12-04T02:00:00Z".into(),
        },
        po_client::cloud_access::chat_metadata::Session {
            id: "bob-task".into(),
            agent_id: "agent-1".into(),
            title: Some("Bob's draft".into()),
            mode: "cloud_pi".into(),
            visibility: Some("private".into()),
            owner_user_id: Some("user-bob".into()),
            owner_name: Some("Bob".into()),
            updated_at: "2026-12-04T01:00:00Z".into(),
        },
    ];
    assert!(l.reconcile_cloud_sessions("project-team", &sessions));
    let alice = l
        .cards
        .iter()
        .flat_map(|c| &c.sessions)
        .find(|s| s.thread_id() == Some("alice-task"))
        .unwrap();
    assert_eq!(alice.owner_user_id.as_deref(), Some("user-alice"));
    assert_eq!(alice.owner_name.as_deref(), Some("Alice"));
    assert!(alice.shared);

    // Bob toggles his own task visibility to shared.
    assert!(l.set_cloud_session_shared("project-team", "bob-task", true));
    assert!(
        l.cards
            .iter()
            .flat_map(|c| &c.sessions)
            .find(|s| s.thread_id() == Some("bob-task"))
            .unwrap()
            .shared
    );

    // Alice locks her task -> server omits `alice-task` from Bob's list.
    let present: HashSet<&str> = ["bob-task"].into_iter().collect();
    let pruned = l.prune_absent_teammate_cloud_sessions("project-team", "user-bob", &present);
    assert_eq!(pruned.len(), 1);
    assert_eq!(l.cards.len(), 1);
    assert_eq!(l.cards[0].sessions[0].thread_id(), Some("bob-task"));
}

#[test]
fn reconcile_cloud_computer_chats_keeps_the_cli_survives_persistence_and_respects_dismissal() {
    use crate::agent::contract::runtime::Runtime;
    use crate::agent::contract::session_port::SessionSummary;
    po_provider_catalog::install();

    let mut l = Library::default();
    let chats = vec![
        SessionSummary {
            id: "host-session-abc".into(),
            title: Some("你能操纵电脑吗?".into()),
            provider_id: Some("codex".into()),
            updated_at: "2026-12-07T01:00:05Z".into(),
            ..SessionSummary::default()
        },
        SessionSummary {
            id: "host-session-builtin".into(),
            title: Some("Built-in on Server".into()),
            provider_id: Some("puppyone-agent".into()),
            updated_at: "2026-12-07T01:00:01Z".into(),
            ..SessionSummary::default()
        },
        // Not one of the computer's agents: left alone.
        SessionSummary {
            id: "host-session-other".into(),
            provider_id: Some("unknown-external-agent".into()),
            ..SessionSummary::default()
        },
    ];
    assert!(l.reconcile_cloud_computer_chats("proj-bondi", &chats));
    assert_eq!(l.cards.len(), 2);
    let session = &l.cards[0].sessions[0];
    assert!(!session.is_draft());
    assert_eq!(
        session.updated_at_ms,
        crate::clock::date_parse("2026-12-07T01:00:05Z")
    );
    assert_eq!(
        session.saved,
        Some(RetainedItem::Chat {
            runtime: Runtime::from_static("codex").to_provider_id(),
            thread: Some("host-session-abc".into()),
            runtime_id: Some("codex".into()),
        })
    );
    assert_eq!(
        l.cards[1].sessions[0].thread_id(),
        Some("host-session-builtin")
    );

    // Hosted server reconciliation never overwrites or removes the Server's cards.
    let hosted = vec![po_client::cloud_access::chat_metadata::Session {
        id: "hosted-1".into(),
        agent_id: "agent-1".into(),
        title: Some("Hosted task".into()),
        mode: "cloud_pi".into(),
        visibility: Some("private".into()),
        owner_user_id: Some("user-me".into()),
        owner_name: None,
        updated_at: "2026-12-07T01:01:00Z".into(),
    }];
    assert!(l.reconcile_cloud_sessions("proj-bondi", &hosted));
    let present: HashSet<&str> = ["hosted-1"].into_iter().collect();
    assert!(
        l.prune_absent_teammate_cloud_sessions("proj-bondi", "user-me", &present)
            .is_empty()
    );
    assert_eq!(l.cards.len(), 3);

    // Persisting and reloading workbench library keeps the Codex card intact.
    let saved_json = super::super::persistence::to_saved(&l).expect("serializes");
    let reloaded = super::super::persistence::read_library(saved_json).expect("deserializes");
    let reloaded_chat = reloaded
        .cards
        .iter()
        .flat_map(|c| &c.sessions)
        .find(|s| s.thread_id() == Some("host-session-abc"))
        .expect("the CLI's card survives library persistence");
    assert_eq!(
        reloaded_chat.saved,
        Some(RetainedItem::Chat {
            runtime: Runtime::from_static("codex").to_provider_id(),
            thread: Some("host-session-abc".into()),
            runtime_id: Some("codex".into()),
        })
    );

    // Deleting the card records a tombstone so future reconciliation never resurrects it.
    let card_id = l
        .cards
        .iter()
        .find(|c| c.sessions[0].thread_id() == Some("host-session-abc"))
        .unwrap()
        .id
        .clone();
    assert!(l.remove_card(&card_id));
    assert!(!l.reconcile_cloud_computer_chats("proj-bondi", &chats));
    assert!(
        l.cards
            .iter()
            .all(|c| c.sessions[0].thread_id() != Some("host-session-abc"))
    );
}

#[test]
fn deduplicate_threads_and_ownership_guard_enforce_one_card_per_local_thread() {
    let mut l = Library::default();
    let mut s1 = Session::draft(None);
    s1.title = "再换一个稍微大点的题".into();
    s1.saved = Some(RetainedItem::Chat {
        runtime: Runtime::from_static("claude").to_provider_id(),
        thread: Some("48738ca3".into()),
        runtime_id: Some("claude".into()),
    });
    let mut s2 = Session::draft(None);
    s2.title = "再换一个稍微大点的题".into();
    s2.saved = Some(RetainedItem::Chat {
        runtime: Runtime::from_static("claude").to_provider_id(),
        thread: Some("48738ca3".into()),
        runtime_id: Some("claude".into()),
    });
    let mut s3 = Session::draft(None);
    s3.title = "质因数分解".into();
    s3.saved = Some(RetainedItem::Chat {
        runtime: Runtime::from_static("codex").to_provider_id(),
        thread: Some("dfe2f495".into()),
        runtime_id: Some("codex".into()),
    });
    let id1 = s1.id.clone();
    let id2 = s2.id.clone();
    l.cards.push(Card::of(Machine::Local, None, s1));
    l.cards.push(Card::of(Machine::Local, None, s2));
    l.cards.push(Card::of(Machine::Local, None, s3));

    assert!(l.thread_owned_by_other(&id2, &Machine::Local, "48738ca3"));
    assert!(!l.thread_owned_by_other(&id1, &Machine::Local, "nonexistent"));
    assert!(l.deduplicate_threads());
    assert_eq!(l.cards.len(), 2);
    assert_eq!(l.cards[0].sessions[0].id, id1);
    assert_eq!(l.cards[1].sessions[0].thread_id(), Some("dfe2f495"));
    assert!(!l.deduplicate_threads());
}

#[test]
fn cloud_identities_are_order_independent_and_converge_on_cloud_appearance() {
    use po_client::application::computers::identity::{COMPUTER_COLORS, ComputerBanner, ComputerShape};
    use po_client::cloud_access::projects::{ProjectAppearance, ProjectAppearanceBanner};

    let mut lib = Library::default();
    let order_ab = lib.resolve_computer_identities(&["proj-alpha", "proj-beta"]);
    let order_ba = lib.resolve_computer_identities(&["proj-beta", "proj-alpha"]);
    assert_eq!(order_ab["proj-alpha"], order_ba["proj-alpha"]);
    assert_eq!(order_ab["proj-beta"], order_ba["proj-beta"]);

    let entries = vec![CloudEntry {
        id: "proj-alpha".into(),
        name: "Trash Can".into(),
        appearance: Some(ProjectAppearance {
            version: 1,
            shape: Some("macpro13".into()),
            color: Some(format!("#{:06X}", COMPUTER_COLORS[5])),
            banner: Some(ProjectAppearanceBanner {
                kind: "neutral".into(),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    }];
    assert!(lib.sync_cloud_appearances(&entries));
    // Second sync with identical cloud data is a no-op.
    assert!(!lib.sync_cloud_appearances(&entries));

    let resolved = lib.resolve_computer_identities(&["proj-alpha"]);
    let alpha = &resolved["proj-alpha"];
    assert_eq!(alpha.shape, ComputerShape::MacPro13);
    assert_eq!(alpha.color, COMPUTER_COLORS[5]);
    assert_eq!(alpha.banner, Some(ComputerBanner::Neutral));
}

fn cloud_entry(id: &str, manage: bool, color: Option<u32>) -> CloudEntry {
    use po_client::cloud_access::projects::ProjectAppearance;
    CloudEntry {
        id: id.into(),
        name: id.into(),
        can_rename: manage,
        appearance: color.map(|c| ProjectAppearance {
            version: 1,
            shape: Some("macpro13".into()),
            color: Some(format!("#{c:06X}")),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn identity_colored(id: &str, color: u32) -> ComputerIdentity {
    ComputerIdentity {
        color,
        ..ComputerIdentity::cloud_deterministic(id)
    }
}

#[test]
fn a_look_chosen_here_is_kept_until_the_cloud_has_it() {
    use po_client::application::computers::identity::COMPUTER_COLORS;
    let (rose, sage) = (COMPUTER_COLORS[5], COMPUTER_COLORS[3]);
    let mut lib = Library::default();
    lib.set_computer_identity("proj-a".into(), identity_colored("proj-a", rose));
    assert!(lib.mark_appearance_unsynced("proj-a"));
    assert!(
        !lib.mark_appearance_unsynced("local"),
        "This Mac has no cloud copy"
    );

    // The cloud still has the older look: the one chosen here stays.
    let older = [cloud_entry("proj-a", true, Some(sage))];
    lib.sync_cloud_appearances(&older);
    assert_eq!(lib.computer_identities["proj-a"].color, rose);
    assert_eq!(lib.unsynced_appearances().collect::<Vec<_>>(), ["proj-a"]);

    // Kept across launches.
    let saved = super::super::persistence::to_saved(&lib).unwrap();
    let reread = super::super::persistence::read_library(saved).unwrap();
    assert_eq!(
        reread.unsynced_appearances().collect::<Vec<_>>(),
        ["proj-a"]
    );

    // Once saved, the cloud is the source of truth again.
    assert!(lib.mark_appearance_synced("proj-a"));
    lib.sync_cloud_appearances(&older);
    assert_eq!(lib.computer_identities["proj-a"].color, sage);
}

#[test]
fn a_look_only_on_this_computer_is_queued_for_the_cloud() {
    use po_client::application::computers::identity::COMPUTER_COLORS;
    let mut lib = Library::default();
    lib.set_computer_identity("mine".into(), identity_colored("mine", COMPUTER_COLORS[5]));
    lib.set_computer_identity("team".into(), identity_colored("team", COMPUTER_COLORS[2]));
    lib.set_computer_identity(
        "saved".into(),
        identity_colored("saved", COMPUTER_COLORS[4]),
    );
    let entries = [
        cloud_entry("mine", true, None),
        // A teammate's machine this account may not manage stays local.
        cloud_entry("team", false, None),
        cloud_entry("saved", true, Some(COMPUTER_COLORS[4])),
        // Nothing chosen here: nothing to save.
        cloud_entry("fresh", true, None),
    ];
    assert!(lib.sync_cloud_appearances(&entries));
    assert_eq!(lib.unsynced_appearances().collect::<Vec<_>>(), ["mine"]);

    // Forgetting the machine forgets its queued look.
    lib.remove_cloud_machine("mine");
    assert_eq!(lib.unsynced_appearances().count(), 0);
}

#[test]
fn uncustomised_cloud_machines_never_share_a_color() {
    use po_client::application::computers::identity::COMPUTER_COLORS;
    let ids: Vec<String> = (0..7).map(|n| format!("01a2-proj-{n}")).collect();
    let entries: Vec<CloudEntry> = ids.iter().map(|id| cloud_entry(id, true, None)).collect();
    let hashed: HashSet<u32> = ids
        .iter()
        .map(|id| ComputerIdentity::cloud_deterministic(id).color)
        .collect();
    assert!(hashed.len() < ids.len(), "the hash alone repeats colors");

    let mut lib = Library::default();
    lib.sync_cloud_appearances(&entries);
    let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let resolved = lib.resolve_computer_identities(&id_refs);
    let colors: HashSet<u32> = ids.iter().map(|id| resolved[id].color).collect();
    assert_eq!(colors.len(), ids.len(), "seven machines, seven colors");
    let shapes: HashSet<_> = ids.iter().map(|id| resolved[id].shape).collect();
    assert_eq!(shapes.len(), ids.len());
    // The oldest machine keeps its hashed look; nothing here is saved.
    assert_eq!(
        resolved[&ids[0]],
        ComputerIdentity::cloud_deterministic(&ids[0])
    );
    assert!(lib.computer_identities.is_empty());
    assert_eq!(lib.unsynced_appearances().count(), 0);

    // A look someone chose is never handed out as a default.
    let mut lib = Library::default();
    let taken = ComputerIdentity::cloud_deterministic(&ids[1]).color;
    lib.set_computer_identity(ids[0].clone(), identity_colored(&ids[0], taken));
    lib.sync_cloud_appearances(&entries[..2]);
    let resolved = lib.resolve_computer_identities(&id_refs[..2]);
    assert_eq!(resolved[&ids[0]].color, taken);
    assert_ne!(resolved[&ids[1]].color, taken);

    // A newer machine never repaints the older ones.
    let mut lib = Library::default();
    lib.sync_cloud_appearances(&entries[..3]);
    let before = lib.resolve_computer_identities(&id_refs[..3]);
    lib.sync_cloud_appearances(&entries);
    let after = lib.resolve_computer_identities(&id_refs[..3]);
    assert_eq!(before, after);
    assert!(COMPUTER_COLORS[1..].contains(&after[&ids[2]].color));
}

#[test]
fn presence_refresh_does_not_delete_a_chat_started_on_this_client() {
    let mut library = Library::default();
    let mut chat = session("Work");
    chat.remote_device = Some("cnm".into());
    chat.remote_folder = Some("home".into());
    let card = Card::of(Machine::remote("cnm"), None, chat);
    let id = card.id.clone();
    library.insert_first(card);
    let (changed, removed) = library.reconcile_remote_server_sessions("cnm", &[], |_| false);
    assert!(!changed && removed.is_empty());
    assert_eq!(
        library.card(&id).unwrap().sessions[0].thread_id(),
        Some("thread-Work")
    );
    assert!(
        library
            .remove_remote_threads("other", |_, _| true)
            .is_empty()
    );
    assert_eq!(library.remove_remote_threads("cnm", |_, _| true).len(), 1);
    assert!(library.card(&id).is_none());
}

#[test]
fn upgrade_keeps_the_chat_and_path_and_never_redirects_another_device() {
    let mut library = Library::default();
    let machine = Machine::remote("old");
    let space = library.add_session_group(machine.clone(), "notes".into());
    let draft = Session::remote_draft("old", "folder");
    let original = draft.id.clone();
    library.cards.push(Card::of(machine, Some(space), draft));
    library
        .dismissed_remote
        .push(("old".into(), "closed".into()));
    library
        .dismissed_remote
        .push(("other".into(), "closed".into()));
    assert!(library.upgrade_remote_address("OLD", "stable"));
    assert!(!library.upgrade_remote_address("old", "stable"));
    assert_eq!(library.spaces[0].machine, Machine::remote("stable"));
    let card = &library.cards[0];
    assert_eq!(card.machine, Machine::remote("stable"));
    assert_eq!(card.sessions[0].id, original);
    assert_eq!(card.sessions[0].remote_device.as_deref(), Some("stable"));
    assert_eq!(card.sessions[0].remote_folder.as_deref(), Some("folder"));
    assert_eq!(library.dismissed_remote[0].0, "stable");
    assert_eq!(library.dismissed_remote[1].0, "other");
}

#[test]
fn directory_dismissals_do_not_cross_folder_boundaries_or_resurrect_on_refresh() {
    use crate::agent::contract::session_port::SessionSummary;
    let mut library = Library::default();
    let mut row = SessionSummary {
        id: "saved".into(),
        provider_id: Some("codex".into()),
        ..Default::default()
    };
    assert!(library.merge_remote_history("studio", "one", &[row.clone()]));
    row.history_only = true;
    assert!(!library.merge_remote_history("studio", "two", &[row.clone()]));
    assert_eq!(library.cards.len(), 1);
    assert!(library.merge_remote_history("studio", "one", &[row.clone()]));
    assert!(library.cards.is_empty());
    assert!(!library.merge_remote_history("studio", "one", &[row.clone()]));
    row.history_only = false;
    assert!(library.merge_remote_history("studio", "one", &[row]));
}

#[test]
fn old_layout_keeps_its_computer_and_writes_legacy_keys_after_group_changes() {
    let mut library: Library = serde_json::from_value(serde_json::json!({
        "version": 3,
        "spaces": [{"id":"original","name":"Tools","machine":"cloud:pc1","folded":true}]
    }))
    .unwrap();
    assert_eq!(library.spaces[0].machine, Machine::Cloud("pc1".into()));
    library.rename_session_group("original", "Build");
    library.add_session_group(Machine::Cloud("pc2".into()), "Build".into());
    let saved = serde_json::to_value(&library).unwrap();
    assert_eq!(saved["version"], 3);
    let rows = saved["spaces"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let original = rows.iter().find(|row| row["id"] == "original").unwrap();
    assert_eq!(original["machine"], "cloud:pc1");
    assert_eq!(original["name"], "Build");
    assert_eq!(original["folded"], true);
    assert_eq!(serde_json::from_value::<Library>(saved).unwrap(), library);
}
