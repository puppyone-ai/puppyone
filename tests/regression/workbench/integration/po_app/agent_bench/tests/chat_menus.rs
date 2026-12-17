//! Menu actions belong to the clicked chat, never the tab occupying the
//! same numeric slot in a different project.
use super::*;

const CLOSE: &str = "workbench-menu-close-tab";

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
}

fn show(
    view: &Entity<AgentBench>,
    cx: &mut VisualTestContext,
    root: &std::path::Path,
) -> (Id, Rc<Cell<usize>>) {
    let result = view.update(cx, |bench, cx| {
        bench.show_isolated(root.to_owned(), cx);
        bench.project_mut().unwrap().loading = false;
        let closes = Rc::new(Cell::new(0));
        let chat = Probe {
            kind: ItemKind::Chat,
            view: cx.new(|_| ProbeView {
                draft: "private draft".into(),
            }),
            closes: closes.clone(),
            presentation: Rc::default(),
        };
        let id = bench.place(0, None, Rc::new(chat), cx).unwrap();
        (id, closes)
    });
    draw(cx);
    result
}

struct OpenMenu {
    _folder: tempfile::TempDir,
    view: Entity<AgentBench>,
    tab: Id,
    closes: Rc<Cell<usize>>,
}

fn open(cx: &mut TestAppContext) -> (OpenMenu, &mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::components::bind_menu_keys(cx);
        cx.set_reduce_motion(true);
    });
    let folder = tempfile::tempdir().unwrap();
    let (view, cx) = cx.add_window_view(AgentBench::new);
    let (tab, closes) = show(&view, cx, folder.path());
    draw(cx);
    let selector = Box::leak(format!("workbench-tab-{tab}").into_boxed_str());
    let p = cx
        .debug_bounds(selector)
        .expect("rendered chat tab")
        .center();
    cx.simulate_mouse_down(p, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(p, MouseButton::Right, Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds(CLOSE).is_some());
    assert_eq!(closes.get(), 0);
    (
        OpenMenu {
            _folder: folder,
            view,
            tab,
            closes,
        },
        cx,
    )
}

#[gpui::test]
fn the_context_action_commits_exactly_one_close_for_its_chat(cx: &mut TestAppContext) {
    let (menu, cx) = open(cx);
    let p = cx.debug_bounds(CLOSE).unwrap().center();
    cx.simulate_click(p, Modifiers::none());
    draw(cx);
    assert_eq!(menu.closes.get(), 1);
    assert!(cx.debug_bounds(CLOSE).is_none());
    assert!(menu.view.read_with(cx, |v, _| {
        !v.project().unwrap().content.contains_key(&menu.tab)
    }));
}

#[gpui::test]
fn escape_cancels_the_tab_menu_without_closing_the_chat(cx: &mut TestAppContext) {
    let (menu, cx) = open(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds(CLOSE).is_none());
    assert_eq!(menu.closes.get(), 0);
}

#[gpui::test]
fn keyboard_activation_closes_only_the_targeted_chat(cx: &mut TestAppContext) {
    let (menu, cx) = open(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(cx.debug_bounds(CLOSE).is_none());
    assert_eq!(menu.closes.get(), 1);
}

#[gpui::test]
fn an_outside_press_dismisses_the_tab_menu_without_committing(cx: &mut TestAppContext) {
    let (menu, cx) = open(cx);
    cx.simulate_click(point(px(10.), px(340.)), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds(CLOSE).is_none());
    assert_eq!(menu.closes.get(), 0);
}

#[gpui::test]
fn hidden_workbench_does_not_resurrect_a_destructive_menu(cx: &mut TestAppContext) {
    let (menu, cx) = open(cx);
    for visible in [false, true] {
        menu.view
            .update(cx, |s, cx| s.set_content_visible(visible, cx));
        draw(cx);
        assert!(cx.debug_bounds(CLOSE).is_none());
    }
    assert_eq!(menu.closes.get(), 0);
}

#[gpui::test]
fn a_menu_cannot_follow_the_same_tab_number_into_another_project(cx: &mut TestAppContext) {
    let (menu, cx) = open(cx);
    let other = tempfile::tempdir().unwrap();
    let (id, closed) = show(&menu.view, cx, other.path());
    assert_eq!(id, menu.tab, "fixture needs colliding tab ids");
    if let Some(stale) = cx.debug_bounds(CLOSE) {
        cx.simulate_click(stale.center(), Modifiers::none());
        draw(cx);
    }
    assert_eq!(closed.get(), 0, "old menu closed the new project's tab");
    assert_eq!(menu.closes.get(), 0);
    assert!(cx.debug_bounds(CLOSE).is_none());
    assert!(menu.view.read_with(cx, |s, _| s.context_menu.is_none()));
}

#[gpui::test]
fn closing_a_tab_elsewhere_retires_its_context_action(cx: &mut TestAppContext) {
    let (menu, cx) = open(cx);
    menu.view.update(cx, |s, cx| s.close(menu.tab, false, cx));
    draw(cx);
    assert!(cx.debug_bounds(CLOSE).is_none());
    assert!(menu.view.read_with(cx, |s, _| s.context_menu.is_none()));
    assert_eq!(menu.closes.get(), 1);
}
