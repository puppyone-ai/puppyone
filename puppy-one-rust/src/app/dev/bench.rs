//! The whole window around an open Markdown document: frames while the
//! editor scrolls (real wheel events) and while the window resizes
//! (`tools/bench-editor.py`).
use crate::app::*;
use crate::bench::{self, Samples};
use core::prelude::v1::test;
use std::time::Instant;

#[test]
#[ignore = "benchmark: run in release through tools/bench-editor.py"]
fn window_frame_cost() {
    let temp = tempfile::tempdir().unwrap();
    let text = bench::markdown(bench::sections());
    let lines = text.lines().count();
    std::fs::write(temp.path().join("bench.md"), &text).unwrap();
    let workspace = crate::workspace::Workspace::open(temp.path()).unwrap();
    let document = workspace.read(std::path::Path::new("bench.md")).unwrap();
    let mut app = bench::app();
    app.executor().allow_parking();
    app.update(|cx| {
        bind_keys(cx);
        crate::ui::input::bind_keys(cx);
        crate::file_bench::engines::view::bind_keys(cx);
        crate::file_bench::viewers::csv::bind_keys(cx);
        crate::file_bench::host::bind_keys(cx);
    });
    let mut content = None;
    let (_, cx) = app.add_window_view(|w, cx| {
        let view = cx.new(|cx| Shell::new(w, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, w, cx)
    });
    let view = content.unwrap();
    cx.simulate_resize(size(px(1280.), px(800.)));
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.replace(Documents::default()));
        s.session
            .docs
            .update(cx, |d, _| d.workspace = Some(workspace));
        s.session
            .docs
            .update(cx, |d, _| d.document = Some(document.clone()));
        s.session.docs.update(cx, |d, _| {
            d.outgoing.push(crate::documents::HostMessage::Open {
                id: document.id.clone(),
                name: "bench.md".into(),
                text: document.text.clone(),
                revision: 0,
                external: false,
            })
        });
        s.sync_editor(w, cx);
    });
    let first = bench::draw(cx);
    bench::draw(cx);
    // Wheel events over the editor, a trackpad-like 24px each.
    let at = point(px(760.), px(420.));
    let mut scroll = Samples(Vec::new());
    for _ in 0..bench::frames() {
        let t = Instant::now();
        cx.simulate_event(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-24.))),
            ..Default::default()
        });
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        scroll.0.push(t.elapsed().as_secs_f64() * 1000.);
    }
    let mut resize = Samples(Vec::new());
    for i in 0..60 {
        cx.simulate_resize(size(px(1280. - 4. * (i + 1) as f32), px(800.)));
        resize.0.push(bench::draw(cx));
    }
    bench::report("window", lines, first, &scroll, &resize);
}

