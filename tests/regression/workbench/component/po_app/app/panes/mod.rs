use super::*;
use core::prelude::v1::test;
use gpui::{TestAppContext, point, px};

fn panes(cx: &mut TestAppContext, right_open: bool) -> Entity<PaneLayout> {
    cx.new(|cx| PaneLayout::detached(right_open, cx))
}
fn events(
    panes: &Entity<PaneLayout>,
    cx: &mut TestAppContext,
) -> std::rc::Rc<std::cell::RefCell<Vec<PaneEvent>>> {
    let heard = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let sink = heard.clone();
    cx.update(|cx| {
        cx.subscribe(panes, move |_, event: &PaneEvent, _| {
            sink.borrow_mut().push(*event)
        })
        .detach()
    });
    heard
}

#[gpui::test]
fn a_drag_commits_on_release_and_rolls_back_on_cancel(cx: &mut TestAppContext) {
    let panes = panes(cx, false);
    let heard = events(&panes, cx);
    let at = |x: f32| point(px(x), px(400.));
    panes.update(cx, |p, cx| {
        p.frames(1280., 800., 0., true);
        p.begin_drag(Side::Start, at(320.), cx);
        assert!(p.move_drag(at(280.), cx));
        // The preview moves; the committed width does not.
        let preview = p.frames(1280., 800., 0., false);
        assert_eq!(preview.layout.editor.x, 280.);
        assert_eq!(preview.layout.explorer.w, 280.);
        assert_eq!(preview.layout.footer.w, 280.);
        assert!(!preview.running);
        assert_eq!(p.explorer().width, 320.);
        assert_eq!(p.end_drag(true, cx), Some(true));
        assert_eq!(
            p.explorer(),
            SidePane {
                open: true,
                width: 280.
            }
        );
        // Cancelled: nothing changes, nothing to store.
        p.begin_drag(Side::Start, at(280.), cx);
        p.move_drag(at(40.), cx);
        assert_eq!(p.frames(1280., 800., 0., true).layout.editor.x, 0.);
        assert_eq!(p.end_drag(false, cx), Some(false));
        assert_eq!(p.explorer().width, 280.);
        assert_eq!(p.end_drag(true, cx), None);
    });
    assert_eq!(
        *heard.borrow(),
        vec![PaneEvent::Committed(PaneChange::Resize(Side::Start))]
    );
}

#[gpui::test]
fn the_stored_layout_round_trips_and_arrives_without_motion(cx: &mut TestAppContext) {
    let panes = panes(cx, false);
    let heard = events(&panes, cx);
    panes.update(cx, |p, cx| {
        p.frames(1280., 800., 0., false);
        let stored = StoredPanes {
            explorer_collapsed: true,
            explorer_width: 260.,
            right_width: 400.,
        };
        p.restore(stored, cx);
        assert_eq!(p.stored(), stored);
        let frames = p.frames(1280., 800., 0., false);
        assert!(!frames.running);
        assert_eq!(frames.layout.editor.x, 0.);
        assert_eq!(frames.start, None);
        // A toggle afterwards does move, and is stored.
        p.toggle_explorer(cx);
        assert!(p.frames(1280., 800., 0., false).running);
    });
    assert_eq!(
        *heard.borrow(),
        vec![
            PaneEvent::OpenChanged,
            PaneEvent::OpenChanged,
            PaneEvent::Committed(PaneChange::Toggle)
        ]
    );
}

#[gpui::test]
fn a_moving_frame_keeps_its_content_at_the_open_width(cx: &mut TestAppContext) {
    let panes = panes(cx, false);
    panes.update(cx, |p, cx| {
        p.frames(1280., 800., 0., false);
        p.toggle_explorer(cx);
        // The first frame of the close shows the open pane…
        let first = p.frames(1280., 800., 0., false);
        assert_eq!(first.start.unwrap().w, 320.);
        p.motion
            .borrow_mut()
            .advance(std::time::Duration::from_millis(180));
        let mid = p.frames(1280., 800., 0., false);
        // …then the frame narrows while the content keeps its width and
        // edge, and the editor follows the frame.
        let frame = mid.start.unwrap();
        assert!(frame.w > 0. && frame.w < 320.);
        assert_eq!((mid.layout.explorer.x, mid.layout.explorer.w), (0., 320.));
        assert_eq!(mid.layout.editor.x, frame.right());
        p.motion
            .borrow_mut()
            .advance(std::time::Duration::from_millis(400));
        let settled = p.frames(1280., 800., 0., false);
        assert_eq!((settled.start, settled.running), (None, false));
    });
}

