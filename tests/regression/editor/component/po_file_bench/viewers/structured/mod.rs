use super::*;
use core::prelude::v1::test;

#[test]
fn the_page_carries_the_document_and_serves_the_agent_marks() {
    let boot = serde_json::json!({ "text": "{\"title\":\"</script>\"}" });
    let html = page(&boot, true);
    assert!(html.contains(r#"class="dark" data-initial-theme="dark""#));
    assert!(!html.contains("\"</script>"));
    assert!(
        brand_assets()
            .iter()
            .any(|(name, _)| *name == "public/assets/icons/agents/claude-code.svg")
    );
    assert_eq!(
        serde_json::from_str::<Inbound>(r#"{"type":"content","generation":3,"text":"x"}"#).unwrap(),
        Inbound::Content {
            generation: 3,
            text: "x".into()
        }
    );
}

#[gpui::test]
fn page_edits_become_the_document_text_and_read_only_refuses_them(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = StructuredView {
            kind: "puppyflow",
            name: "flows/release.puppyflow".into(),
            workspace: None,
            text: "{}".into(),
            enabled: true,
            dark: false,
            ready: true,
            generation: 1,
            history: false,
            pane: Vec::new(),
            revision: 0,
            _watch: None,
            frame: None,
            _inbox: None,
        };
        view.show(cx);
        view
    });
    let surface = StructuredSurface { view: view.clone() };
    let changed = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = changed.clone();
    let _subscription = cx.update(|_, cx| {
        surface.subscribe(
            std::rc::Rc::new(move |event, _| {
                if event == SurfaceEvent::Changed {
                    count.set(count.get() + 1);
                }
            }),
            cx,
        )
    });
    view.update(cx, |v, cx| {
        v.receive(
            Inbound::Content {
                generation: 1,
                text: "{\"title\":\"A\"}".into(),
            },
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(changed.get(), 1);
    assert_eq!(
        cx.update(|_, cx| surface.text(cx)).as_deref(),
        Some("{\"title\":\"A\"}")
    );
    cx.update(|window, cx| surface.apply(true, false, Scale::default(), window, cx));
    view.update(cx, |v, cx| {
        v.receive(
            Inbound::Content {
                generation: 1,
                text: "x".into(),
            },
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(changed.get(), 1);
    // A disk reload is the new mirror; the page is reset to it.
    cx.update(|window, cx| surface.replace_text("{}", window, cx));
    assert_eq!(cx.update(|_, cx| surface.text(cx)).as_deref(), Some("{}"));
}

/// A page edit still in flight when storage replaced the document was
/// made against the replaced text: it never becomes the document, and
/// the page's next edit after the reset does.
#[gpui::test]
fn an_edit_posted_before_a_reset_cannot_overwrite_the_new_text(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = StructuredView {
            kind: "puppyflow",
            name: "flows/release.puppyflow".into(),
            workspace: None,
            text: "{\"title\":\"alpha\"}".into(),
            enabled: true,
            dark: false,
            ready: false,
            generation: 1,
            history: false,
            pane: Vec::new(),
            revision: 0,
            _watch: None,
            frame: None,
            _inbox: None,
        };
        view.show(cx);
        view
    });
    let surface = StructuredSurface { view: view.clone() };
    let changed = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = changed.clone();
    let _subscription = cx.update(|_, cx| {
        surface.subscribe(
            std::rc::Rc::new(move |event, _| {
                if event == SurfaceEvent::Changed {
                    count.set(count.get() + 1);
                }
            }),
            cx,
        )
    });
    let deliver = |cx: &mut VisualTestContext, body: &str| {
        let message = serde_json::from_str::<Inbound>(body).unwrap();
        view.update(cx, |v, cx| v.receive(message, cx));
        cx.run_until_parked();
    };
    deliver(cx, r#"{"type":"ready","generation":1}"#);
    cx.update(|window, cx| surface.replace_text("{\"title\":\"agent\"}", window, cx));
    deliver(
        cx,
        r#"{"type":"content","generation":1,"text":"{\"title\":\"human\"}"}"#,
    );
    assert_eq!(
        cx.update(|_, cx| surface.text(cx)).as_deref(),
        Some("{\"title\":\"agent\"}")
    );
    assert_eq!(changed.get(), 0);
    deliver(
        cx,
        r#"{"type":"content","generation":2,"text":"{\"title\":\"human\"}"}"#,
    );
    assert_eq!(
        cx.update(|_, cx| surface.text(cx)).as_deref(),
        Some("{\"title\":\"human\"}")
    );
    assert_eq!(changed.get(), 1);
}

/// A page edit makes the page's model the only holder of the undo
/// history, so the page stays resident until a reset replaces both.
#[gpui::test]
fn an_edited_page_holds_its_history_until_a_reset(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = StructuredView {
            kind: "context-map",
            name: "maps/project.contextmap".into(),
            workspace: None,
            text: "{}".into(),
            enabled: true,
            dark: false,
            ready: false,
            generation: 1,
            history: false,
            pane: Vec::new(),
            revision: 0,
            _watch: None,
            frame: None,
            _inbox: None,
        };
        view.show(cx);
        view
    });
    let surface = StructuredSurface { view: view.clone() };
    let held = |cx: &mut VisualTestContext| {
        let frame = view.read_with(cx, |v, _| v.frame.clone().unwrap());
        (
            cx.update(|_, cx| surface.holds_page_history(cx)),
            frame.read_with(cx, |f, _| f.is_pinned()),
        )
    };
    view.update(cx, |v, cx| v.receive(Inbound::Ready { generation: 1 }, cx));
    assert_eq!(held(cx), (false, false));
    view.update(cx, |v, cx| {
        v.receive(
            Inbound::Content {
                generation: 1,
                text: "{\"version\":1}".into(),
            },
            cx,
        )
    });
    assert_eq!(held(cx), (true, true));
    cx.update(|window, cx| surface.replace_text("{}", window, cx));
    assert_eq!(held(cx), (false, false));
}

/// `VW-21` & `VW-41`: Toggling the theme on PuppyFlow / Context Map updates
/// `#po-theme` and `color-scheme` in-place without rebuilding `WebFrame`,
/// preserving the mounted page's undo history, document text and pane state.
#[gpui::test]
fn theme_toggle_updates_structured_view_in_place_without_rebuilding_frame(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = StructuredView {
            kind: "puppyflow",
            name: "flows/release.puppyflow".into(),
            workspace: None,
            text: "{\"steps\":[]}".into(),
            enabled: true,
            dark: false,
            ready: false,
            generation: 1,
            history: false,
            pane: Vec::new(),
            revision: 0,
            _watch: None,
            frame: None,
            _inbox: None,
        };
        view.show(cx);
        view
    });
    let surface = StructuredSurface { view: view.clone() };
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    cx.run_until_parked();

    let initial_frame_id = view.read_with(cx, |v, _| v.frame.as_ref().unwrap().entity_id());
    let items: Vec<PaneWire> =
        serde_json::from_str(r#"[{"kind":"toggle","id":"pf-grid","label":"Grid","checked":true}]"#)
            .unwrap();
    view.update(cx, |v, cx| {
        v.receive(Inbound::Ready { generation: 1 }, cx);
        v.receive(
            Inbound::Content {
                generation: 1,
                text: "{\"steps\":[{\"id\":\"s1\"}]}".into(),
            },
            cx,
        );
        v.receive(Inbound::Pane { items }, cx);
    });

    // Toggle light -> dark -> light: WebFrame entity and live host remain untouched!
    cx.update(|window, cx| surface.apply(false, true, Scale::default(), window, cx));
    cx.update(|window, cx| surface.apply(false, false, Scale::default(), window, cx));

    view.read_with(cx, |v, cx| {
        let frame = v.frame.as_ref().unwrap();
        assert_eq!(frame.entity_id(), initial_frame_id);
        assert!(frame.read(cx).is_resident());
        assert!(v.ready);
        assert_eq!(v.text, "{\"steps\":[{\"id\":\"s1\"}]}");
        assert_eq!(v.pane.len(), 1);
        let scripts = frame.read(cx).evaluated_scripts();
        assert!(
            scripts
                .iter()
                .any(|s| s.contains("getElementById('po-theme')") && s.contains("colorScheme")),
            "expected in-place theme script, got {scripts:?}"
        );
    });

    // Undo still dispatches to the live mounted page's StructuredDocumentModel!
    cx.update(|window, cx| surface.undo(false, window, cx));
    view.read_with(cx, |v, cx| {
        let scripts = v.frame.as_ref().unwrap().read(cx).evaluated_scripts();
        assert!(
            scripts
                .iter()
                .any(|s| s.contains(r#""type":"history""#) && s.contains(r#""undo""#)),
            "expected undo dispatched to preserved page, got {scripts:?}"
        );
    });
}