/// The panes' motion over an open Markdown document: what closing and
/// reopening the Explorer and narrowing it by its edge cost per frame, and
/// how often the Explorer itself renders meanwhile (`PUPPYONE_BENCH_FILE`
/// benchmarks a document of your own).
#[test]
#[ignore = "benchmark: run in release"]
fn pane_motion_frame_cost() {
    let temp = tempfile::tempdir().unwrap();
    let text = match std::env::var("PUPPYONE_BENCH_FILE") {
        Ok(path) => std::fs::read_to_string(path).unwrap(),
        Err(_) => bench::markdown(bench::sections()),
    };
    std::fs::write(temp.path().join("bench.md"), &text).unwrap();
    let workspace = crate::workspace::Workspace::open(temp.path()).unwrap();
    let document = workspace.read(std::path::Path::new("bench.md")).unwrap();
    let mut app = bench::app();
    app.executor().allow_parking();
    app.update(|cx| {
        bind_keys(cx);
        crate::ui::input::bind_keys(cx);
        crate::file_bench::engines::view::bind_keys(cx);
        crate::file_bench::viewers::csv::bind_keys(cx);
        crate::file_bench::host::bind_keys(cx);
    });
    let mut content = None;
    let (_, cx) = app.add_window_view(|w, cx| {
        let view = cx.new(|cx| Shell::new(w, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, w, cx)
    });
    let view = content.unwrap();
    cx.simulate_resize(size(px(1280.), px(800.)));
    view.update_in(cx, |s, w, cx| {
        s.session
            .docs
            .update(cx, |d, _| d.replace(Documents::default()));
        s.session
            .docs
            .update(cx, |d, _| d.workspace = Some(workspace));
        s.session
            .docs
            .update(cx, |d, _| d.document = Some(document.clone()));
        s.session.docs.update(cx, |d, _| {
            d.outgoing.push(crate::documents::HostMessage::Open {
                id: document.id.clone(),
                name: "bench.md".into(),
                text: document.text.clone(),
                revision: 0,
                external: false,
            })
        });
        s.sync_editor(w, cx);
    });
    for _ in 0..3 {
        bench::draw(cx);
    }
    let renders =
        |cx: &mut VisualTestContext| view.read_with(cx, |s, cx| s.explorer.view.read(cx).renders);
    let edge = |cx: &mut VisualTestContext| view.read_with(cx, |s, _| s.frame.layout.editor.x);
    // A toggle, then frames until the edge settles at `target`.
    let toggle = |cx: &mut VisualTestContext, label: &str, target: f32| {
        let before = renders(cx);
        let t = Instant::now();
        view.update_in(cx, |s, w, cx| s.command(Command::ToggleExplorer, w, cx));
        let command = t.elapsed().as_secs_f64() * 1000.;
        let mut frames = Samples(Vec::new());
        let started = Instant::now();
        while started.elapsed().as_millis() < 2000 {
            frames.0.push(bench::draw(cx));
            if edge(cx) == target {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        let rendered = renders(cx) - before;
        po_platform::outputln!(
            "PANES {label:<6} command {command:6.2}ms  frames {:3}  mean {:5.2}ms  p95 {:5.2}ms  max {:6.2}ms  Explorer renders {rendered}",
            frames.0.len(),
            frames.mean(),
            frames.p95(),
            frames.0.iter().cloned().fold(0., f64::max),
        );
    };
    for _ in 0..2 {
        toggle(cx, "close", 0.);
        toggle(cx, "open", 320.);
    }
    // Narrowing by the edge: every pointer sample is a frame.
    let before = renders(cx);
    let at = |x: f32| point(px(x), px(400.));
    cx.simulate_mouse_down(at(322.), MouseButton::Left, Modifiers::default());
    let mut frames = Samples(Vec::new());
    for i in 0..60 {
        cx.simulate_mouse_move(
            at(322. - 1.5 * i as f32),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
        frames.0.push(bench::draw(cx));
    }
    cx.simulate_mouse_up(at(232.), MouseButton::Left, Modifiers::default());
    po_platform::outputln!(
        "PANES drag   samples {:3}  mean {:5.2}ms  p95 {:5.2}ms  max {:6.2}ms  Explorer renders {}",
        frames.0.len(),
        frames.mean(),
        frames.p95(),
        frames.0.iter().cloned().fold(0., f64::max),
        renders(cx) - before,
    );
}

/// The same Markdown document resized in the IDE View (the editor is the
/// main pane) and in the ADE View (the editor is the right Context
/// Drawer's preview): window resizes and edge drags, frame by frame.
#[test]
#[ignore = "benchmark: compare ADE and IDE resize frames"]
fn ade_and_ide_resize_frame_cost() {
    use crate::app::explorer::ExplorerEvent;
    let temp = tempfile::tempdir().unwrap();
    let text = bench::markdown(bench::sections());
    std::fs::write(temp.path().join("bench.md"), &text).unwrap();
    let mut app = bench::app();
    app.executor().allow_parking();
    app.update(|cx| {
        bind_keys(cx);
        crate::ui::input::bind_keys(cx);
        crate::file_bench::engines::view::bind_keys(cx);
        crate::file_bench::viewers::csv::bind_keys(cx);
        crate::file_bench::host::bind_keys(cx);
    });
    let mut content = None;
    let (_, cx) = app.add_window_view(|w, cx| {
        let view = cx.new(|cx| Shell::new(w, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, w, cx)
    });
    let view = content.unwrap();
    cx.simulate_resize(size(px(1280.), px(800.)));
    view.update_in(cx, |s, w, cx| {
        s.session.docs.update(cx, |d, _| {
            d.begin(crate::documents::Intent::OpenFolder(
                temp.path().to_path_buf(),
            ))
        });
        s.receive(w, cx);
    });
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    while view.read_with(cx, |s, cx| s.workspace_root(cx).is_none()) {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        bench::draw(cx);
        assert!(Instant::now() < deadline, "folder failed to open");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let open = |cx: &mut VisualTestContext| {
        view.update_in(cx, |s, w, cx| {
            s.explorer_event(
                &ExplorerEvent::Open(std::path::PathBuf::from("bench.md")),
                w,
                cx,
            )
        });
        for _ in 0..20 {
            view.update_in(cx, |s, w, cx| s.receive(w, cx));
            cx.run_until_parked();
            bench::draw(cx);
        }
    };
    let report = |label: &str, frames: &Samples| {
        po_platform::outputln!(
            "RESIZE {label:<18} frames {:3}  mean {:6.2}ms  p95 {:6.2}ms  max {:6.2}ms",
            frames.0.len(),
            frames.mean(),
            frames.p95(),
            frames.0.iter().cloned().fold(0., f64::max),
        );
    };
    let resize = |cx: &mut VisualTestContext| {
        let mut frames = Samples(Vec::new());
        for i in 0..60 {
            cx.simulate_resize(size(px(1280. - 4. * (i + 1) as f32), px(800.)));
            frames.0.push(bench::draw(cx));
        }
        cx.simulate_resize(size(px(1280.), px(800.)));
        for _ in 0..3 {
            bench::draw(cx);
        }
        frames
    };
    let drag = |cx: &mut VisualTestContext, from: f32, step: f32| {
        let at = |x: f32| point(px(x), px(400.));
        cx.simulate_mouse_move(at(from), None, Modifiers::default());
        bench::draw(cx);
        cx.simulate_mouse_down(at(from), MouseButton::Left, Modifiers::default());
        let mut frames = Samples(Vec::new());
        for i in 1..=60 {
            cx.simulate_mouse_move(
                at(from + step * i as f32),
                Some(MouseButton::Left),
                Modifiers::default(),
            );
            frames.0.push(bench::draw(cx));
        }
        cx.simulate_mouse_up(
            at(from + step * 60.),
            MouseButton::Left,
            Modifiers::default(),
        );
        for _ in 0..3 {
            bench::draw(cx);
        }
        frames
    };
    // IDE View: the document is the main pane.
    open(cx);
    report("ide window", &resize(cx));
    let explorer_edge = view.read_with(cx, |s, _| s.frame.layout.editor.x);
    report("ide explorer edge", &drag(cx, explorer_edge, -1.5));
    // ADE View: the document is the Context Drawer's preview.
    view.update_in(cx, |s, w, cx| {
        s.command(
            Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
            w,
            cx,
        )
    });
    for _ in 0..5 {
        cx.run_until_parked();
        bench::draw(cx);
    }
    open(cx);
    let shown = view.read_with(cx, |s, cx| s.right_shows(Surface::Preview, cx));
    po_platform::outputln!("RESIZE ade preview shown: {shown}");
    report("ade window", &resize(cx));
    let drawer_edge = view.read_with(cx, |s, _| s.frame.layout.editor.right());
    report("ade drawer edge", &drag(cx, drawer_edge, -3.));
}
