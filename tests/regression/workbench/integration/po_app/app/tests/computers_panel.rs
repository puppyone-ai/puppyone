//! The right side while the left sidebar lists the computers: the left side
//! chooses the chat, the right side the computer, and neither moves the other.
use super::sidebar_computers::{click, enable, seven_computers};
use super::*;
use crate::app::{right_sidebar::Look, sessions::Machine};
use crate::features::settings::{ComputersPanel, Page};

fn computers(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = seven_computers(cx);
    change(&view, cx, |p| {
        p.experimental.cloud_workspace = true;
        p.experimental.cloud_computer_screen = true;
    });
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.run_until_parked();
    draw(cx);
    (view, cx)
}

fn change(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut crate::features::settings::Preferences) + 'static,
) {
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| p.change(change, cx));
    });
    cx.run_until_parked();
    draw(cx);
}

fn look(view: &Entity<Shell>, cx: &VisualTestContext) -> Option<Look> {
    view.read_with(cx, |s, cx| {
        let side = s.sidebar.read(cx);
        side.open(cx).then(|| side.look(cx)).flatten()
    })
}

fn chat_machine(view: &Entity<Shell>, cx: &VisualTestContext) -> Machine {
    view.read_with(cx, |s, cx| s.agent.sessions.read(cx).active_machine())
}

fn streamed(view: &Entity<Shell>, cx: &VisualTestContext) -> Option<Machine> {
    view.read_with(cx, |s, _| s.agent.overview.focused_machine().cloned())
}

fn has(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn tile(cx: &mut VisualTestContext, key: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(
        format!("computers-panel-tile-{key}").into_boxed_str(),
    ))
}

fn cloud(i: usize) -> Machine {
    Machine::cloud(format!("project-{i}"))
}

#[gpui::test]
fn one_button_opens_every_computer_beside_the_chat(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    let left = cx.debug_bounds("agent-sidebar-device-local").unwrap();
    assert!(
        !has(cx, "agent-sidebar-overview"),
        "one entrance, top right"
    );
    assert!(!has(cx, "toggle-right-sidebar-mark"), "not one computer's");
    click(cx, "toggle-right-sidebar");
    assert!(!has(cx, "device-home"), "nothing covers the window");
    assert_eq!(cx.debug_bounds("agent-sidebar-device-local"), Some(left));
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    assert!(has(cx, "inspector-tab-files"));
    assert!(
        !has(cx, "inspector-tab-screen"),
        "this display is right here"
    );
    assert!(!has(cx, "inspector-resource-row"), "one row, not two");
    assert!(tile(cx, "local").is_none(), "each device appears once");

    click(cx, "computers-panel-tile-project-2");
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(2))));
    assert_eq!(streamed(&view, cx), Some(cloud(2)));
    assert_eq!(chat_machine(&view, cx), Machine::Local);
    assert!(tile(cx, "project-2").is_none());
    let panel = cx.debug_bounds("computers-panel").unwrap();
    let large = cx.debug_bounds("computers-panel-screen").unwrap();
    let mut small: Vec<_> = ["local".to_owned()]
        .into_iter()
        .chain([1, 3, 4, 5, 6].map(|i| format!("project-{i}")))
        .map(|key| tile(cx, &key).unwrap_or_else(|| panic!("missing {key}")))
        .collect();
    for (i, b) in small.iter().enumerate() {
        assert!(b.top() > large.bottom());
        assert!(b.left() >= panel.left() && b.right() <= panel.right());
        assert!(b.bottom() <= panel.bottom(), "seven computers fit the page");
        assert!(small[..i].iter().all(|other| !other.intersects(b)));
    }
    // The order never changes: only the large one leaves its place.
    small.dedup_by(|b, a| (a.top(), a.left()) < (b.top(), b.left()));
    assert_eq!(small.len(), 1, "small ones keep the sidebar's order");

    click(cx, "computers-panel-tile-local");
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    assert_eq!(streamed(&view, cx), None, "no stream behind the files");
    click(cx, "inspector-computer-identity");
    assert_eq!(look(&view, cx), None);
    assert!(has(cx, "toggle-right-sidebar"));
}