#[gpui::test]
fn the_right_sidebar_content_is_anchored_at_its_end(cx: &mut TestAppContext) {
    let panes = panes(cx, false);
    panes.update(cx, |p, cx| {
        p.frames(1280., 800., 0., false);
        p.set_right_open(true, cx);
        p.frames(1280., 800., 0., false);
        p.motion
            .borrow_mut()
            .advance(std::time::Duration::from_millis(180));
        let frames = p.frames(1280., 800., 0., false);
        let end = frames.end.unwrap();
        assert_eq!(frames.layout.auxiliary.right(), end.right());
        assert_eq!(frames.layout.auxiliary.w, 560.);
        assert_eq!(frames.layout.editor.right(), end.x);
    });
}

#[gpui::test]
fn keys_on_an_edge_step_the_width_and_close_below_the_minimum(cx: &mut TestAppContext) {
    let panes = panes(cx, true);
    let heard = events(&panes, cx);
    panes.update(cx, |p, cx| {
        p.frames(1600., 800., 0., true);
        // → widens the Explorer, ← widens the right sidebar.
        p.resize_by_keyboard(Side::Start, ResizeIntent::Increase, false, cx);
        p.frames(1600., 800., 0., true);
        assert_eq!(p.explorer().width, 332.);
        p.resize_by_keyboard(Side::End, ResizeIntent::Decrease, true, cx);
        p.frames(1600., 800., 0., true);
        assert_eq!(p.right().width, 584.);
        // End opens the Explorer at its widest within the room.
        p.resize_by_keyboard(Side::Start, ResizeIntent::Maximum, false, cx);
        assert_eq!(p.explorer().width, 520.);
        // Home closes it, to reopen at the minimum.
        p.frames(1600., 800., 0., true);
        p.resize_by_keyboard(Side::Start, ResizeIntent::Minimum, false, cx);
        assert_eq!(
            p.explorer(),
            SidePane {
                open: false,
                width: 220.
            }
        );
        // A closed pane has no edge to act on.
        p.resize_by_keyboard(Side::Start, ResizeIntent::Increase, false, cx);
        assert!(!p.explorer().open);
    });
    let committed = heard
        .borrow()
        .iter()
        .filter(|e| matches!(**e, PaneEvent::Committed(_)))
        .count();
    assert_eq!(committed, 4);
}

#[gpui::test]
fn the_closed_right_edge_takes_the_keys_of_its_lane(cx: &mut TestAppContext) {
    let panes = panes(cx, false);
    let heard = events(&panes, cx);
    panes.update(cx, |p, cx| {
        p.frames(1600., 800., 0., true);
        let stored = p.right().width;
        // ← widens the width it reopens at; it stays closed.
        p.resize_collapsed_by_keyboard(ResizeIntent::Decrease, false, cx);
        assert_eq!(
            p.right(),
            SidePane {
                open: false,
                width: stored + 12.
            }
        );
        // A step below the minimum keeps it closed at the minimum.
        for _ in 0..80 {
            p.resize_collapsed_by_keyboard(ResizeIntent::Increase, true, cx);
        }
        let (min, max) = p.config(Side::End).range();
        assert_eq!(
            p.right(),
            SidePane {
                open: false,
                width: min
            }
        );
        // End opens it at its widest; the open edge then owns the keys.
        p.resize_collapsed_by_keyboard(ResizeIntent::Maximum, false, cx);
        assert_eq!(
            p.right(),
            SidePane {
                open: true,
                width: max
            }
        );
        p.resize_collapsed_by_keyboard(ResizeIntent::Minimum, false, cx);
        assert!(p.right().open);
    });
    assert!(heard.borrow().contains(&PaneEvent::OpenChanged));
}

#[gpui::test]
fn the_window_minimum_is_handed_out_once_per_change(cx: &mut TestAppContext) {
    let panes = panes(cx, false);
    panes.update(cx, |p, cx| {
        assert_eq!(p.take_window_minimum(0.), Some(720.));
        assert_eq!(p.take_window_minimum(0.), None);
        p.set_right_open(true, cx);
        assert_eq!(p.take_window_minimum(0.), Some(868.));
    });
}

#[gpui::test]
fn headerless_frames_run_full_height_from_zero(cx: &mut TestAppContext) {
    let panes = panes(cx, true);
    panes.read_with(cx, |p, _| {
        let frames = p.frames_with_header(1280., 800., 0., 0., true);
        assert_eq!(frames.layout.header.h, 0.);
        assert_eq!(frames.layout.editor.y, 0.);
        assert_eq!(frames.layout.editor.h, 800.);
        let start = frames.start.expect("explorer frame");
        let end = frames.end.expect("right frame");
        assert_eq!((start.y, start.h), (0., 800.));
        assert_eq!((end.y, end.h), (0., 800.));
    });
}
