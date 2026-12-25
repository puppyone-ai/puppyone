use super::*;
use crate::features::ui_templates::creative::draft::{Draft, Swatches, saved};
use std::fs;

#[path = "creative/chat.rs"]
mod chat;

#[test]
fn opening_from_a_builtin_uses_shipped_rust_and_never_the_editable_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("styles/soda")).unwrap();
    fs::write(root.join("styles/soda/theme.rs"), "untrusted").unwrap();
    let a = Draft::open(root, "soda", false).unwrap();
    let b = Draft::open(root, "soda", false).unwrap();
    assert_eq!(a.id, b.id);
    let c = Draft::open(root, "soda", true).unwrap();
    assert_ne!(a.id, c.id);
    assert_eq!(
        fs::read_to_string(root.join("styles/soda/theme.rs")).unwrap(),
        "untrusted"
    );
    assert!(
        fs::read_to_string(a.folder().join("theme.rs"))
            .unwrap()
            .contains("pub fn theme")
    );
    assert!(a.folder().join("AGENTS.md").is_file());
    assert!(saved(root).is_empty());
}

#[test]
fn switching_modes_undo_and_discard_do_not_touch_a_saved_style_or_its_session() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut d = Draft::open(root, "default", false).unwrap();
    let source = d.folder().join("theme.rs");
    let initial = fs::read(&source).unwrap();
    d.paint(false, 2, Some(0x147ddaff)).unwrap();
    d.paint(true, 2, Some(0xabcdefff)).unwrap();
    assert_eq!(d.swatches().unwrap().0[1][2], Some(0xabcdefff));
    d.undo().unwrap();
    assert_eq!(d.swatches().unwrap().0[1][2], None);
    assert_eq!(d.swatches().unwrap().0[0][2], Some(0x147ddaff));
    assert_eq!(fs::read(&source).unwrap(), initial);
    d.remember("claude-code".into(), Some("session-a".into()))
        .unwrap();
    assert!(d.save("   ").is_err());
    let kept = d.save("  深夜东京  ").unwrap();
    assert_eq!(kept.name, "深夜东京");
    let mut again = Draft::open(root, &d.id, false).unwrap();
    assert_eq!(again.session.as_deref(), Some("session-a"));
    again
        .remember("codex".into(), Some("session-b".into()))
        .unwrap();
    again = Draft::open(root, &d.id, false).unwrap();
    assert_eq!(
        again.session_for("claude-code").as_deref(),
        Some("session-a")
    );
    assert_eq!(again.session_for("codex").as_deref(), Some("session-b"));
    assert_eq!(again.session_for("cursor"), None);
    again.paint(false, 2, None).unwrap();
    fs::write(&source, "// agent edit").unwrap();
    assert!(again.scan().unwrap());
    again.undo().unwrap();
    assert_eq!(fs::read(&source).unwrap(), initial);
    assert_eq!(again.swatches().unwrap().0[0][2], None);
    assert_eq!(saved(root)[0].colors.0[0][2], Some(0x147ddaff));
    again.reset().unwrap();
    assert_eq!(again.swatches().unwrap().0[0][2], Some(0x147ddaff));
    assert_eq!(again.folder(), d.folder());
}

#[test]
fn managed_rust_roundtrips_and_refuses_to_overwrite_unknown_code() {
    let tmp = tempfile::tempdir().unwrap();
    let mut d = Draft::open(tmp.path(), "default", false).unwrap();
    let mut values = Swatches::default();
    values.0[0][3] = Some(0x127722ff);
    assert_eq!(Swatches::parse(values.source().as_bytes()).unwrap(), values);
    let path = d.folder().join("canvas.rs");
    fs::write(&path, "// personal code").unwrap();
    assert!(d.paint(true, 2, None).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "// personal code");
    assert!(Draft::open(tmp.path(), "../escape", false).is_err());
}

#[cfg(unix)]
#[test]
fn creative_history_does_not_follow_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let mut d = Draft::open(tmp.path(), "default", false).unwrap();
    let outside = tmp.path().join("outside");
    fs::write(&outside, "original").unwrap();
    fs::remove_file(d.folder().join("canvas.rs")).unwrap();
    std::os::unix::fs::symlink(&outside, d.folder().join("canvas.rs")).unwrap();
    assert!(d.scan().is_err());
    assert!(d.save("a").is_err());
    assert_eq!(fs::read_to_string(outside).unwrap(), "original");
}