#[gpui::test]
fn choosing_a_chat_leaves_the_computer_on_the_right(cx: &mut TestAppContext) {
    use crate::features::terminal::{TerminalItem, TerminalView};
    use crate::platform::terminal::Terminal;
    let (view, cx) = computers(cx);
    let cloud_card = view.update(cx, |s, cx| {
        s.agent.sessions.update(cx, |sessions, cx| {
            let card = sessions.insert_saved_cloud_for_test("project-1", "run-1", "Report");
            cx.notify();
            card
        })
    });
    // Something is running on this Mac, so its pane has a title.
    let tab = view.read_with(cx, |s, cx| {
        s.agent.bench.read(cx).global_tabs(cx)[0].clone()
    });
    let group = tab.group.unwrap();
    view.update_in(cx, |s, w, cx| {
        let terminal =
            cx.new(|cx| TerminalView::start(|wake| Terminal::bridged(wake).0, true, w, cx));
        let item = std::rc::Rc::new(TerminalItem::of(terminal, "repo".into(), None));
        s.agent
            .bench
            .update(cx, |b, cx| b.place(group, Some(tab.tab), item, cx));
    });
    cx.run_until_parked();
    draw(cx);
    let local = view.read_with(cx, |s, cx| {
        s.agent.sessions.read(cx).shown().unwrap().to_owned()
    });
    let open = |view: &Entity<Shell>, cx: &mut VisualTestContext, card: &str| {
        let card = card.to_owned();
        view.update_in(cx, |s, w, cx| {
            s.agent
                .sidebar
                .update(cx, |side, cx| side.show_card(&card, None, w, cx));
        });
        cx.run_until_parked();
        draw(cx);
    };
    click(cx, "toggle-right-sidebar");
    click(cx, "computers-panel-tile-project-3");
    // The name beside the title is the one way to follow the chat.
    click(
        cx,
        Box::leak(format!("workbench-pane-location-{group}").into_boxed_str()),
    );
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));

    click(cx, "computers-panel-tile-project-3");
    open(&view, cx, &cloud_card);
    assert_eq!(chat_machine(&view, cx), cloud(1));
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(3))));
    assert_eq!(streamed(&view, cx), Some(cloud(3)));

    click(cx, "computers-panel-tile-project-1");
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(1))));
    assert_eq!(chat_machine(&view, cx), cloud(1));

    // Files close with their folder; their computer stays, with its screen.
    click(cx, "inspector-tab-files");
    assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(1))));
    open(&view, cx, &local);
    assert_eq!(chat_machine(&view, cx), Machine::Local);
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(1))));

    // Closed, it starts at the computer of the chat that is open by then.
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    open(&view, cx, &cloud_card);
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(1))));
}

#[gpui::test]
fn the_large_screen_widens_for_use_and_escape_gives_the_width_back(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    click(cx, "toggle-right-sidebar");
    click(cx, "computers-panel-tile-project-2");
    let stored = |view: &Entity<Shell>, cx: &VisualTestContext| {
        view.read_with(cx, |s, cx| {
            serde_json::to_value(&s.prefs.store.read(cx).state).unwrap()
        })
    };
    let before = stored(&view, cx);
    let panel = cx.debug_bounds("computers-panel").unwrap();
    for enter in ["computers-panel-screen", "computers-panel-widen"] {
        click(cx, enter);
        let wide = cx.debug_bounds("computers-panel").unwrap();
        assert!(wide.size.width > panel.size.width + px(150.), "{enter}");
        assert!(view.read_with(cx, |s, cx| s.panes.read(cx).right_wide()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        draw(cx);
        assert_eq!(cx.debug_bounds("computers-panel"), Some(panel), "{enter}");
        assert_eq!(look(&view, cx), Some(Look::Screen(cloud(2))));
    }
    assert_eq!(
        stored(&view, cx),
        before,
        "a borrowed width is not a choice"
    );
    // Files are read beside the chat, never at the wide width.
    click(cx, "computers-panel-widen");
    click(cx, "computers-panel-tile-local");
    assert_eq!(
        cx.debug_bounds("computers-panel").unwrap().size.width,
        panel.size.width
    );
}

#[gpui::test]
fn files_of_another_computer_ask_before_moving_the_chat(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    click(cx, "toggle-right-sidebar");
    click(cx, "computers-panel-tile-project-2");
    click(cx, "inspector-tab-files");
    assert_eq!(look(&view, cx), Some(Look::Files(cloud(2))));
    assert!(has(cx, "computers-panel-files-elsewhere"));
    assert_eq!(chat_machine(&view, cx), Machine::Local);
    assert_eq!(streamed(&view, cx), None);
    click(cx, "inspector-tab-screen");
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(2))));
    click(cx, "inspector-tab-files");
    click(cx, "computers-panel-switch");
    assert_eq!(chat_machine(&view, cx), cloud(2));
    assert_eq!(look(&view, cx), Some(Look::Drawer(cloud(2))));
    assert!(!has(cx, "computers-panel-files-elsewhere"));
}

