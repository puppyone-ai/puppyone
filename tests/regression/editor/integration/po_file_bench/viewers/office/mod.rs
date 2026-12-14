#[path = "admission_tests.rs"]
mod admission_tests;
use super::*;
use core::prelude::v1::test;

fn view(cx: &mut TestAppContext) -> Entity<OfficeView> {
    cx.new(|_| OfficeView {
        name: "document.rtf".into(),
        extension: "rtf".into(),
        dark: false,
        window: 1,
        conversions: Conversions::default(),
        resource: None,
        frame: None,
        boot: serde_json::Value::Null,
        root: None,
        _served: None,
        _inbox: None,
        pending: None,
        load_epoch: 0,
        _loading: None,
    })
}
fn answer(url: &str) -> Served {
    Served {
        converted_url: Some(url.into()),
        ..Default::default()
    }
}
#[gpui::test]
fn preparing_a_conversion_keeps_the_ui_available_and_uses_the_latest_appearance(
    cx: &mut TestAppContext,
) {
    let view = view(cx);
    let (send, receive) = async_channel::bounded(1);
    view.update(cx, |v, cx| {
        v.start_load(cx, |_| async move { receive.recv().await.unwrap() })
    });
    cx.run_until_parked();
    view.update(cx, |v, cx| {
        assert!(v.pending.is_some() && v.frame.is_none());
        v.set_dark(true, cx);
        assert!(v.frame.is_none());
    });
    send.try_send(answer("new.docx")).unwrap();
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.pending.is_none() && v.frame.is_some());
        assert!(v.dark);
        assert_eq!(v.boot["convertedUrl"], "new.docx");
    });
}
#[gpui::test]
fn replacing_an_input_cancels_its_conversion_and_discards_an_already_queued_reply(
    cx: &mut TestAppContext,
) {
    let view = view(cx);
    let (old_send, old_receive) = async_channel::bounded(1);
    view.update(cx, |v, cx| {
        v.start_load(cx, |_| async move { old_receive.recv().await.unwrap() })
    });
    cx.run_until_parked();
    let old_cancel = view.read_with(cx, |v, _| v.pending.as_ref().unwrap().0.clone());
    let old_temporary = tempfile::tempdir().unwrap();
    let old_path = old_temporary.path().to_path_buf();
    old_send
        .try_send(Served {
            root: Some(old_path.clone()),
            temporary: Some(old_temporary),
            ..answer("stale.docx")
        })
        .unwrap();
    // The producer has finished. Only the cancelled receiving task owns
    // this queued result; the fixture must not retain a channel endpoint.
    drop(old_send);
    let (send, receive) = async_channel::bounded(1);
    view.update(cx, |v, cx| {
        v.start_load(cx, |_| async move { receive.recv().await.unwrap() })
    });
    assert!(old_cancel.load(Ordering::Acquire));
    cx.run_until_parked();
    view.read_with(cx, |v, _| assert!(v.pending.is_some() && v.boot.is_null()));
    assert!(
        !old_path.exists(),
        "discarded conversion retained its files"
    );
    send.try_send(answer("current.docx")).unwrap();
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(v.boot["convertedUrl"], "current.docx")
    });
}
#[gpui::test]
fn disposing_the_view_cancels_the_same_token_observed_by_its_worker(cx: &mut TestAppContext) {
    let view = view(cx);
    let (send, receive) = async_channel::bounded(1);
    let (tokens, token_receiver) = async_channel::bounded(1);
    view.update(cx, |v, cx| {
        v.start_load(cx, move |cancel| async move {
            tokens.send(cancel).await.unwrap();
            receive.recv().await.unwrap()
        })
    });
    cx.run_until_parked();
    let cancel = token_receiver.try_recv().unwrap();
    assert!(!cancel.load(Ordering::Acquire));
    let weak = view.downgrade();
    drop(view);
    // GPUI releases zero-reference entities at the end of an App update,
    // as the real window-close/rebind transaction does.
    cx.update(|_| {});
    cx.run_until_parked();
    assert!(weak.upgrade().is_none());
    assert!(cancel.load(Ordering::Acquire));
    assert!(send.try_send(answer("abandoned.docx")).is_err());
}
#[cfg(target_os = "macos")]
#[gpui::test]
fn real_rtf_conversion_loads_a_private_docx_and_releases_it_with_the_view(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let original = r"{\rtf1\ansi Native conversion}";
    std::fs::write(dir.path().join("document.rtf"), original).unwrap();
    let ws = crate::workspace::Workspace::open(dir.path()).unwrap();
    let resource = ws.resource(Path::new("document.rtf")).unwrap();
    let view = view(cx);
    let surface = OfficeSurface { view: view.clone() };
    cx.update(|cx| surface.rebind_resource(&resource, cx));
    drop(surface);
    view.read_with(cx, |v, _| assert!(v.pending.is_some() && v.frame.is_none()));
    cx.run_until_parked();
    let private = view.read_with(cx, |v, _| {
        assert!(v.pending.is_none(), "conversion has not settled");
        assert!(v.boot["conversionError"].is_null(), "{}", v.boot);
        assert!(v.boot["convertedUrl"].as_str().unwrap().contains(CONVERTED));
        let private = v.root.clone().unwrap();
        assert!(
            std::fs::read(private.join(CONVERTED))
                .unwrap()
                .starts_with(b"PK\x03\x04")
        );
        private
    });
    assert_eq!(
        std::fs::read_to_string(dir.path().join("document.rtf")).unwrap(),
        original
    );
    drop(view);
    // GPUI releases zero-reference entities at the end of an App update,
    // as the real window-close/rebind transaction does.
    cx.update(|_| {});
    cx.run_until_parked();
    assert!(!private.exists());
}
