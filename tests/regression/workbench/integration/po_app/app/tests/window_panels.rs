//! Window mounts live outside the active machine's tab tree.
use super::*;

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    draw(cx);
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, key: &'static str) {
    let point = cx.debug_bounds(key).expect(key).center();
    cx.simulate_click(point, Modifiers::none());
    settle(cx);
}

fn hosts(cx: &mut VisualTestContext) -> usize {
    cx.update(|w, _| crate::web_host::live_host_count(w))
}

#[gpui::test]
fn only_a_mounted_appearance_panel_owns_a_webview(cx: &mut TestAppContext) {
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        crate::features::ui_templates::install_bundled_for_test(cx);
    });
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| p.set_right_open(false, cx));
        cx.notify();
    });
    let (bench, sessions) =
        view.read_with(cx, |s, _| (s.agent.bench.clone(), s.agent.sessions.clone()));
    settle(cx);
    let before = hosts(cx);
    let blank = bench.read_with(cx, |b, _| b.active_blank_launcher().unwrap());
    for choice in [None, Some("default"), Some("official")] {
        wear_panel_style(&view, cx, choice);
        assert!(cx.debug_bounds("launcher-panel-picker").is_none());
        assert!(cx.debug_bounds("panel-web-load").is_none());
    }
    wear_panel_style(&view, cx, Some("matinee"));
    let moves = || crate::features::window_chrome::WINDOW_MOVES.with(|n| n.get());
    let initial = moves();
    let title = cx
        .debug_bounds("template-window-drag")
        .expect("draggable title bar");
    assert!(title.size.width > px(300.));
    cx.simulate_click(title.center(), Modifiers::none());
    settle(cx);
    let after_title = moves();
    let native =
        crate::platform::conventions::Conventions::current().native_nonclient_window_controls;
    assert_eq!(after_title, initial + usize::from(!native));
    let video = cx
        .debug_bounds("window-panel-matinee/douyin")
        .expect("right panel");
    assert!(
        video.left() > px(850.) && video.size.width >= px(280.),
        "{video:?}"
    );
    assert_eq!(
        bench.read_with(cx, |b, _| b.active_blank_launcher()),
        Some(blank)
    );
    assert_eq!(hosts(cx), before);
    click(cx, "panel-web-load");
    assert_eq!(hosts(cx), before + 1);
    assert!(cx.debug_bounds("panel-web-frame").is_some());
    for title in ["First", "Second"] {
        sessions.update_in(cx, |s, window, cx| {
            let id = s.add_saved_session_for_test(title, None);
            s.show_for_test(&id, window, cx);
        });
        settle(cx);
        assert_eq!(hosts(cx), before + 1);
        assert_eq!(cx.update(|w, _| crate::web_host::visible_host_count(w)), 1);
        assert_eq!(cx.debug_bounds("window-panel-matinee/douyin"), Some(video));
    }
    let grip = cx
        .debug_bounds("template-resize-panel-douyin")
        .unwrap()
        .center();
    let to = point(grip.x - px(36.), grip.y);
    cx.simulate_mouse_down(grip, MouseButton::Left, Modifiers::none());
    settle(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert!(
        cx.debug_bounds("window-panel-matinee/douyin")
            .unwrap()
            .size
            .width
            > video.size.width + px(30.)
    );
    assert_eq!(hosts(cx), before + 1);
    cx.simulate_resize(size(px(810.), px(900.)));
    settle(cx);
    assert!(
        cx.debug_bounds("window-panel-matinee/douyin")
            .unwrap()
            .top()
            > px(420.)
    );
    assert_eq!(hosts(cx), before + 1);
    click(cx, "template-window-toggle-0");
    assert_eq!(
        moves(),
        after_title,
        "switching a site cannot drag the window"
    );
    assert!(cx.debug_bounds("window-panel-matinee/hongguo").is_some());
    assert_eq!(hosts(cx), before);
    click(cx, "panel-web-load");
    assert_eq!(hosts(cx), before + 1);
    click(cx, "template-window-toggle-1");
    assert_eq!(hosts(cx), before);
    assert!(cx.debug_bounds("window-panel-matinee/hongguo").is_none());
    click(cx, "template-window-toggle-1");
    assert!(cx.debug_bounds("window-panel-matinee/hongguo").is_some());
    assert_eq!(hosts(cx), before);
    click(cx, "panel-web-load");
    wear_panel_style(&view, cx, Some("default"));
    settle(cx);
    assert_eq!(hosts(cx), before);
    assert!(cx.debug_bounds("window-panel-matinee/hongguo").is_none());
    assert!(cx.debug_bounds("launcher-panel-picker").is_none());
    wear_panel_style(&view, cx, Some("matinee"));
    assert!(cx.debug_bounds("window-panel-matinee/douyin").is_some());
    assert_eq!(hosts(cx), before);

    // The SDK already excludes the open drawer from the available width.
    // On a wide display, the video should stay beside all three default columns.
    cx.simulate_resize(size(px(1512.), px(868.)));
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| p.set_right_open(true, cx));
        cx.notify();
    });
    settle(cx);
    let video = cx.debug_bounds("window-panel-matinee/douyin").unwrap();
    assert!(
        video.left() > px(900.) && video.top() < px(100.),
        "{video:?}"
    );
}

