use super::*;

#[gpui::test]
fn ime_preedit_cannot_submit_even_if_a_session_update_redraws_the_editor(cx: &mut TestAppContext) {
    let (composer, log, cx) = setup(cx);
    let input = composer.read_with(cx, |c, _| c.input.clone());
    input.update_in(cx, |i, w, cx| {
        i.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, cx)
    });
    composer.update_in(cx, |c, w, cx| {
        c.set_input(
            ComposerInput {
                placeholder: "another frame".into(),
                ..Default::default()
            },
            w,
            cx,
        )
    });
    draw(cx);
    cx.simulate_keystrokes("secondary-enter");
    assert!(!log.borrow().iter().any(|e| e == "submit"));
    input.update_in(cx, |i, w, cx| {
        i.replace_text_in_range(None, "你好🌍", w, cx)
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(text(&composer, cx), "你好🌍");
    assert_eq!(log.borrow().iter().filter(|e| *e == "submit").count(), 1);
}

#[gpui::test]
fn a_disabled_prompt_cannot_trigger_file_paste_or_send_via_shortcuts(cx: &mut TestAppContext) {
    let (composer, log, cx) = setup(cx);
    composer.update_in(cx, |c, w, cx| {
        c.set_input(
            ComposerInput {
                draft: "next".into(),
                composer_disabled: true,
                accepts_files: true,
                ..Default::default()
            },
            w,
            cx,
        )
    });
    draw(cx);
    let img = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_image(&img)));
    cx.simulate_keystrokes("secondary-v enter secondary-enter");
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    assert_eq!(text(&composer, cx), "next");
}

#[gpui::test]
fn backspacing_a_unicode_mention_releases_it_exactly_once(cx: &mut TestAppContext) {
    let (composer, log, cx) = setup(cx);
    let reference = DraftReference {
        id: "doc".into(),
        kind: ReferenceKind::WorkspaceEntry,
        entry_type: Some(crate::agent::contract::dto::EntryType::File),
        relative_path: Some("目录/My 🐶.md".into()),
        display_name: "My 🐶.md".into(),
        status: ReferenceStatus::Ready,
        ..Default::default()
    };
    composer.update_in(cx, |c, w, cx| {
        c.set_input(
            ComposerInput {
                draft: "前🧭 ".into(),
                references: vec![reference],
                ..Default::default()
            },
            w,
            cx,
        )
    });
    draw(cx);
    let (prompt, mentions) = composer.read_with(cx, |v, cx| v.document(cx));
    assert_eq!(mentions.len(), 1);
    let span = &mentions[0];
    let units = prompt.encode_utf16().collect::<Vec<_>>();
    assert!(
        String::from_utf16(&units[span.start..span.end])
            .unwrap()
            .contains("🐶")
    );
    for _ in 0..3 {
        if composer.read_with(cx, |v, cx| v.document(cx).1.is_empty()) {
            break;
        }
        cx.simulate_keystrokes("backspace");
    }
    assert_eq!(
        log.borrow()
            .iter()
            .filter(|e| e.ends_with("removed [\"doc\"]"))
            .count(),
        1
    );
    assert!(text(&composer, cx).starts_with("前🧭"));
}

#[gpui::test]
fn replacing_a_selection_with_a_multiline_paste_supports_undo_and_redo(cx: &mut TestAppContext) {
    let (composer, log, cx) = setup(cx);
    cx.simulate_input("first");
    cx.simulate_keystrokes("secondary-a");
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("中文\nnext 🐶".into())));
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(text(&composer, cx), "中文\nnext 🐶");
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(text(&composer, cx), "first");
    cx.simulate_keystrokes("secondary-shift-z");
    assert_eq!(text(&composer, cx), "中文\nnext 🐶");
    assert!(!log.borrow().iter().any(|e| e == "paste" || e == "submit"));
}

#[gpui::test]
fn running_stop_button_is_inert_while_stopping_and_reactivates_on_failure(cx: &mut TestAppContext) {
    let (composer, log, cx) = setup(cx);
    for stopping in [true, false] {
        composer.update_in(cx, |c, w, cx| {
            c.set_input(
                ComposerInput {
                    draft: "keep".into(),
                    running: true,
                    stopping,
                    ..Default::default()
                },
                w,
                cx,
            )
        });
        draw(cx);
        let at = cx.debug_bounds("agent-composer-action").unwrap();
        cx.simulate_click(at.center(), Modifiers::none());
        assert_eq!(log.borrow().len(), usize::from(!stopping));
        assert_eq!(text(&composer, cx), "keep");
    }
    assert_eq!(*log.borrow(), ["stop"]);
}
