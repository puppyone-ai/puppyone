//! End-to-end verification that OS-native WebView documents (HTML Preview / Edit,
//! Whiteboard, Office, etc.) never obscure or block pane resize sashes in ADE
//! View or Files View.
use super::*;
use crate::ui::native_surface;
use core::prelude::v1::test;

#[gpui::test]
fn ade_right_sidebar_html_editor_keeps_right_sash_grabbable_and_divider_uncovered(
    cx: &mut TestAppContext,
) {
    let (view, cx) = setup(cx);
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.run_until_parked();
    draw(cx);

    let dir = tempfile::tempdir().unwrap();
    let html_path = dir.path().join("demo.html");
    std::fs::write(
        &html_path,
        "<!doctype html><html><body><h1>Hello HTML</h1></body></html>",
    )
    .unwrap();

    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(Intent::OpenFolder(dir.path().to_path_buf()))
        });
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    // Open the right Context Drawer and drill into `demo.html`.
    cx.simulate_resize(gpui::size(px(1280.), px(800.)));
    command(&view, cx, Command::ToggleRightSidebar);
    // Let the slide-open motion settle so layout is at its resting 560px width.
    std::thread::sleep(std::time::Duration::from_millis(320));
    cx.run_until_parked();
    draw(cx);
    view.update_in(cx, |s, w, cx| {
        s.explorer_event(&ExplorerEvent::Open(html_path.clone()), w, cx);
        s.receive(w, cx);
    });
    cx.run_until_parked();
    draw(cx);

    let window_id = cx.update(|w, _| w.window_handle().window_id().as_u64());
    // Drain earlier frames, then draw one clean frame to inspect its occlusion snapshot.
    let _ = native_surface::take_frame(window_id);
    draw(cx);
    let occlusion = native_surface::take_frame(window_id);

    let layout = view.read_with(cx, |s, _| s.frame.layout);
    let right_sash = cx
        .debug_bounds("right-sash")
        .expect("ADE right-sash is painted");
    let right_divider = cx
        .debug_bounds("right-sash-divider")
        .expect("ADE right-sash-divider is painted");

    // 1. Sash straddles the seam (`±4px`) so both GPUI and WebView sides can grab it.
    let seam = layout.editor.right();
    assert!(
        f32::from(right_sash.origin.x) < seam && f32::from(right_sash.right()) > seam,
        "right-sash must straddle editor/drawer seam {seam}: {right_sash:?}"
    );
    assert_eq!(right_sash.size.width, px(crate::theme::metric::PANE_SASH));
    assert_eq!(
        right_divider.size.width,
        px(crate::theme::metric::SHELL_DIVIDER_WIDTH)
    );
    assert!(
        (f32::from(right_divider.origin.x) - seam).abs() <= 0.5,
        "visible hairline sits on the drawer seam {seam}: {right_divider:?}"
    );

    // 2. Right sash registers as pointer-only passthrough (never a visual hole).
    assert!(
        occlusion.pointer_passthrough.contains(&right_sash),
        "right-sash must report pointer_passthrough: {:?}",
        occlusion.pointer_passthrough
    );
    assert!(
        !occlusion
            .visual_holes
            .iter()
            .any(|h| h.bounds == right_sash),
        "transparent right-sash must never punch a visual hole into HTML content"
    );
    assert!(!occlusion.drag_shield, "idle window has drag_shield off");

    // 3. Dragging right-sash smoothly resizes the right sidebar while arming drag_shield.
    let before_width = view.read_with(cx, |s, cx| s.panes.read(cx).right().width);
    let start = right_sash.center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    draw(cx);
    let dragging_occlusion = native_surface::take_frame(window_id);
    assert!(
        dragging_occlusion.drag_shield,
        "active sash drag must arm DragShield across native WebViews"
    );

    let moved = point(start.x - px(80.), start.y);
    cx.simulate_mouse_move(moved, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(moved, MouseButton::Left, Modifiers::none());
    draw(cx);

    let after_width = view.read_with(cx, |s, cx| s.panes.read(cx).right().width);
    assert!(
        after_width > before_width + 40.,
        "dragging right-sash left widens right sidebar: before={before_width} after={after_width}"
    );
    let _ = native_surface::take_frame(window_id);
    draw(cx);
    let released_occlusion = native_surface::take_frame(window_id);
    assert!(
        !released_occlusion.drag_shield,
        "releasing sash disarms DragShield"
    );
}