#[gpui::test]
fn two_levels_go_into_a_computer_and_back(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    change(&view, cx, |p| {
        p.experimental.computers_panel = ComputersPanel::TwoLevels
    });
    click(cx, "toggle-right-sidebar");
    assert_eq!(look(&view, cx), Some(Look::Wall));
    assert!(!has(cx, "computers-panel-others"));
    assert!(!has(cx, "computers-panel-back"));
    let panel = cx.debug_bounds("computers-panel").unwrap();
    for key in ["local", "project-1", "project-6"] {
        let b = tile(cx, key).unwrap();
        assert!(b.left() >= panel.left() && b.right() <= panel.right());
    }
    click(cx, "computers-panel-tile-project-4");
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(4))));
    assert!(cx.debug_bounds("computers-panel").unwrap().size.width > panel.size.width);
    assert!(!has(cx, "computers-panel-others"), "inside there is one");
    assert_eq!(chat_machine(&view, cx), Machine::Local);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(look(&view, cx), Some(Look::Wall));
    assert_eq!(streamed(&view, cx), None);
    assert_eq!(cx.debug_bounds("computers-panel"), Some(panel));
    click(cx, "computers-panel-tile-local");
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    click(cx, "computers-panel-back");
    assert_eq!(look(&view, cx), Some(Look::Wall));
    // Closing keeps the place.
    click(cx, "computers-panel-tile-project-4");
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    assert_eq!(look(&view, cx), Some(Look::Screen(cloud(4))));
}

#[gpui::test]
fn the_choice_lives_under_the_sidebar_switch_and_changes_nothing_without_it(
    cx: &mut TestAppContext,
) {
    let (view, cx) = computers(cx);
    assert_eq!(
        view.read_with(cx, |s, cx| s.sidebar.read(cx).computers_panel()),
        Some(ComputersPanel::OnePage),
        "one page unless chosen otherwise"
    );
    click(cx, "toggle-right-sidebar");
    let settings = |view: &Entity<Shell>, cx: &mut VisualTestContext| {
        view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx
            .debug_bounds("experimental-switch-sidebarComputers")
            .is_none()
        {
            super::super::appearance_settings::click_appearance(cx, "advanced-style-tools");
        }
    };
    settings(&view, cx);
    let choice = sidebar_setting(cx, "computers-panel-twoLevels");
    cx.simulate_click(choice.center(), Modifiers::none());
    cx.run_until_parked();
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |s, cx| {
        let prefs = &s.prefs.store.read(cx).state;
        assert_eq!(
            prefs.experimental.computers_panel,
            ComputersPanel::TwoLevels
        );
        assert_eq!(
            s.sidebar.read(cx).computers_panel(),
            Some(ComputersPanel::TwoLevels)
        );
    });
    click(cx, "computers-panel-back");
    click(cx, "computers-panel-tile-project-2");
    enable(&view, cx, false);
    view.read_with(cx, |s, cx| {
        assert_eq!(s.sidebar.read(cx).computers_panel(), None);
        assert!(!s.panes.read(cx).right_wide());
        assert_eq!(s.agent.overview.focused_machine(), None);
        assert!(!s.cloud.read(cx).screen.read(cx).in_home());
    });
    assert!(!has(cx, "computers-panel"));
    assert!(has(cx, "inspector-resource-row"), "the ordinary drawer");
    command(&view, cx, Command::ToggleRightSidebar);
    draw(cx);
    assert!(has(cx, "toggle-right-sidebar-mark"));
    settings(&view, cx);
    assert!(!has(cx, "computers-panel-twoLevels"));
}

#[gpui::test]
fn the_shortcut_walks_the_right_side_without_covering_the_window(cx: &mut TestAppContext) {
    let (view, cx) = computers(cx);
    cx.simulate_keystrokes("alt-s");
    cx.run_until_parked();
    draw(cx);
    assert!(!has(cx, "device-home"));
    assert_eq!(look(&view, cx), Some(Look::Drawer(Machine::Local)));
    cx.simulate_keystrokes("alt-s");
    cx.run_until_parked();
    draw(cx);
    let next = look(&view, cx).unwrap();
    assert!(matches!(next, Look::Screen(_)), "{next:?}");
    assert_eq!(chat_machine(&view, cx), Machine::Local);
}
