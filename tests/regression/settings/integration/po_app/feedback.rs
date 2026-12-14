use super::*;
use core::prelude::v1::test;

fn open(cx: &mut TestAppContext) -> (Entity<Feedback>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::form_input::bind_keys(cx);
    });
    let mut entity = None;
    let (_, cx) = cx.add_window_view(|w, cx| {
        let view = cx.new(|cx| Feedback::new(w, cx));
        entity = Some(view.clone());
        gpui_kit::base::Root::new(view, w, cx)
    });
    (entity.unwrap(), cx)
}

#[gpui::test]
fn send_needs_a_message_and_an_email_and_a_failure_rearms_on_edit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    view.update(cx, |f, cx| assert!(!f.can_send(cx)));
    view.update(cx, |f, cx| {
        f.message.update(cx, |i, cx| i.set_text("  hi  ", cx));
    });
    view.update(cx, |f, cx| assert!(!f.can_send(cx)));
    view.update(cx, |f, cx| {
        f.email.update(cx, |i, cx| i.set_text("not an email", cx));
    });
    // Send is offered, but an invalid address fails without a request.
    view.update(cx, |f, cx| {
        assert!(f.can_send(cx));
        f.submit(cx);
        assert_eq!(f.submission, Submission::Error);
    });
    // Typing re-arms it.
    view.update_in(cx, |f, w, cx| {
        f.email.update(cx, |i, cx| {
            use gpui::EntityInputHandler as _;
            i.replace_text_in_range(None, "x", w, cx)
        });
    });
    cx.run_until_parked();
    view.update(cx, |f, _| assert_eq!(f.submission, Submission::Idle));
}

#[gpui::test]
fn screenshots_attach_replace_and_report_unsupported_files(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (view, cx) = open(cx);
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("shot.png");
    std::fs::write(
        &png,
        include_bytes!("../../../../../fixtures/feedback/screenshot.png"),
    )
    .unwrap();
    let text = dir.path().join("notes.txt");
    std::fs::write(&text, "not an image").unwrap();
    view.update(cx, |f, cx| f.attach_path(text, cx));
    view.update(cx, |f, _| assert_eq!(f.attachment, Attachment::Processing));
    cx.run_until_parked();
    view.update(cx, |f, cx| {
        assert_eq!(
            f.attachment,
            Attachment::Error(tr("shell.feedback.screenshotUnsupported").into())
        );
        assert!(!f.has_screenshot());
        f.attach_path(png, cx);
    });
    cx.run_until_parked();
    view.update(cx, |f, cx| {
        assert_eq!(f.attachment, Attachment::Idle);
        assert!(f.has_screenshot());
        f.remove_screenshot(cx);
        assert!(!f.has_screenshot());
    });
    // A paste that arrives after the dialog closed is ignored.
    view.update(cx, |f, cx| {
        f.attach_pasted(
            include_bytes!("../../../../../fixtures/feedback/screenshot.png").to_vec(),
            cx,
        );
        f.reset(cx);
    });
    cx.run_until_parked();
    view.update(cx, |f, _| {
        assert!(!f.has_screenshot());
        assert_eq!(f.attachment, Attachment::Idle);
    });
}

#[gpui::test]
fn a_pasted_image_becomes_the_screenshot_and_text_still_pastes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (view, cx) = open(cx);
    cx.update(|w, cx| {
        let message = view.read(cx).message.focus_handle(cx);
        message.focus(w, cx);
        w.draw(cx).clear(cx);
    });
    cx.write_to_clipboard(ClipboardItem::new_string("typed via paste".into()));
    cx.dispatch_action(gpui_kit::base::input::Paste);
    cx.run_until_parked();
    view.update(cx, |f, cx| {
        assert_eq!(f.message.read(cx).text(), "typed via paste");
        assert!(!f.has_screenshot());
    });
    let image = Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../../../../../fixtures/feedback/screenshot.png").to_vec(),
    );
    cx.write_to_clipboard(ClipboardItem {
        entries: vec![ClipboardEntry::Image(image)],
    });
    cx.dispatch_action(gpui_kit::base::input::Paste);
    cx.run_until_parked();
    view.update(cx, |f, cx| {
        assert!(f.has_screenshot());
        assert_eq!(f.message.read(cx).text(), "typed via paste");
    });
}
