use super::*;
use crate::app::sessions::Machine;
use core::prelude::v1::test;

fn chat(title: &str, mark: Mark, updated_at_ms: i64) -> Chat {
    Chat {
        card: format!("card-{title}"),
        machine: Machine::Local,
        thread: None,
        title: title.into(),
        place: "This Mac".into(),
        agent: None,
        mark,
        updated_at_ms,
    }
}

fn computer(key: &str, machine: Machine, system: &str) -> Device {
    Device {
        key: key.into(),
        name: key.into(),
        system: Some(system.into()),
        note: None,
        reachable: true,
        chat: true,
        screen: !machine.is_local(),
        files: true,
        machine,
    }
}

fn overview(chats: Vec<Chat>) -> Overview {
    Overview {
        chats,
        devices: vec![computer("local", Machine::Local, "darwin")],
        phone: false,
    }
}

fn status(json: &str) -> LocalServerStatus {
    serde_json::from_str(json).unwrap()
}

fn build(overview: &Overview, status: Option<&LocalServerStatus>) -> Menu {
    let access = Access {
        status,
        may_share: true,
    };
    menu(overview, access, &mut |_| None)
}

/// Every row by its title, a heading in brackets, a separator as "-".
fn lines(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| match row {
            Row::Separator => "-".into(),
            Row::Heading(text) => format!("[{text}]"),
            Row::Item(item) => item.title.clone(),
        })
        .collect()
}

fn find<'a>(menu: &'a Menu, title: &str) -> &'a Item {
    items(&menu.rows)
        .into_iter()
        .find(|item| item.title == title)
        .unwrap_or_else(|| panic!("no row {title}"))
}

fn items(rows: &[Row]) -> Vec<&Item> {
    rows.iter()
        .filter_map(|row| match row {
            Row::Item(item) => Some(item),
            _ => None,
        })
        .collect()
}

fn submenu(item: &Item) -> &[Row] {
    match &item.then {
        Then::Open(rows) => rows,
        then => panic!("{} opens no submenu: {then:?}", item.title),
    }
}

