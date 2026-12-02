use super::*;
use core::prelude::v1::test;

const BLANK: &str = r#"{"type":"excalidraw","version":2,"elements":[],"appState":{},"files":{}}"#;

#[test]
fn the_page_carries_the_board_and_names_the_sdk_assets() {
    let boot = serde_json::json!({ "text": "{\"type\":\"</script>\"}" });
    let html = page(&boot, true);
    assert!(html.contains(r#"class="dark" data-initial-theme="dark""#));
    assert!(html.contains("color-scheme:dark"));
    assert!(html.contains(r#"new URL("__assets__/excalidraw/",document.baseURI)"#));
    assert!(html.contains(r#"id="desktop-overlay-root" class="desktop-overlay-root dark""#));
    assert!(!html.contains("\"</script>"));
    for body in [
        r#"{"type":"ready"}"#,
        r#"{"type":"content","text":"x"}"#,
        r#"{"type":"link","link":"https://example.com"}"#,
    ] {
        assert!(
            serde_json::from_str::<Inbound>(body).is_err(),
            "unowned message: {body}"
        );
    }
}

fn surface(cx: &mut VisualTestContext, text: &str, pack: bool, dir: &Path) -> WhiteboardSurface {
    cx.update(|window, cx| {
        let request = SurfaceRequest {
            id: "whiteboard-test",
            name: "boards/plan.excalidraw",
            input: SurfaceInput::Text(text),
            format: crate::formats::of("boards/plan.excalidraw"),
            resolved_extension: Some("excalidraw"),
            dark: false,
            scale: Scale::default(),
            workspace: None,
            file_mode: false,
            folder: None,
            web_source: None,
            assets: None,
            references: None,
            source_kind: crate::file_bench::registry::SourceKind::Local,
            models: Default::default(),
        };
        // These tests qualify the host protocol and source editor. The separate
        // required real-pack test qualifies the full SDK assets.
        let pack = pack.then(|| ExcalidrawPack {
            version: "fixture".into(),
            script: Arc::from([]),
            style: Arc::from([]),
            dir: dir.into(),
        });
        open_with_pack(&request, pack, window, cx)
    })
}
fn generation(s: &WhiteboardSurface, cx: &VisualTestContext) -> u64 {
    s.board.read_with(cx, |v, _| v.generation)
}
fn message(s: &WhiteboardSurface, cx: &mut VisualTestContext, value: serde_json::Value) {
    let inbound = serde_json::from_value(value).unwrap();
    s.board.update(cx, |v, cx| v.receive(inbound, cx));
}
fn ready(s: &WhiteboardSurface, cx: &mut VisualTestContext) {
    let g = generation(s, cx);
    message(s, cx, serde_json::json!({"type":"ready", "generation":g}));
}
fn content(s: &WhiteboardSurface, cx: &mut VisualTestContext, g: u64, text: &str) {
    message(
        s,
        cx,
        serde_json::json!({"type":"content", "generation":g, "text":text}),
    );
}
fn text(s: &WhiteboardSurface, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| s.text(cx).unwrap())
}

#[gpui::test]
fn an_external_replacement_rejects_content_already_queued_by_the_previous_scene(
    app: &mut TestAppContext,
) {
    let (_window, cx) = app.add_window_view(|_, _| EmptyView);
    let dir = tempfile::tempdir().unwrap();
    let s = surface(cx, BLANK, true, dir.path());
    let scripts = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = scripts.clone();
    let frame = s.board.read_with(cx, |v, _| v.frame.clone().unwrap());
    frame.update(cx, |f, _| {
        f.record_evaluations(move |script| log.borrow_mut().push(script.to_owned()))
    });
    ready(&s, cx);
    let old = generation(&s, cx);
    let external = format!("\n{BLANK}\n");
    cx.update(|w, cx| s.replace_text(&external, w, cx));
    content(&s, cx, old, "obsolete queued scene");
    assert_eq!(text(&s, cx), external);
    assert_eq!(
        s.board.read_with(cx, |v, _| v.frame.clone().unwrap()),
        frame,
        "ready-page resets must not recreate the frame"
    );
    assert!(s.board.read_with(cx, |v, _| v.ready));
    let scripts = scripts.borrow();
    assert_eq!(scripts.len(), 1);
    let payload = scripts[0]
        .strip_prefix("window.__puppyoneWhiteboard&&window.__puppyoneWhiteboard(")
        .unwrap()
        .strip_suffix(')')
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(payload).unwrap();
    assert_eq!(
        payload,
        serde_json::json!({"type":"reset", "text":external, "generation":generation(&s,cx)})
    );
    let current = generation(&s, cx);
    assert_ne!(old, current);
    let changed = BLANK.replace("{}", "{\"viewBackgroundColor\":\"#ff0000\"}");
    content(&s, cx, current, &changed);
    assert_eq!(text(&s, cx), changed);
}

#[gpui::test]
fn original_bytes_and_read_only_transitions_keep_one_owned_document(app: &mut TestAppContext) {
    let (_window, cx) = app.add_window_view(|_, _| EmptyView);
    let dir = tempfile::tempdir().unwrap();
    let original = format!("\n{BLANK}\n");
    let s = surface(cx, &original, true, dir.path());
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    let _subscription =
        cx.update(|_, cx| s.subscribe(Rc::new(move |e, _| log.borrow_mut().push(e)), cx));
    let before_ready = generation(&s, cx);
    content(&s, cx, before_ready, "not ready");
    ready(&s, cx);
    content(&s, cx, before_ready, &original);
    assert_eq!(text(&s, cx), original);
    cx.run_until_parked();
    assert!(seen.borrow().is_empty());
    content(&s, cx, before_ready, BLANK);
    cx.run_until_parked();
    assert_eq!(*seen.borrow(), [SurfaceEvent::Changed]);
    cx.update(|w, cx| s.apply(true, false, Scale::default(), w, cx));
    ready(&s, cx);
    let readonly = generation(&s, cx);
    content(&s, cx, readonly, "read only");
    cx.update(|w, cx| s.apply(false, false, Scale::default(), w, cx));
    ready(&s, cx);
    content(&s, cx, before_ready, "queued before freeze");
    content(&s, cx, readonly, "queued during freeze");
    assert_eq!(text(&s, cx), BLANK);
    cx.run_until_parked();
    assert_eq!(seen.borrow().len(), 1);
}

#[gpui::test]
fn source_mode_retires_board_writes_and_returns_the_latest_json(app: &mut TestAppContext) {
    let (_window, cx) = app.add_window_view(|_, _| EmptyView);
    let dir = tempfile::tempdir().unwrap();
    let s = surface(cx, BLANK, true, dir.path());
    ready(&s, cx);
    let old = generation(&s, cx);
    cx.update(|w, cx| s.pane_segment(crate::file_bench::registry::PaneSegmentId::Source, w, cx));
    assert_eq!(s.mode.get(), Mode::Source);
    assert!(!s.board.read_with(cx, |v, _| v.active));
    content(&s, cx, old, "late board");
    let edited = format!("\n{BLANK}\n");
    cx.update(|w, cx| s.source.replace_text(&edited, w, cx));
    assert_eq!(text(&s, cx), edited);
    cx.update(|w, cx| s.pane_segment(crate::file_bench::registry::PaneSegmentId::Live, w, cx));
    ready(&s, cx);
    content(&s, cx, old, "late after returning");
    assert_eq!(s.mode.get(), Mode::Board);
    assert_eq!(text(&s, cx), edited);
}

#[gpui::test]
fn missing_packs_still_allow_source_repair_and_never_admit_page_messages(app: &mut TestAppContext) {
    let (_window, cx) = app.add_window_view(|_, _| EmptyView);
    let dir = tempfile::tempdir().unwrap();
    for invalid in [
        "",
        "{",
        "{}",
        r#"{"type":"excalidraw","version":99,"elements":[]}"#,
        r#"{"type":"excalidraw","version":2,"elements":[null]}"#,
    ] {
        let s = surface(cx, invalid, false, dir.path());
        ready(&s, cx);
        let g = generation(&s, cx);
        content(&s, cx, g, BLANK);
        assert_eq!(text(&s, cx), invalid);
        cx.update(|w, cx| s.pane_segment(crate::file_bench::registry::PaneSegmentId::Source, w, cx));
        assert_eq!(text(&s, cx), invalid);
        cx.update(|w, cx| s.source.replace_text(BLANK, w, cx));
        cx.update(|w, cx| s.pane_segment(crate::file_bench::registry::PaneSegmentId::Live, w, cx));
        assert_eq!(text(&s, cx), BLANK);
        assert!(!s.board.read_with(cx, |v, _| v.ready));
    }
}

struct EmptyView;
impl Render for EmptyView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[test]
fn the_bundled_bridge_and_real_product_model_preserve_scene_acceptance() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = crate::platform::process::run(
        Path::new("node"),
        &["tools/verify-whiteboard-bridge.mjs"],
        &root,
        None,
        std::time::Duration::from_secs(30),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .expect("the actual product model and native bridge must execute");
    let result: serde_json::Value =
        serde_json::from_slice(&result).expect("structured bridge receipt");
    assert_eq!(result["passed"], true);
    let expected = [
        "original-bytes-semantic-edit-detach",
        "external-reset-and-stale-scene",
        "invalid-scene-0-source-repair",
        "invalid-scene-1-source-repair",
        "invalid-scene-2-source-repair",
        "invalid-scene-3-source-repair",
        "invalid-scene-4-source-repair",
        "embedded-image-properties",
        "read-only-owner-replacement-links",
    ];
    assert_eq!(result["checks"], serde_json::json!(expected));
}

#[gpui::test]
fn only_the_current_ready_board_can_open_workspace_links(app: &mut TestAppContext) {
    let (_window, cx) = app.add_window_view(|_, _| EmptyView);
    let dir = tempfile::tempdir().unwrap();
    let s = surface(cx, BLANK, true, dir.path());
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    let _subscription = cx.update(|_, cx| {
        s.set_reference_context(
            Some(ReferenceContext {
                source: "boards/plan.excalidraw".into(),
                index: Arc::new(navigation::ReferenceIndex::new(vec![
                    navigation::Document {
                        path: "notes/a.md".into(),
                        name: "a.md".into(),
                    },
                ])),
            }),
            cx,
        );
        s.subscribe(Rc::new(move |event, _| log.borrow_mut().push(event)), cx)
    });
    let old = generation(&s, cx);
    message(
        &s,
        cx,
        serde_json::json!({"type":"link","generation":old,"link":"../notes/a.md"}),
    );
    // A pre-ready theme change retires the old frame and its handshake.
    cx.update(|w, cx| s.apply(false, true, Scale::default(), w, cx));
    message(&s, cx, serde_json::json!({"type":"ready","generation":old}));
    assert!(!s.board.read_with(cx, |v, _| v.ready));
    ready(&s, cx);
    message(
        &s,
        cx,
        serde_json::json!({"type":"link","generation":old,"link":"../notes/a.md"}),
    );
    let current = generation(&s, cx);
    message(
        &s,
        cx,
        serde_json::json!({"type":"link","generation":current,"link":"javascript:alert(1)"}),
    );
    message(
        &s,
        cx,
        serde_json::json!({"type":"link","generation":current,"link":"../notes/a.md"}),
    );
    cx.run_until_parked();
    assert_eq!(
        *seen.borrow(),
        [SurfaceEvent::OpenPaths(vec!["notes/a.md".into()])]
    );
    cx.update(|w, cx| s.pane_segment(crate::file_bench::registry::PaneSegmentId::Source, w, cx));
    let inactive = generation(&s, cx);
    ready(&s, cx);
    message(
        &s,
        cx,
        serde_json::json!({"type":"link","generation":inactive,"link":"../notes/a.md"}),
    );
    cx.run_until_parked();
    assert_eq!(seen.borrow().len(), 1);
}

#[gpui::test]
fn ready_theme_and_history_commands_keep_the_same_frame_and_read_only_fences(
    app: &mut TestAppContext,
) {
    let (_window, cx) = app.add_window_view(|_, _| EmptyView);
    let dir = tempfile::tempdir().unwrap();
    let s = surface(cx, BLANK, true, dir.path());
    let scripts = Rc::new(std::cell::RefCell::new(Vec::<serde_json::Value>::new()));
    let log = scripts.clone();
    let frame = s.board.read_with(cx, |v, _| v.frame.clone().unwrap());
    frame.update(cx, |f, _| {
        f.record_evaluations(move |script| {
            let body = script
                .strip_prefix("window.__puppyoneWhiteboard&&window.__puppyoneWhiteboard(")
                .unwrap()
                .strip_suffix(')')
                .unwrap();
            log.borrow_mut().push(serde_json::from_str(body).unwrap());
        })
    });
    ready(&s, cx);
    let old = generation(&s, cx);
    cx.update(|w, cx| {
        s.apply(false, true, Scale::default(), w, cx);
        s.undo(false, w, cx);
        s.undo(true, w, cx);
        s.apply(true, true, Scale::default(), w, cx);
        s.undo(false, w, cx);
    });
    assert_eq!(
        s.board.read_with(cx, |v, _| v.frame.clone().unwrap()),
        frame
    );
    assert_eq!(
        scripts
            .borrow()
            .iter()
            .map(|v| v["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["theme", "history", "history", "enabled"]
    );
    assert_eq!(scripts.borrow()[1]["direction"], "undo");
    assert_eq!(scripts.borrow()[2]["direction"], "redo");
    assert_eq!(scripts.borrow()[3]["value"], false);
    assert_eq!(text(&s, cx), BLANK);
    cx.update(|w, cx| s.apply(false, true, Scale::default(), w, cx));
    content(&s, cx, old, "queued before read-only");
    assert_eq!(text(&s, cx), BLANK);
}

#[gpui::test]
fn pack_verification_runs_off_the_ui_thread_and_mounts_the_latest_document(
    app: &mut TestAppContext,
) {
    app.executor().allow_parking();
    let (_window, cx) = app.add_window_view(|_, _| EmptyView);
    let dir = tempfile::tempdir().unwrap();
    let s = surface(cx, BLANK, false, dir.path());
    let ui_thread = std::thread::current().id();
    let (started, begin) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let path = dir.path().to_path_buf();
    s.board.update(cx, |v, cx| {
        v.start_load(
            move || {
                started.send(std::thread::current().id()).unwrap();
                wait.recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                Some(ExcalidrawPack {
                    version: "fixture".into(),
                    script: Arc::from([]),
                    style: Arc::from([]),
                    dir: path,
                })
            },
            cx,
        )
    });
    assert_ne!(
        begin
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap(),
        ui_thread
    );
    // The worker is deliberately held while the real source editor remains usable.
    cx.update(|w, cx| s.pane_segment(crate::file_bench::registry::PaneSegmentId::Source, w, cx));
    let edited = format!("\n{BLANK}\n");
    cx.update(|w, cx| {
        s.source.replace_text(&edited, w, cx);
        s.apply(true, true, Scale::default(), w, cx);
    });
    assert_eq!(text(&s, cx), edited);
    assert!(s.board.read_with(cx, |v, _| v.loading));
    s.board.update(cx, |v, cx| {
        v.start_install(cx);
        assert!(!v.installing, "loading cannot also start installation");
        v.start_load(|| panic!("duplicate loading must not start"), cx);
    });
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while s.board.read_with(cx, |v, _| v.loading) {
        cx.run_until_parked();
        assert!(
            std::time::Instant::now() < deadline,
            "loading did not settle"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(s.mode.get(), Mode::Source);
    assert_eq!(text(&s, cx), edited);
    assert!(s.board.read_with(cx, |v, _| v.frame.is_some()
        && !v.enabled
        && !v.active
        && v.dark));
    cx.update(|w, cx| s.pane_segment(crate::file_bench::registry::PaneSegmentId::Live, w, cx));
    assert_eq!(text(&s, cx), edited);
    assert!(s.board.read_with(cx, |v, _| !v.enabled));
}

#[gpui::test]
fn closing_a_board_during_pack_loading_discards_its_result(app: &mut TestAppContext) {
    app.executor().allow_parking();
    let (started, begin) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let (finished, done) = std::sync::mpsc::channel();
    let view =
        app.new(|_| WhiteboardView::new("plan.excalidraw".into(), None, BLANK.into(), false));
    let weak = view.downgrade();
    view.update(app, |v, cx| {
        v.start_load(
            move || {
                started.send(()).unwrap();
                wait.recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                finished.send(()).unwrap();
                None
            },
            cx,
        )
    });
    begin
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    drop(view);
    app.run_until_parked();
    assert!(weak.upgrade().is_none());
    release.send(()).unwrap();
    done.recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    app.run_until_parked();
    assert!(weak.upgrade().is_none());
}

#[gpui::test]
fn a_missing_pack_finishes_loading_without_changing_source_or_starting_installation(
    app: &mut TestAppContext,
) {
    app.executor().allow_parking();
    let (_window, cx) = app.add_window_view(|_, _| EmptyView);
    let dir = tempfile::tempdir().unwrap();
    let s = surface(cx, "{broken", false, dir.path());
    s.board.update(cx, |v, cx| v.start_load(|| None, cx));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while s.board.read_with(cx, |v, _| v.loading) {
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(text(&s, cx), "{broken");
    assert!(s.board.read_with(cx, |v, _| v.pack.is_none()
        && v.frame.is_none()
        && !v.installing));
    cx.update(|w, cx| s.pane_segment(crate::file_bench::registry::PaneSegmentId::Source, w, cx));
    assert_eq!(text(&s, cx), "{broken");
}

#[test]
fn the_installed_sdk_has_every_host_patch_and_executes_resize_callbacks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bytes = crate::platform::process::run(
        Path::new("node"),
        &["tools/verify-whiteboard-sdk.mjs"],
        &root,
        None,
        std::time::Duration::from_secs(30),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .expect("actual pinned SDK host patches must execute");
    let result: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(result["passed"], true);
    let expected: Vec<String> = ["dev", "prod"]
        .into_iter()
        .flat_map(|build| {
            [
                "desktop-layout-overlay-and-offsets",
                "idempotent-and-fail-closed",
                "observer-repaints-after-unchanged-dimensions",
                "native-resize-updates-before-observer",
            ]
            .into_iter()
            .map(move |name| format!("{build}:{name}"))
        })
        .collect();
    assert_eq!(result["checks"], serde_json::json!(expected));
}

/// Frames shown one at a time, as panes are when the window switches tabs.
struct Frames {
    frames: Vec<Entity<WebFrame>>,
    shown: usize,
}
impl Render for Frames {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.frames.get(self.shown).cloned())
    }
}

/// A board whose engine the per-window WebView cap released comes back as
/// the document is now, under the generation its messages must carry, and
/// is not written to before the recreated page reports ready.
#[gpui::test]
fn an_evicted_board_returns_with_the_current_text_and_generation(app: &mut TestAppContext) {
    use crate::web_host::MAX_LIVE_WEBVIEWS_PER_WINDOW;
    let (frames, cx) = app.add_window_view(|_, _| Frames {
        frames: Vec::new(),
        shown: 0,
    });
    let dir = tempfile::tempdir().unwrap();
    let s = surface(cx, BLANK, true, dir.path());
    let board = s.board.read_with(cx, |v, _| v.frame.clone().unwrap());
    frames.update(cx, |f, cx| {
        f.frames.push(board.clone());
        for i in 0..MAX_LIVE_WEBVIEWS_PER_WINDOW {
            f.frames.push(cx.new(|_| {
                WebFrame::new(
                    Some(Content {
                        root: None,
                        source: None,
                        entry: Entry::Html(format!("<p>other {i}</p>")),
                        max_bytes: 0,
                        assets: vec![],
                        ipc: None,
                        policy: None,
                        frames: None,
                        disk_assets: None,
                        locked: false,
                    }),
                    false,
                )
            }));
        }
    });
    let show = |cx: &mut VisualTestContext, index: usize| {
        frames.update(cx, |f, cx| {
            f.shown = index;
            cx.notify();
        });
        cx.update(|w, cx| w.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    show(cx, 0);
    ready(&s, cx);
    let external = BLANK.replace("{}}", "{\"viewBackgroundColor\":\"#00ff00\"}}");
    cx.update(|w, cx| s.replace_text(&external, w, cx));
    for index in 1..=MAX_LIVE_WEBVIEWS_PER_WINDOW {
        show(cx, index);
    }
    assert!(
        !board.read_with(cx, |f, _| f.is_resident()),
        "the cap released the board"
    );
    show(cx, 0);
    assert!(board.read_with(cx, |f, _| f.is_resident()));
    let current = generation(&s, cx);
    let entry = board.read_with(cx, |f, _| f.entry_html().unwrap().to_owned());
    assert!(
        entry.contains("00ff00"),
        "the board came back with old text"
    );
    assert!(
        entry.contains(&format!("\\\"generation\\\":{current}"))
            || entry.contains(&format!("\"generation\":{current}")),
        "the board came back under an old generation"
    );
    assert!(
        !s.board.read_with(cx, |v, _| v.ready),
        "a recreated page is written to before it is ready"
    );
    ready(&s, cx);
    assert!(s.board.read_with(cx, |v, _| v.ready));
}

/// Drawing makes the SDK the only holder of the undo history, so the page
/// stays resident until a reset replaces the scene and its history.
#[gpui::test]
fn a_board_that_drew_holds_its_page_until_a_reset(app: &mut TestAppContext) {
    let (_window, cx) = app.add_window_view(|_, _| EmptyView);
    let dir = tempfile::tempdir().unwrap();
    let s = surface(cx, BLANK, true, dir.path());
    let pinned = |cx: &mut VisualTestContext| {
        let frame = s.board.read_with(cx, |v, _| v.frame.clone().unwrap());
        (
            cx.update(|_, cx| s.holds_page_history(cx)),
            frame.read_with(cx, |f, _| f.is_pinned()),
        )
    };
    ready(&s, cx);
    assert_eq!(pinned(cx), (false, false));
    let drawn = BLANK.replace("{}}", "{\"viewBackgroundColor\":\"#0000ff\"}}");
    content(&s, cx, generation(&s, cx), &drawn);
    assert_eq!(pinned(cx), (true, true));
    cx.update(|w, cx| s.replace_text(BLANK, w, cx));
    assert_eq!(pinned(cx), (false, false));
}
