use super::*;
use crate::file_bench::registry::{EditorDocument, SourceKind, SurfaceInput, resolve};
use core::prelude::v1::test;

#[test]
fn previews_carry_the_interaction_stylesheet_and_empty_pages_are_recognised() {
    use super::{interact::preview_html, preview::INTERACTIVE_CSP};
    let page = preview_html(
        "<html><head><title>x</title></head><body>hi</body></html>",
        INTERACTIVE_CSP,
        "",
    );
    assert!(page.contains("puppyone-html-preview-interaction"));
    assert!(
        page.find("puppyone-html-preview-interaction").unwrap() < page.find("</head>").unwrap()
    );
    assert!(page.contains("connect-src https:"));
    assert!(
        preview_html("<p>bare</p>", INTERACTIVE_CSP, "")
            .starts_with("<meta http-equiv=\"Content-Security-Policy\"")
    );
    assert!(is_empty_page(
        "<!DOCTYPE html>\n<html><head></head><body>\n</body></html>"
    ));
    assert!(is_empty_page("  <!-- nothing -->  "));
    assert!(!is_empty_page("<body><p>content</p></body>"));
}

/// `htmlDocumentEmpty.test.ts`: `recognizes an empty page without
/// changing its source`; `keeps visible and potentially dynamic content
/// in the preview`.
#[test]
fn an_empty_page_is_recognised_and_dynamic_content_is_kept() {
    for source in [
        "",
        " \n",
        "<!-- empty -->",
        "<!doctype html><html><head><title>Untitled</title><meta charset=\"utf-8\"></head><body>\n</body></html>",
        // The New HTML document template.
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <title>Untitled</title>\n</head>\n<body>\n\n</body>\n</html>\n",
    ] {
        assert!(is_empty_page(source), "{source:?}");
    }
    for source in [
        "<h1>Hello</h1>",
        "<img src=\"cover.png\">",
        "<svg></svg>",
        "<canvas></canvas>",
        "<div id=\"root\"></div><script>document.querySelector(\"#root\").textContent=\"Ready\"</script>",
        "<script>document.body.textContent=\"Ready\"</script>",
        "<style>body::before{content:\"Hello\"}</style>",
        "<link rel=\"stylesheet\" href=\"page.css\">",
        "<meta http-equiv=\"refresh\" content=\"0;url=next.html\">",
    ] {
        assert!(!is_empty_page(source), "{source:?}");
    }
}

pub(super) fn open_html_surface(
    id: &str,
    name: &str,
    text: &str,
    workspace: Option<std::sync::Arc<crate::workspace::Workspace>>,
    folder: Option<std::path::PathBuf>,
    window: &mut Window,
    cx: &mut App,
) -> HtmlSurface {
    let doc = EditorDocument::local(name);
    let resolved = resolve(&doc);
    let request = SurfaceRequest {
        id,
        name,
        input: SurfaceInput::Text(text),
        format: resolved.format,
        resolved_extension: Some(".html"),
        dark: false,
        scale: Scale::default(),
        workspace,
        file_mode: false,
        folder,
        web_source: None,
        assets: None,
        references: None,
        source_kind: SourceKind::Local,
        models: Default::default(),
    };
    let source: Rc<dyn ViewerSurface> =
        Rc::from(code::open_with(&request, None, false, window, cx));
    let scroll_ratio = Rc::new(Cell::new(0.0f32));
    let interact = Interact::new(&request, source.clone(), scroll_ratio.clone(), window, cx);
    interact.refresh(cx);
    let empty = cx.new(|_| EmptyPage);
    HtmlSurface {
        source,
        interact,
        empty,
        mode: Rc::new(Cell::new(Mode::Preview)),
        file_mode: false,
        source_panel: Rc::new(Cell::new(false)),
        split: None,
        refresh_task: Rc::default(),
        dark: Rc::new(Cell::new(false)),
        name: Rc::new(RefCell::new(name.to_owned())),
        read_only: Rc::new(Cell::new(false)),
        scroll_ratio,
        visual: Rc::new(RefCell::new(None)),
        scripts_note: Rc::default(),
    }
}

