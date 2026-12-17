use super::*;
use core::prelude::v1::test;
use gpui::{TestAppContext, VisualTestContext};

/// The page with no connections read and nothing pending.
fn page(cx: &mut TestAppContext) -> (Entity<ModelConnections>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|window, cx| {
        ModelConnections::with_loader(window, cx, |_| std::sync::mpsc::sync_channel(1).1)
    });
    view.update(cx, |s, _| {
        s.busy = false;
        s.loaded = true;
    });
    (view, cx)
}

/// `modelConnectionsSettings.test.tsx`: "starts an API connection with
/// URL and write-only Key" and the local service defaults.
#[gpui::test]
fn a_new_connection_starts_from_its_category_and_service(cx: &mut TestAppContext) {
    let (view, cx) = page(cx);
    view.update(cx, |s, cx| {
        s.navigate(PageState::Add(SourceKind::Api, None), cx);
        assert_eq!(
            (s.form.driver, s.form.auth),
            (Driver::OpenaiCompatible, Auth::Bearer)
        );
        assert_eq!(s.endpoint.read(cx).text(), "");
        assert!(!s.form.advanced && !s.form.key_storage);
        s.navigate(PageState::Add(SourceKind::Local, None), cx);
        assert_eq!((s.form.driver, s.form.auth), (Driver::Ollama, Auth::None));
        assert_eq!(s.endpoint.read(cx).text(), "http://127.0.0.1:11434/v1");
        assert_eq!(s.context.read(cx).text(), "4096");
        s.key.update(cx, |i, cx| i.set_text("typed-key", cx));
        s.select_driver(Driver::Unsloth, cx);
        assert_eq!(s.form.auth, Auth::Bearer);
        assert_eq!(
            (s.name.read(cx).text(), s.endpoint.read(cx).text()),
            ("Unsloth", "http://127.0.0.1:8000/v1")
        );
        assert_eq!(s.key.read(cx).text(), "");
        s.form.advanced = true;
        s.form.key_storage = true;
    });
    cx.run_until_parked();
    let candidate = client::Candidate {
        driver: Driver::LmStudio,
        name: "LM Studio",
        endpoint: "http://127.0.0.1:1234/v1",
    };
    view.update(cx, |s, cx| {
        s.navigate(PageState::Add(SourceKind::Local, Some(candidate)), cx);
        assert_eq!((s.form.driver, s.form.auth), (Driver::LmStudio, Auth::None));
        assert_eq!(s.name.read(cx).text(), "LM Studio");
    });
}

/// "preserves the saved Key on edit": the key field starts empty, and a
/// new endpoint or authentication asks for the key again.
#[gpui::test]
fn an_edit_keeps_the_saved_key_until_its_endpoint_changes(cx: &mut TestAppContext) {
    let (view, cx) = page(cx);
    let id = uuid::Uuid::new_v4().to_string();
    view.update(cx, |s, cx| {
        s.items = vec![ModelConnection {
            id: id.clone(),
            name: "Work API".into(),
            endpoint: "https://example.test/v1".into(),
            auth: Auth::Bearer,
            credential_id: Some("stored".into()),
            generation: "g1".into(),
            manual_context_window: Some(8192),
            ..Default::default()
        }];
        s.navigate(PageState::Edit(id.clone()), cx);
        assert_eq!(s.key.read(cx).text(), "");
        assert_eq!(s.context.read(cx).text(), "8192");
        assert!(!s.key_required(cx));
        s.endpoint
            .update(cx, |i, cx| i.set_text("https://other.test/v1", cx));
        assert!(s.key_required(cx));
        s.endpoint
            .update(cx, |i, cx| i.set_text("https://example.test/v1", cx));
        s.form.auth = Auth::None;
        assert!(s.key_required(cx));
    });
    cx.run_until_parked();
}
