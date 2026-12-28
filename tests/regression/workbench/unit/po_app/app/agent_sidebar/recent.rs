use super::*;
use crate::app::sessions::Session;
use crate::features::agent_bench::RetainedItem;
use core::prelude::v1::test;

#[test]
fn group_chevron_is_visible_without_hover_in_both_fold_states() {
    let motion = motion::SidebarMotion::default();
    for folded in [false, true] {
        let mut button = AgentSidebar::group_disclosure(
            "home".into(),
            "Chats",
            folded,
            motion.frame("home", !folded),
            15.,
            gpui::rgb(0),
        );
        assert!(button.style().opacity.unwrap_or(1.) > 0.);
    }
}

#[test]
fn directory_counts_threads_in_their_own_project_and_excludes_terminals_and_drafts() {
    let home = crate::platform::paths::home_dir();
    let root = home.join("Vault");
    let thread = |id: &str, folder| {
        let mut pane = Session::draft(folder);
        pane.saved = Some(RetainedItem::Chat {
            runtime: Default::default(),
            thread: Some(id.into()),
            runtime_id: None,
        });
        pane
    };
    let mut card = Card::of(Machine::Local, None, thread("home", None));
    card.put(thread("vault", Some(root.clone())), None);
    let mut terminal = Session::draft(None);
    terminal.saved = Some(RetainedItem::Terminal {
        title: "Shell".into(),
        runtime: None,
    });
    let terminal = Card::of(Machine::Local, None, terminal);
    let draft = Card::of(Machine::Local, None, Session::draft(None));
    let mut second = Card::of(Machine::Local, None, thread("home2", Some(home.clone())));
    second.put(thread("home3", None), None);
    // A split may belong to multiple Host projects without duplicating its
    // sibling conversation in each heading's count.
    let mut view = crate::app::sessions::ProjectView::default();
    view.rows.insert("vault".into(), ("notes".into(), 0));
    view.rows.insert("home".into(), ("home".into(), 1));
    let mut custom = Bucket::new(Group::Space("notes".into()), String::new(), false);
    custom.project = Some(("notes", &view));
    custom.cards = vec![&card, &card];
    assert_eq!(custom.chat_count(&home), 1);
    for (group, count) in [
        (Group::Chats, 3),
        (Group::Folder(root), 1),
        (Group::Space("work".into()), 4),
    ] {
        let mut bucket = Bucket::new(group, String::new(), false);
        bucket.cards = vec![&card, &card, &second, &draft, &terminal];
        assert_eq!(bucket.chat_count(&home), count);
    }
}