/// `VW-22`, `VW-23` & `VW-41`: Switching out of `Mode::Edit` waits for the
/// `prepare` flush barrier and commits any final `Inbound::Edit` draft into
/// `source` before destroying `Session`, while preserving `scroll_ratio`
/// across `Preview` and `Edit`.
#[gpui::test]
fn prepare_barrier_flushes_pending_visual_draft_and_preserves_scroll_ratio(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
    });
    let text = "<!doctype html><html><head></head><body><h1>Draft</h1></body></html>";
    let (_, cx) = cx.add_window_view(|_, _| EmptyPage);
    let surface: Rc<HtmlSurface> = cx.update(|window, cx| {
        Rc::new(open_html_surface(
            "html-prep",
            "site/index.html",
            text,
            None,
            None,
            window,
            cx,
        ))
    });

    // 1. Scroll in Preview (`VW-23`), then enter Edit mode.
    cx.update(|_, cx| {
        surface.html_page_deliver(r#"{"type":"scroll","ratio":0.62}"#, cx);
        assert!((surface.scroll_ratio() - 0.62).abs() < 0.001);
    });
    cx.update(|window, cx| surface.pane_segment(PaneSegmentId::Edit, window, cx));
    assert!(cx.update(|_, _| surface.html_visual_deliver(r#"{"type":"ready"}"#)));
    cx.run_until_parked();

    // Scroll inside Edit mode updates the shared `viewportState`.
    assert!(cx.update(|_, _| surface.html_visual_deliver(r#"{"type":"scroll","ratio":0.78}"#)));
    cx.run_until_parked();
    assert!((surface.scroll_ratio() - 0.78).abs() < 0.001);

    // 2. Request switching out of Edit -> Preview: Session stays alive until `prepared`!
    cx.update(|window, cx| surface.pane_segment(PaneSegmentId::Preview, window, cx));
    cx.update(|_, cx| {
        assert_eq!(surface.pane(cx).segmented.unwrap().value, "edit");
        assert!(surface.composing(cx));
    });

    // Page's `registerPrepare` flushes its active block draft, then replies `prepared`.
    let from = text.find("Draft").unwrap();
    let flush_edit = format!(
        r#"{{"type":"edit","generation":1,"edits":[{{"from":{from},"to":{},"insert":"Committed"}}]}}"#,
        from + 5
    );
    assert!(cx.update(|_, _| surface.html_visual_deliver(&flush_edit)));
    assert!(cx.update(|_, _| surface.html_visual_deliver(r#"{"type":"prepared","request":1}"#)));
    cx.run_until_parked();

    cx.update(|_, cx| {
        assert_eq!(surface.pane(cx).segmented.unwrap().value, "preview");
        assert!(!surface.composing(cx));
        assert_eq!(
            surface.text(cx).as_deref(),
            Some(text.replace("Draft", "Committed").as_str())
        );
        // Preview's regenerated entry HTML carries the preserved 0.78 scroll ratio!
        let html = surface.interact.current_entry_html(cx).unwrap();
        assert!(html.contains("init=0.780000"), "{html}");
    });
}

/// Leaves Edit the way the page does: its last scroll position, then the
/// answer to the `prepare` barrier.
fn leave_edit(surface: &HtmlSurface, ratio: f32, cx: &mut VisualTestContext) {
    cx.update(|window, cx| surface.pane_segment(PaneSegmentId::Preview, window, cx));
    let scroll = format!(r#"{{"type":"scroll","ratio":{ratio}}}"#);
    assert!(cx.update(|_, _| surface.html_visual_deliver(&scroll)));
    assert!(cx.update(|_, _| surface.html_visual_deliver(r#"{"type":"prepared","request":1}"#)));
    cx.run_until_parked();
    assert_eq!(surface.mode.get(), Mode::Preview);
}

fn enter_edit(surface: &HtmlSurface, cx: &mut VisualTestContext) {
    cx.update(|window, cx| surface.pane_segment(PaneSegmentId::Edit, window, cx));
    assert!(cx.update(|_, _| surface.html_visual_deliver(r#"{"type":"ready"}"#)));
    cx.run_until_parked();
}

/// Edit and back costs the page nothing: an unchanged document keeps the
/// running page (what its scripts drew, the resources it read) and only
/// follows a scroll made in Edit; Source and back does the same; a
/// changed document loads again.
#[gpui::test]
fn a_round_trip_keeps_the_running_page_unless_the_document_changed(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
    });
    let text =
        "<!doctype html><html><body><h1>Chart</h1><script src=\"page.js\"></script></body></html>";
    let (_, cx) = cx.add_window_view(|_, _| EmptyPage);
    let surface: Rc<HtmlSurface> = cx.update(|window, cx| {
        Rc::new(open_html_surface(
            "html-keep",
            "site/index.html",
            text,
            None,
            None,
            window,
            cx,
        ))
    });
    let evaluated: Rc<RefCell<Vec<String>>> = Rc::default();
    let recorder = evaluated.clone();
    cx.update(|_, cx| {
        surface.interact.frame.update(cx, |f, _| {
            f.record_evaluations(move |script| recorder.borrow_mut().push(script.into()))
        })
    });
    let shown = cx.update(|_, _| surface.interact.generation());
    let scrolled_to = |ratio: &str| {
        evaluated
            .borrow()
            .iter()
            .any(|s| s.contains("scrollTo") && s.contains(ratio))
    };

    // Interact was scrolled to 0.3; Edit, left where it opened.
    cx.update(|_, cx| surface.html_page_deliver(r#"{"type":"scroll","ratio":0.3}"#, cx));
    enter_edit(&surface, cx);
    leave_edit(&surface, 0.3, cx);
    assert_eq!(cx.update(|_, _| surface.interact.generation()), shown);
    assert!(!scrolled_to("0.300000"));

    // Edit's page is too short to scroll: Interact stays where it was
    // and is asked for its own position again.
    enter_edit(&surface, cx);
    evaluated.borrow_mut().clear();
    leave_edit(&surface, 0., cx);
    assert_eq!(cx.update(|_, _| surface.interact.generation()), shown);
    assert!(
        evaluated
            .borrow()
            .iter()
            .any(|s| s.contains("__puppyoneReportScroll()"))
    );
    assert!(!scrolled_to("0.000000"));

    // Scrolled in Edit: Interact follows, still without loading again.
    cx.update(|_, cx| surface.html_page_deliver(r#"{"type":"scroll","ratio":0.3}"#, cx));
    enter_edit(&surface, cx);
    leave_edit(&surface, 0.7, cx);
    assert_eq!(cx.update(|_, _| surface.interact.generation()), shown);
    assert!(scrolled_to("0.700000"));

    // Source and back, nothing typed.
    cx.update(|window, cx| {
        surface.pane_segment(PaneSegmentId::Source, window, cx);
        surface.pane_segment(PaneSegmentId::Preview, window, cx);
    });
    assert_eq!(cx.update(|_, _| surface.interact.generation()), shown);

    // An edit made in Edit: the page loads the new text.
    enter_edit(&surface, cx);
    let from = text.find("Chart").unwrap();
    let edit = format!(
        r#"{{"type":"edit","generation":1,"edits":[{{"from":{from},"to":{},"insert":"Plot"}}]}}"#,
        from + 5
    );
    assert!(cx.update(|_, _| surface.html_visual_deliver(&edit)));
    leave_edit(&surface, 0.7, cx);
    assert!(cx.update(|_, _| surface.interact.generation()) > shown);
    let html = cx.update(|_, cx| surface.interact.current_entry_html(cx).unwrap());
    assert!(html.contains("<h1>Plot</h1>"), "{html}");
}

/// Edit does not run the page's scripts, and says so once per document:
/// closed, the note stays closed; a page without scripts has none.
#[gpui::test]
fn edit_says_the_page_scripts_do_not_run_there(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
    });
    let (_, cx) = cx.add_window_view(|_, _| EmptyPage);
    let open = |text: &str, cx: &mut VisualTestContext| -> Rc<HtmlSurface> {
        cx.update(|window, cx| {
            Rc::new(open_html_surface(
                "html-note",
                "site/index.html",
                text,
                None,
                None,
                window,
                cx,
            ))
        })
    };
    let plain = open("<!doctype html><body><h1>Plain</h1></body>", cx);
    enter_edit(&plain, cx);
    assert_eq!(plain.scripts_note.get(), ScriptsNote::Hidden);

    let drawn = open(
        "<!doctype html><body><div id=\"chart\"></div><script src=\"page.js\"></script></body>",
        cx,
    );
    enter_edit(&drawn, cx);
    assert_eq!(drawn.scripts_note.get(), ScriptsNote::Shown);
    drawn.scripts_note.set(ScriptsNote::Dismissed);
    leave_edit(&drawn, 0., cx);
    enter_edit(&drawn, cx);
    assert_eq!(drawn.scripts_note.get(), ScriptsNote::Dismissed);
}

#[test]
fn scripts_that_run_are_told_from_data_blocks() {
    for text in [
        "<script>draw()</script>",
        "<SCRIPT SRC=\"page.js\"></SCRIPT>",
        "<script type=\"module\" src=\"app.js\"></script>",
        "<script type='text/javascript'>draw()</script>",
        "<script defer src=page.js></script>",
        "<script type=\"\">draw()</script>",
        "<p>x</p><script",
    ] {
        assert!(runs_scripts(text), "{text}");
    }
    for text in [
        "<p>No scripts</p>",
        "<script type=\"application/ld+json\">{}</script>",
        "<script type=\"application/json\" data-type=\"module\">{}</script>",
        "<scripted-element></scripted-element>",
        "<noscript>Turn scripts on</noscript>",
    ] {
        assert!(!runs_scripts(text), "{text}");
    }
}

/// A hosted page's resource that could not be read now is counted and
/// offered again; loading the page again starts the count over.
#[gpui::test]
fn resources_a_hosted_page_could_not_read_are_reported_with_a_retry(cx: &mut TestAppContext) {
    use crate::platform::webview::{ResourceSource, Source, SourceError};
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
    });
    let text = "<!doctype html><body><script src=\"page.js\"></script></body>";
    let (_, cx) = cx.add_window_view(|_, _| EmptyPage);
    let surface = cx.update(|window, cx| {
        let resolved = resolve(&EditorDocument::with_source(
            "site/index.html",
            SourceKind::Cloud,
        ));
        surface(
            &SurfaceRequest {
                id: "html-unloaded",
                name: "site/index.html",
                input: SurfaceInput::Text(text),
                format: resolved.format,
                resolved_extension: Some(".html"),
                dark: false,
                scale: Scale::default(),
                workspace: None,
                file_mode: false,
                folder: None,
                web_source: Some(Source::with_size(
                    |_| None,
                    |_| Err(SourceError::Unavailable),
                )),
                assets: None,
                references: None,
                source_kind: SourceKind::Cloud,
                models: Default::default(),
            },
            window,
            cx,
        )
    });
    let read = |cx: &mut VisualTestContext, path: &str| {
        cx.update(|_, cx| {
            let frame = surface.interact.frame.read(cx);
            let source = frame.content().unwrap().source.clone().unwrap();
            source.read_checked(std::path::Path::new(path), 1024)
        })
    };
    assert_eq!(read(cx, "page.js"), Err(SourceError::Unavailable));
    assert_eq!(read(cx, "page.js"), Err(SourceError::Unavailable));
    assert_eq!(read(cx, "data.js"), Err(SourceError::Unavailable));
    cx.run_until_parked();
    assert_eq!(cx.update(|_, _| surface.interact.unloaded()), 2);
    assert!(
        cx.update(|_, _| surface.interact.unloaded_notice())
            .is_some()
    );

    cx.update(|_, cx| surface.interact.refresh(cx));
    assert_eq!(cx.update(|_, _| surface.interact.unloaded()), 0);
    assert!(
        cx.update(|_, _| surface.interact.unloaded_notice())
            .is_none()
    );
}

/// Closing an HTML document takes its pages with it. The page's edit
/// callback and the Edit session's callbacks hold parts of the surface;
/// neither may keep the pages or the source view alive once it is gone.
#[gpui::test]
fn a_dropped_surface_releases_its_pages_and_source_view(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
    });
    let text = "<!doctype html><html><head></head><body><h1>Draft</h1></body></html>";
    let (_, cx) = cx.add_window_view(|_, _| EmptyPage);
    let (source, page, edit_page) = cx.update(|window, cx| {
        let resolved = resolve(&EditorDocument::local("site/index.html"));
        let surface = surface(
            &SurfaceRequest {
                id: "html-drop",
                name: "site/index.html",
                input: SurfaceInput::Text(text),
                format: resolved.format,
                resolved_extension: Some(".html"),
                dark: false,
                scale: Scale::default(),
                workspace: None,
                file_mode: false,
                folder: None,
                web_source: None,
                assets: None,
                references: None,
                source_kind: SourceKind::Local,
                models: Default::default(),
            },
            window,
            cx,
        );
        surface.pane_segment(PaneSegmentId::Edit, window, cx);
        let edit_page = surface.visual.borrow().as_ref().unwrap().frame.downgrade();
        (
            surface.code_editor().unwrap().downgrade(),
            surface.interact.frame.downgrade(),
            edit_page,
        )
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(source.upgrade().is_none(), "the source view leaked");
    assert!(page.upgrade().is_none(), "the Interact page leaked");
    assert!(edit_page.upgrade().is_none(), "the Edit page leaked");
}

#[gpui::test]
fn html_file_mode_source_panel_and_standalone_mode_menus(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
    });
    let (_, cx) = cx.add_window_view(|_, _| EmptyPage);
    let open = |id: &str,
                name: &str,
                text: &str,
                file_mode: bool,
                source_kind: SourceKind,
                window: &mut Window,
                cx: &mut App| {
        let doc = EditorDocument::with_source(name, source_kind);
        let resolved = resolve(&doc);
        surface(
            &SurfaceRequest {
                id,
                name,
                input: SurfaceInput::Text(text),
                format: resolved.format,
                resolved_extension: Some(".html"),
                dark: false,
                scale: Scale::default(),
                workspace: None,
                file_mode,
                folder: None,
                web_source: None,
                assets: None,
                references: None,
                source_kind,
                models: Default::default(),
            },
            window,
            cx,
        )
    };

    // 1. File mode offers Edit and Source panel switches (no segmented mode menu),
    //    opens on the page, opens source beside page, and keeps source open while editing.
    cx.update(|window, cx| {
        let s = open(
            "html-file-mode",
            "page.html",
            "<h1>Page</h1>",
            true,
            SourceKind::Local,
            window,
            cx,
        );
        let pane = s.pane(cx);
        assert!(pane.segmented.is_none());
        assert_eq!(
            pane.toggles
                .iter()
                .map(|t| (t.id, t.checked))
                .collect::<Vec<_>>(),
            vec![
                (DOCUMENT_EDITING_TOGGLE_ID, false),
                (DOCUMENT_SOURCE_PANEL_TOGGLE_ID, false),
            ]
        );
        assert_eq!(s.mode.get(), Mode::Preview);
        assert!(!s.source_panel.get());

        s.pane_item(PaneItemId::DocumentSourcePanel, window, cx);
        assert!(s.source_panel.get());
        assert_eq!(s.text(cx).as_deref(), Some("<h1>Page</h1>"));

        s.pane_item(PaneItemId::DocumentEditing, window, cx);
        assert_eq!(s.mode.get(), Mode::Edit);
        assert!(
            s.source_panel.get(),
            "source stays open beside page while editing"
        );

        s.pane_item(PaneItemId::DocumentSourcePanel, window, cx);
        assert!(!s.source_panel.get());

        // Read-only HTML page omits Edit switch and offers only Source panel.
        s.read_only.set(true);
        let ro_pane = s.pane(cx);
        assert_eq!(
            ro_pane.toggles.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![DOCUMENT_SOURCE_PANEL_TOGGLE_ID]
        );
    });

    // 2. Standalone mode menus stay local to each pane, hide Edit when read-only,
    //    and empty pages transition to non-empty after editing source.
    cx.update(|window, cx| {
        let empty_src =
            "<!doctype html><html><head><title>Untitled</title></head><body>\n</body></html>";
        let editable = open(
            "html-pane-1",
            "one.html",
            empty_src,
            false,
            SourceKind::Local,
            window,
            cx,
        );
        let readonly = open(
            "html-pane-2",
            "two.html",
            "<p>Page</p>",
            false,
            SourceKind::Cloud,
            window,
            cx,
        );
        readonly.read_only.set(true);

        assert!(is_empty_page(empty_src));
        assert_eq!(
            editable
                .pane(cx)
                .segmented
                .unwrap()
                .options
                .iter()
                .map(|o| o.id)
                .collect::<Vec<_>>(),
            vec!["preview", "edit", "source"]
        );
        assert_eq!(
            readonly
                .pane(cx)
                .segmented
                .unwrap()
                .options
                .iter()
                .map(|o| o.id)
                .collect::<Vec<_>>(),
            vec!["preview", "source"]
        );

        editable.pane_segment(PaneSegmentId::Source, window, cx);
        assert_eq!(editable.text(cx).as_deref(), Some(empty_src));
        editable.replace_text("<h1>Now visible</h1>", window, cx);
        editable.pane_segment(PaneSegmentId::Preview, window, cx);
        assert_eq!(editable.text(cx).as_deref(), Some("<h1>Now visible</h1>"));
        assert!(!is_empty_page(&editable.text(cx).unwrap()));
        assert_eq!(editable.pane(cx).segmented.unwrap().value, "preview");
        assert_eq!(readonly.pane(cx).segmented.unwrap().value, "preview");
    });
}