#[gpui::test]
fn custom_dashboard_needs_no_native_columns_and_both_root_apis_take_panels_once(
    cx: &mut TestAppContext,
) {
    use crate::features::ui_templates::install_native_for_test;
    use po_ui_templates::{native::Style, surface, ui};
    let (view, cx) = setup_agent_view(cx);
    cx.simulate_resize(size(px(1200.), px(800.)));
    view.update(cx, |s, cx| {
        s.panes.update(cx, |p, cx| p.set_right_open(true, cx));
    });
    let build = |bundle: &mut po_ui_templates::bundle::Bundle| {
        for name in ["a", "b", "c", "d"] {
            bundle.panels.insert(
                name.into(),
                surface::panel()
                    .child(surface::text(name))
                    .export(surface::Region::Panel)?,
            );
        }
        Ok(())
    };
    let mut dashboard = Style::new("dashboard", build);
    dashboard.views = Some(ui::Overrides {
        root: |ui| {
            ui::column()
                .size_full()
                .children([["a", "b"], ["c", "d"]].map(|names| {
                    ui::row()
                        .flex_1()
                        .children(names.map(|name| ui.panel(name).flex_1()))
                }))
        },
        ..Default::default()
    });
    let mut focus = Style::new("focus", build);
    focus.root = Some(|ui| {
        let only = ui.panel("b").unwrap();
        assert!(ui.panel("b").is_none());
        assert!(ui.panel("foreign").is_none());
        only
    });
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        install_native_for_test(cx, &dashboard);
        install_native_for_test(cx, &focus);
    });
    wear_panel_style(&view, cx, Some("dashboard"));
    settle(cx);
    let [a, b, c, d] = [
        "window-panel-dashboard/a",
        "window-panel-dashboard/b",
        "window-panel-dashboard/c",
        "window-panel-dashboard/d",
    ]
    .map(|id| cx.debug_bounds(id).expect(id));
    assert!(a.left() < px(1.) && d.right() >= px(1199.));
    assert_eq!(a.right(), b.left());
    assert_eq!(c.right(), d.left());
    assert_eq!(a.bottom(), c.top());
    assert_eq!(b.bottom(), d.top());
    assert!(a.size.width > px(500.) && a.size.height > px(320.));
    assert!(cx.debug_bounds("inspector-drawer-header").is_none());
    wear_panel_style(&view, cx, Some("focus"));
    settle(cx);
    assert!(cx.debug_bounds("window-panel-focus/b").unwrap().size.width >= px(1199.));
    assert!(cx.debug_bounds("window-panel-focus/a").is_none());
    assert!(cx.debug_bounds("window-panel-dashboard/b").is_none());
    assert!(cx.debug_bounds("inspector-drawer-header").is_none());
    wear_panel_style(&view, cx, None);
    settle(cx);
    assert!(cx.debug_bounds("inspector-drawer-header").is_some());
    assert!(cx.debug_bounds("window-panel-focus/b").is_none());
}