#[test]
fn palette_registration_preserves_the_built_in_and_does_not_run_authored_code() {
    let tmp = tempfile::tempdir().unwrap();
    let mut d = Draft::open(tmp.path(), "default", false).unwrap();
    d.paint(true, 4, Some(0x114455ff)).unwrap();
    fs::write(
        d.folder().join("native.rs"),
        "compile_error!(\"not for main\");",
    )
    .unwrap();
    let item = d.save("My blue").unwrap();
    let mut store = TemplateStore {
        catalog: super::super::native::catalog().unwrap(),
        ..Default::default()
    };
    let prior = store.catalog.bundles["default"].clone();
    store.keep_creative(item.clone());
    assert!(store.catalog.bundles["default"] == prior);
    let family = store.catalog.bundles[&d.id].family.as_ref().unwrap();
    assert_eq!(family.name, "My blue");
    let index = po_theme::STYLE_KEYS
        .iter()
        .position(|k| *k == "user.bubble")
        .unwrap();
    let c = family
        .theme(po_theme::Appearance::Dark)
        .unwrap()
        .style
        .iter()
        .find(|(k, _)| *k == index)
        .unwrap()
        .1;
    assert!((c.g - 68. / 255.).abs() < 0.001);
    assert!(item.native);
}

#[test]
fn board_sample_tracks_the_native_frame_and_skips_stale_or_malformed_reports() {
    let mut catalog = super::super::native::catalog().unwrap();
    let builtin = catalog.bundles.remove("default").unwrap();
    let mut sample = Sample::read(&builtin);
    assert_eq!(sample.radius, [12, 12]);
    sample.face[0] = "SF Pro Rounded".into();
    sample.colors.0[0][1] = Some(0x145af4ff);
    let bytes = sample.encode();
    assert_eq!(Sample::decode(&bytes), Some(sample.clone()));
    for i in 0..bytes.len() {
        assert!(Sample::decode(&bytes[..i]).is_none())
    }
    let mut trailing = bytes.clone();
    trailing.push(1);
    assert!(Sample::decode(&trailing).is_none());
    sample.face[0] = "\n".into();
    assert!(Sample::decode(&sample.encode()).is_none());
    let tmp = tempfile::tempdir().unwrap();
    let mut d = Draft::open(tmp.path(), "default", false).unwrap();
    let signature = d.signature();
    fs::write(d.folder().join("theme.rs"), "// changed").unwrap();
    fs::write(d.folder().join("STYLE_NAME.txt"), "星空\n").unwrap();
    d.scan().unwrap();
    assert_eq!(d.suggested(), Some("星空"));
    assert_ne!(d.signature(), signature);
    d.sample = Sample::decode(&bytes);
    d.paint(true, 2, Some(0x445566ff)).unwrap();
    let saved_style = d.save("星空").unwrap();
    assert_eq!(saved_style.colors.0[0][1], Some(0x145af4ff));
    assert_eq!(saved(tmp.path())[0].colors.0[1][2], Some(0x445566ff));
    let again = Draft::open(tmp.path(), &d.id, false).unwrap();
    assert_eq!(again.sample, d.sample);
    assert_eq!(again.signature(), d.signature());
}