#[test]
fn the_number_is_the_chats_that_wait_or_have_something_new() {
    let online = status(r#"{"state":"online"}"#);
    let menu = build(
        &overview(vec![
            chat("reply", Mark::Unread, 5),
            chat("work", Mark::Running, 9),
            chat("broke off", Mark::Failed, 8),
            chat("older question", Mark::Waiting, 1),
            chat("newer reply", Mark::Unread, 6),
            chat("question", Mark::Waiting, 2),
        ]),
        Some(&online),
    );
    assert_eq!(menu.count, 5, "the one at work asks for nothing");
    assert!(!menu.away);
    let heading = |key| format!("[{}]", tr(key));
    assert_eq!(
        lines(&menu.rows)[..10],
        [
            heading("ade.computers.waiting"),
            "question".into(),
            "older question".into(),
            "broke off".into(),
            heading("native.tray.replies"),
            "newer reply".into(),
            "reply".into(),
            heading("cloud.presence.working"),
            "work".into(),
            heading("native.tray.devices"),
        ]
    );
    let question = find(&menu, "question");
    assert_eq!(question.detail.as_deref(), Some("This Mac"));
    assert_eq!(
        question.then,
        Then::Do(Action::Chat("card-question".into())),
        "a chat is named by its own key, never by its place in the list"
    );
    assert!(menu.tooltip.contains('5'));
}

#[test]
fn with_nothing_to_tell_the_menu_starts_at_the_computers() {
    let menu = build(&overview(vec![]), None);
    assert_eq!(menu.count, 0);
    assert_eq!(
        lines(&menu.rows)[..2],
        [format!("[{}]", tr("native.tray.devices")), "local".into()]
    );
}

#[test]
fn a_long_group_is_cut_but_still_counted() {
    let mut chats: Vec<_> = (0..20)
        .map(|i| chat(&format!("reply {i}"), Mark::Unread, i))
        .collect();
    chats.extend((0..6).map(|i| chat(&format!("work {i}"), Mark::Running, i)));
    let menu = build(&overview(chats), None);
    assert_eq!(menu.count, 20);
    let lines = lines(&menu.rows);
    assert_eq!(lines[1], "reply 19", "the latest first");
    assert_eq!(lines.iter().filter(|l| l.starts_with("reply")).count(), 8);
    assert_eq!(lines.iter().filter(|l| l.starts_with("work")).count(), 5);
    let more = |n: usize| tf("puppytwo.sidebar.showMoreCount", &[("count", n.into())]);
    assert_eq!((&lines[9], &lines[16]), (&more(12), &more(1)));
    assert_eq!(items(&menu.rows)[8].then, Then::Do(Action::Open));
}

#[test]
fn each_computer_offers_only_what_it_can_do() {
    let online = status(r#"{"state":"online"}"#);
    let mut all = overview(vec![]);
    all.phone = true;
    let mut shared = computer("studio", Machine::remote("studio"), "win32");
    shared.chat = false;
    let mut offline = computer("mini", Machine::remote("mini"), "darwin");
    offline.reachable = false;
    offline.note = Some("Offline");
    let mut asleep = computer("cloud", Machine::cloud("cloud"), "linux");
    asleep.note = Some("Asleep");
    all.devices.extend([asleep, shared, offline]);
    let menu = build(&all, Some(&online));

    let chat = tr("puppytwo.sidebar.newChat");
    let screen = tr("ade.iphone.view");
    let files = tr("puppytwo.computer.openFiles");
    let pause = tr("native.tray.pause");
    assert_eq!(
        lines(submenu(find(&menu, "local"))),
        [chat, files, "-", pause],
        "the screen of this computer is the one in front of the user"
    );
    let cloud = find(&menu, "cloud");
    assert_eq!(lines(submenu(cloud)), [chat, screen, files]);
    assert_eq!(cloud.detail.as_deref(), Some("Asleep"));
    assert_eq!(cloud.glyph, Some(Glyph::Symbol("cloud")));
    assert_eq!(
        items(submenu(cloud))[1].then,
        Then::Do(Action::Device("cloud".into(), DeviceAction::Screen))
    );
    assert_eq!(lines(submenu(find(&menu, "studio"))), [screen, files]);
    let mini = find(&menu, "mini");
    assert_eq!(mini.then, Then::Nothing);
    assert_eq!(mini.detail.as_deref(), Some("Offline"));
    // The phone hangs on this computer, so it stands right below it.
    let lines = lines(&menu.rows);
    let at = lines.iter().position(|l| l == "local").unwrap();
    assert_eq!(lines[at + 1], "iPhone");
    assert_eq!(find(&menu, "iPhone").then, Then::Do(Action::Phone));
}

#[test]
fn only_a_paused_or_lost_connection_dims_the_icon() {
    let all = overview(vec![]);
    for (json, away) in [
        (r#"{"state":"online"}"#, false),
        (r#"{"state":"off"}"#, false),
        (r#"{"state":"online","paused":true}"#, true),
        (r#"{"state":"offline"}"#, true),
        (r#"{"state":"outdated"}"#, true),
    ] {
        let status = status(json);
        let menu = build(&all, Some(&status));
        assert_eq!(menu.away, away, "{json}");
        // The tooltip and this computer's row say why.
        assert_eq!(menu.tooltip != "PuppyOne", away, "{json}");
        assert_eq!(find(&menu, "local").detail.is_some(), away, "{json}");
    }
    let lost = build(&all, None);
    assert!(lost.away);
    assert_eq!(find(&lost, "local").detail.as_deref(), Some(tr("hosts.settings.statusUnavailable")));

    let paused = status(r#"{"state":"online","paused":true}"#);
    let resume = |may_share| {
        let access = Access {
            status: Some(&paused),
            may_share,
        };
        let menu = menu(&all, access, &mut |_| None);
        lines(submenu(find(&menu, "local"))).contains(&tr("native.tray.resume").to_owned())
    };
    assert!(resume(true));
    assert!(!resume(false), "nothing it could resume");
}

#[test]
fn a_watched_screen_is_said_beside_this_computer() {
    let watched = status(r#"{"state":"online","screenViewing":true}"#);
    assert!(watched.screen_viewing);
    let menu = build(&overview(vec![]), Some(&watched));
    assert_eq!(find(&menu, "local").detail.as_deref(), Some(tr("native.tray.screen")));
}

#[test]
fn quitting_comes_last_and_disconnecting_hides_behind_it() {
    let online = status(r#"{"state":"online"}"#);
    let all = overview(vec![]);
    let with = build(&all, Some(&online));
    let [.., quit, stop] = items(&with.rows)[..] else {
        panic!()
    };
    assert_eq!(quit.then, Then::Do(Action::Quit));
    assert!(!quit.alternate);
    assert_eq!(stop.then, Then::Do(Action::StopAndQuit));
    assert!(stop.alternate && stop.key == quit.key, "⌥ swaps the two rows");
    let without = build(&all, None);
    assert_eq!(items(&without.rows).last().unwrap().then, Then::Do(Action::Quit));
}

#[test]
fn a_title_is_one_line_of_a_bounded_width() {
    assert_eq!(short("  Fix\n the   login "), "Fix the login");
    assert_eq!(short(&"a".repeat(44)), "a".repeat(44));
    assert_eq!(short(&"a".repeat(45)), format!("{}…", "a".repeat(44)));
    // Chinese letters are twice as wide.
    assert_eq!(short(&"修".repeat(30)), format!("{}…", "修".repeat(22)));
    assert_eq!(short(&format!("{} b", "a".repeat(43))), format!("{}…", "a".repeat(43)));
}