fn editor_test(
    cx: &mut gpui::TestAppContext,
    root: &std::path::Path,
) -> (
    Entity<window::Creative>,
    Entity<PreferencesStore>,
    Entity<TemplateStore>,
    String,
) {
    use gpui::AppContext as _;
    // Opening any Creative window subscribes to installation discovery.
    // Even the scripted host delivers its results from a runtime thread.
    cx.executor().allow_parking();
    let (prefs, store) = cx.update(|cx| {
        gpui_kit::init(cx);
        let prefs = cx.new(|_| PreferencesStore::memory());
        let store = super::super::global(cx);
        store.update(cx, |store, _| {
            store.catalog = super::super::native::catalog().unwrap();
            store.register_themes();
        });
        (prefs, store)
    });
    let draft = Draft::open(root, "default", false).unwrap();
    let id = draft.id.clone();
    let (editor, window) = cx.add_window_view(|win, cx| {
        let mut view = window::Creative::new(prefs.clone(), win, cx);
        view.draft = Some(draft);
        view.project(cx);
        view
    });
    window.simulate_resize(gpui::size(gpui::px(460.), gpui::px(780.)));
    window.run_until_parked();
    assert!(window.debug_bounds("creative-window").is_some());
    window.update(|_, cx| {
        assert!(
            store.read(cx).creative.preview.is_none(),
            "opening a clean draft must preserve the chosen sub-theme"
        );
    });
    assert!(window.debug_bounds("creative-color-accent").is_none());
    for id in [
        "creative-style-default",
        "creative-style-board",
        "creative-style-paper",
        "creative-style-soda",
    ] {
        assert!(window.debug_bounds(id).is_some(), "{id}");
    }
    let first = window
        .debug_bounds("creative-style-default")
        .unwrap()
        .center();
    window.simulate_click(first, Default::default());
    window.run_until_parked();
    let pos = window
        .debug_bounds("creative-color-accent")
        .unwrap()
        .center();
    window.simulate_click(pos, Default::default());
    window.run_until_parked();
    let confirm = window.debug_bounds("creative-accept").unwrap().center();
    window.update(|_, cx| {
        editor
            .read(cx)
            .input
            .clone()
            .update(cx, |input, cx| input.set_text("#ef5193".to_owned(), cx))
    });
    window.run_until_parked();
    window.simulate_click(confirm, Default::default());
    window.run_until_parked();
    window.update(|_, cx| {
        assert_eq!(editor.read(cx).colors(cx)[3], 0xef5193ff);
        let overlay = store.read(cx).creative.preview.as_ref().unwrap();
        let palette = crate::theme::pack_theme(&overlay.family.id, editor.read(cx).dark);
        assert_eq!(u32::from(palette.accent), 0xef5193ff);
        assert_eq!(current(&prefs.read(cx).state), "default");
    });
    (editor, prefs, store, id)
}
#[gpui::test]
fn closing_an_editor_releases_the_overlay_and_preserves_the_draft(cx: &mut gpui::TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let (editor, prefs, store, id) = editor_test(cx, tmp.path());
    drop(editor);
    let other = cx.add_empty_window().update(|w, _| w.window_handle());
    cx.update(|cx| {
        use crate::app::{Command, windows::route_creative};
        let active = super::super::creative_window(cx);
        assert!(active.is_some());
        assert_ne!(active, Some(other));
        assert!(!route_creative(
            Command::CloseEditorOrWindow,
            Some(other),
            cx
        ));
        assert!(route_creative(Command::Undo, active, cx));
        assert!(route_creative(Command::CloseEditorOrWindow, active, cx));
    });
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(cx.windows(), vec![other]));
    cx.update(|cx| {
        assert!(store.read(cx).creative.preview.is_none());
        assert_eq!(current(&prefs.read(cx).state), "default");
    });
    let again = Draft::open(tmp.path(), "default", false).unwrap();
    assert_eq!(again.id, id);
    assert!(
        again
            .swatches()
            .unwrap()
            .0
            .iter()
            .any(|row| row[3] == Some(0xef5193ff))
    );
}

#[gpui::test]
fn done_wears_the_named_style_and_makes_it_available_in_the_menu(cx: &mut gpui::TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let (editor, prefs, store, id) = editor_test(cx, tmp.path());
    let handle = cx.update(|cx| cx.windows()[0]);
    let mut window = gpui::VisualTestContext::from_window(handle, cx);
    let pos = window.debug_bounds("creative-done").unwrap().center();
    window.simulate_click(pos, Default::default());
    window.run_until_parked();
    window.update(|_, cx| {
        editor
            .read(cx)
            .input
            .clone()
            .update(cx, |i, cx| i.set_text("Sakura", cx))
    });
    window.run_until_parked();
    let pos = window.debug_bounds("creative-accept").unwrap().center();
    window.simulate_click(pos, Default::default());
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(store.read(cx).creative.preview.is_none());
        let state = &prefs.read(cx).state;
        assert_eq!(current(state), id);
        assert!(menu(state, cx).contains(&(id.clone(), "Sakura".into(), true)));
    });
    assert_eq!(saved(tmp.path())[0].name, "Sakura");
}

#[cfg(feature = "dev-capture")]
#[gpui::test]
fn creative_chat_has_no_starter_overlay_before_or_after_typing(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let (chat, w) = cx.add_window_view(|win, cx| {
        let mut chat =
            crate::features::chat_session::UnifiedChatConversation::visual_fixture(false, win, cx);
        chat.present_creative(win, cx);
        chat
    });
    w.simulate_resize(gpui::size(gpui::px(460.), gpui::px(450.)));
    w.run_until_parked();
    assert!(w.debug_bounds("creative.tokyo").is_none());
    assert!(w.debug_bounds("agent-empty-state").is_none());
    let input = w.debug_bounds("agent-composer-input").unwrap().center();
    w.simulate_click(input, Default::default());
    w.simulate_input("Blue sidebar");
    w.run_until_parked();
    assert!(w.debug_bounds("creative.warm").is_none());
    w.update(|_, cx| {
        let snapshot = chat.read(cx).controller().snapshot();
        assert_eq!(snapshot.draft, "Blue sidebar");
        assert!(!snapshot.submitting && snapshot.is_empty_conversation());
    });
}

#[gpui::test]
fn native_edits_offer_one_opt_in_and_no_code_runs_on_cancel(cx: &mut gpui::TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let (editor, _, store, _) = editor_test(cx, tmp.path());
    let handle = cx.update(|cx| cx.windows()[0]);
    let mut w = gpui::VisualTestContext::from_window(handle, cx);
    let edit = |w: &mut gpui::VisualTestContext, text: &str| {
        w.update(|win, cx| {
            editor.update(cx, |s, cx| {
                let d = s.draft.as_mut().unwrap();
                fs::write(d.folder().join("components.rs"), text).unwrap();
                assert!(d.scan().unwrap());
                s.project(cx);
                s.offer_preview(win, cx);
            })
        });
        w.run_until_parked();
    };
    assert!(!cx.has_pending_prompt());
    edit(&mut w, "// first");
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(crate::localization::t("creative.cancel"));
    w.run_until_parked();
    edit(&mut w, "// second");
    assert!(!cx.has_pending_prompt());
    assert!(w.debug_bounds("creative-preview").is_some());
    cx.update(|cx| assert!(!store.read(cx).author_status().2));
}

#[gpui::test]
fn preview_belongs_to_one_editor_style_and_workspace(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let (editor, prefs, store, _) = editor_test(cx, temp.path());
    cx.update(|cx| {
        let mut p = prefs.read(cx).state.clone();
        p.workspace_view = crate::features::settings::WorkspaceView::Agent;
        let pick = super::super::selected_theme;
        let overlay = pick(&p, cx).unwrap();
        assert!(overlay.starts_with("style:preview-"));
        store.update(cx, |t, cx| t.clear_preview(prefs.entity_id(), cx));
        assert_eq!(pick(&p, cx).as_ref(), Some(&overlay));
        p.experimental.workbench_template = Some("soda".into());
        assert_eq!(pick(&p, cx).as_deref(), Some("style:soda"));
        p.experimental.workbench_template = None;
        p.workspace_view = crate::features::settings::WorkspaceView::Files;
        assert_eq!(pick(&p, cx), None);
        store.update(cx, |t, cx| t.clear_preview(editor.entity_id(), cx));
        assert!(store.read(cx).creative.preview.is_none());
    });
}

#[gpui::test]
fn saving_only_an_accent_preserves_the_entire_base_layout(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let store = super::super::global(cx);
        let mut prefs = Preferences::default();
        store.update(cx, |store, _| {
            store.catalog = super::super::native::catalog().unwrap();
            for base in ["default", "soda"] {
                let mut colors = Swatches::default();
                colors.0[0][3] = Some(0x00aa55ff);
                colors.0[1][3] = Some(0x55ff00ff);
                store.keep_creative(Saved {
                    id: format!("creative-{base}"),
                    base: base.into(),
                    name: "Green".into(),
                    colors,
                    native: false,
                    generation: "save-test".into(),
                });
            }
        });
        for base in ["default", "soda"] {
            for dark in [false, true] {
                prefs.experimental.workbench_template = Some(base.into());
                let original = super::super::selected_visuals(&prefs, dark, cx);
                prefs.experimental.workbench_template = Some(format!("creative-{base}"));
                assert_eq!(
                    super::super::selected_theme(&prefs, cx),
                    Some(format!("style:creative-{base}"))
                );
                assert_eq!(super::super::selected_visuals(&prefs, dark, cx), original);
            }
        }
    });
}

#[test]
fn publishing_a_native_generation_never_follows_later_draft_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let mut d = Draft::open(tmp.path(), "soda", true).unwrap();
    fs::write(d.folder().join("native.rs"), "// preview A").unwrap();
    d.scan().unwrap();
    let approved = d.signature();
    let item = d
        .publish("Aurora", |candidate, inputs| {
            assert!(candidate.native);
            assert_eq!(inputs, approved);
            Ok(())
        })
        .unwrap();
    let snapshot = tmp
        .path()
        .join("creative")
        .join(&d.id)
        .join(&item.generation);
    let staged = tmp.path().join("staged");
    assert_eq!(
        super::super::studio::workspace::fingerprint(&snapshot, Some(&staged)).unwrap(),
        approved
    );
    fs::write(d.folder().join("native.rs"), "compile_error!(\"B\");").unwrap();
    let denied = d.publish("Broken", |_, signature| {
        assert_ne!(signature, approved);
        Err("stale preview".into())
    });
    assert!(denied.is_err());
    assert_eq!(saved(tmp.path())[0].generation, item.generation);
    assert_eq!(saved(tmp.path())[0].name, "Aurora");
    assert_eq!(
        fs::read_to_string(staged.join("native.rs")).unwrap(),
        "// preview A"
    );
    d.reset().unwrap();
    assert_eq!(d.signature(), approved);
}

#[gpui::test]
fn unverified_native_save_preserves_the_editor_and_previous_choice(cx: &mut gpui::TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let (editor, prefs, store, _) = editor_test(cx, tmp.path());
    let handle = cx.update(|cx| cx.windows()[0]);
    let mut w = gpui::VisualTestContext::from_window(handle, cx);
    w.update(|win, cx| {
        editor.update(cx, |s, cx| {
            let d = s.draft.as_mut().unwrap();
            fs::write(d.folder().join("native.rs"), "// unverified").unwrap();
            d.scan().unwrap();
            s.show(window::Panel::Save, win, cx);
            s.accept(win, cx);
            assert!(s.error.is_some());
            assert!(s.draft.as_ref().unwrap().native());
        })
    });
    w.run_until_parked();
    w.update(|_, cx| {
        assert!(store.read(cx).creative.saved.is_empty());
        assert_eq!(current(&prefs.read(cx).state), "default");
        assert!(cx.windows().contains(&handle));
    });
    assert!(saved(tmp.path()).is_empty());
}

#[gpui::test]
fn selecting_a_builtin_cancels_a_pending_native_switch_and_preserves_sidebar_choice(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext as _;
    cx.update(|cx| {
        let prefs = cx.new(|_| PreferencesStore::memory());
        let store = super::super::global(cx);
        store.update(cx, |s, _| {
            s.catalog = super::super::native::catalog().unwrap();
            s.keep_creative(Saved {
                id: "creative-test".into(),
                generation: "save-test".into(),
                base: "default".into(),
                name: "Pending".into(),
                native: true,
                colors: Swatches::default(),
            });
        });
        wear("creative-test", &prefs, cx);
        assert_eq!(store.read(cx).switching_style(), Some("creative-test"));
        assert_eq!(current(&prefs.read(cx).state), "default");
        wear("paper", &prefs, cx);
        assert!(store.read(cx).switching_style().is_none());
        assert_eq!(current(&prefs.read(cx).state), "paper");
        wear("../not-a-style", &prefs, cx);
        assert_eq!(current(&prefs.read(cx).state), "paper");
        wear("default", &prefs, cx);
        assert!(
            prefs
                .read(cx)
                .state
                .experimental
                .left_sidebar_template
                .is_none()
        );
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(super::super::global(cx).read(cx).switching_style(), None);
    });
}
