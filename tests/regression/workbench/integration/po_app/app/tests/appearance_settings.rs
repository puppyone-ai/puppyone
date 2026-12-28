//! Settings → Appearance as the window shows it (`AppearanceSettingsView`):
//! hiding file icons hides only file glyphs and keeps their slot
//! (`file-icons.css`), folders keep their disclosure, the File icons choice
//! exists only once a second icon theme is registered, and the theme row
//! offers Rust styles, variants and local preview.
use super::*;
use crate::features::settings::{Page, PreferencesStore};
use core::prelude::v1::test;

/// Click the actual setting, scrolling the parent list when needed.
pub(super) fn click_appearance(cx: &mut VisualTestContext, id: &'static str) {
    // The centered settings dialog can be shorter than the window. Offscreen
    // controls still have layout bounds, but the dialog clips their hit targets.
    let viewport = cx.debug_bounds("settings-content-viewport").expect("settings content");
    for _ in 0..8 {
        let bounds = cx.update(|w, _| {
            gpui_kit::base::test_support::snapshots(w)
                .into_iter()
                .find(|s| s.path().contains(&ElementId::from(id)))
                .unwrap_or_else(|| panic!("missing {id}"))
                .bounds()
        });
        if viewport.contains(&bounds.center()) {
            cx.simulate_click(bounds.center(), Modifiers::none());
            cx.run_until_parked();
            draw(cx);
            return;
        }
        wheel_down(cx, viewport.center());
        cx.run_until_parked();
        draw(cx);
    }
    panic!("could not reach {id}")
}

fn isolate_preferences(shell: &Entity<Shell>, cx: &mut VisualTestContext, root: &std::path::Path) {
    shell.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            *p = PreferencesStore::isolated(root.join("preferences"), cx);
        });
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !shell.read_with(cx, |s, cx| s.prefs.store.read(cx).loaded) {
        assert!(
            std::time::Instant::now() < deadline,
            "preferences did not load"
        );
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn bounds(cx: &mut VisualTestContext, kind: &str, path: &std::path::Path) -> Bounds<Pixels> {
    let selector: &'static str = Box::leak(format!("{kind}:{}", path.display()).into_boxed_str());
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing selector `{selector}`"))
}

#[gpui::test]
fn hidden_file_icons_keep_the_slot_and_leave_folder_disclosures(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let root = tempfile::tempdir().unwrap();
    isolate_preferences(&view, cx, root.path());
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.workspace_view = crate::features::settings::WorkspaceView::Files,
                cx,
            )
        })
    });
    let session = session_of(&view, cx);
    let (file, folder) = session.read_with(cx, |e, _| {
        let rows = &e.tree().rows;
        let top = |folder: bool| {
            rows.iter()
                .find(|r| r.folder == folder && r.depth == 0)
                .unwrap()
                .path
                .clone()
        };
        (top(false), top(true))
    });
    draw(cx);
    let glyph = bounds(cx, "tree-row-glyph", &file);
    assert!(glyph.size.width > px(0.), "the file glyph is drawn");
    let shown = (
        bounds(cx, "tree-row-name", &file).origin.x,
        bounds(cx, "tree-row-name", &folder).origin.x,
    );

    view.update(cx, |s, cx| {
        s.prefs
            .store
            .update(cx, |p, cx| p.change(|p| p.show_file_icons = false, cx))
    });
    draw(cx);
    assert_eq!(
        bounds(cx, "tree-row-glyph", &file).size.width,
        px(0.),
        "the file glyph is hidden"
    );
    assert_eq!(
        (
            bounds(cx, "tree-row-name", &file).origin.x,
            bounds(cx, "tree-row-name", &folder).origin.x,
        ),
        shown,
        "file names keep their place and folders keep their disclosure"
    );
}

#[gpui::test]
fn experimental_follows_the_workspace_view_without_changing_saved_switches(
    cx: &mut TestAppContext,
) {
    use crate::features::settings::WorkspaceView;

    let (view, cx) = setup(cx);
    let root = tempfile::tempdir().unwrap();
    isolate_preferences(&view, cx, root.path());
    let store = view.read_with(cx, |s, _| s.prefs.store.clone());
    store.update(cx, |p, cx| {
        p.change(
            |p| {
                p.workspace_view = WorkspaceView::Files;
                p.experimental.cloud_workspace = false;
                p.experimental.markdown_block_drag = true;
            },
            cx,
        )
    });
    let saved = store.read_with(cx, |p, _| p.state.experimental.clone());
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Experimental, w, cx));
    draw(cx);
    assert!(cx.debug_bounds("settings-nav-Experimental").is_some());
    assert!(
        cx.debug_bounds("experimental-switch-markdownBlockDrag")
            .is_some()
    );

    store.update(cx, |p, cx| {
        p.change(|p| p.workspace_view = WorkspaceView::Agent, cx)
    });
    let assert_general = |cx: &mut VisualTestContext| {
        draw(cx);
        assert!(cx.debug_bounds("settings-nav-Experimental").is_none());
        assert!(
            cx.debug_bounds("experimental-switch-markdownBlockDrag")
                .is_none()
        );
        view.read_with(cx, |s, cx| {
            let settings = s.dialogs.read(cx).settings.read(cx);
            assert!(settings.page_shown(Page::General));
        });
    };
    assert_general(cx);
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Experimental, w, cx));
    assert_general(cx);
    store.update(cx, |p, cx| {
        p.change(|p| p.workspace_view = WorkspaceView::Files, cx)
    });
    draw(cx);
    assert!(cx.debug_bounds("settings-nav-Experimental").is_some());
    assert_eq!(
        store.read_with(cx, |p, _| p.state.experimental.clone()),
        saved
    );
}

/// Appearance opens on Workspace view (ADE default vs IDE) at the top, then
/// strictly scopes the rest of the page to the chosen view: ADE shows Style,
/// ADE sidebar and template preview (no IDE window); IDE shows Colors and IDE
/// window (no Style, ADE sidebar or template preview). File icons live on Files.
#[gpui::test]
fn the_appearance_page_offers_icon_and_theme_choices_like_the_product(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let root = tempfile::tempdir().unwrap();
    isolate_preferences(&view, cx, root.path());
    // Default view is ADE: Privacy lives on General, Text size lives on Appearance,
    // and legacy IDE Files & Git / Integrations pages are hidden from the nav.
    view.update_in(cx, |s, w, cx| s.open_settings(Page::General, w, cx));
    draw(cx);
    assert!(cx.debug_bounds("settings-nav-General").is_some());
    assert!(cx.debug_bounds("settings-nav-Appearance").is_some());
    assert!(cx.debug_bounds("settings-nav-Privacy").is_none());
    assert!(cx.debug_bounds("settings-nav-Typography").is_none());
    assert!(cx.debug_bounds("settings-nav-Integrations").is_none());
    assert!(cx.debug_bounds("settings-nav-Files").is_none());
    assert!(cx.debug_bounds("settings-nav-Git").is_none());
    cx.update(|w, _| {
        let snapshots = gpui_kit::base::test_support::snapshots(w);
        assert!(
            snapshots
                .iter()
                .any(|s| s.path().contains(&ElementId::from("product-analytics"))),
            "Privacy analytics switch lives on General"
        );
    });
    // IDE view keeps the Files page and its Show file icons control.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.workspace_view = crate::features::settings::WorkspaceView::Files,
                cx,
            )
        })
    });
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Files, w, cx));
    draw(cx);
    assert_eq!(crate::file_kind::themes().count(), 1);
    cx.update(|w, _| {
        let snapshots = gpui_kit::base::test_support::snapshots(w);
        let has = |id: &'static str| {
            snapshots
                .iter()
                .any(|s| s.path().contains(&ElementId::from(id)))
        };
        assert!(has("show-file-icons"), "Show file icons is always offered");
        assert!(!has("file-icons"), "one icon theme offers no choice");
    });
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.workspace_view = crate::features::settings::WorkspaceView::Agent,
                cx,
            )
        })
    });
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
    draw(cx);
    // Common controls lead, with one creative entry above the curated styles.
    assert_eq!(
        view.read_with(cx, |s, cx| s.prefs.store.read(cx).state.workspace_view),
        crate::features::settings::WorkspaceView::Agent
    );
    let creative = cx
        .debug_bounds("enter-creative-mode")
        .expect("Creative Mode");
    let official = cx.debug_bounds("style-official").expect("Default");
    let advanced = cx.debug_bounds("advanced-style-tools").expect("Advanced");
    assert!(creative.bottom() <= official.top() && official.bottom() <= advanced.top());
    assert!(
        cx.debug_bounds("experimental-left-sidebar-card-mark-minimap")
            .is_none()
    );
    assert!(
        cx.debug_bounds("experimental-switch-showHeader").is_none(),
        "IDE window controls must be hidden in ADE mode"
    );
    cx.update(|w, _| {
        let snapshots = gpui_kit::base::test_support::snapshots(w);
        let has = |id: &'static str| {
            snapshots
                .iter()
                .any(|s| s.path().contains(&ElementId::from(id)))
        };
        assert!(
            has("appearance-workspace") && !has("workspace-view-Agent"),
            "the workspace view is on Appearance"
        );
        assert!(has("text-scale"), "Text size lives on Appearance");
        assert!(!has("show-file-icons"), "file icons are on Files");
        assert!(has("style-official") && !has("style-new"));
        assert!(has("style-colors-default.neutral") && has("appearance-sidebar"));
        assert!(!has("experimental-left-sidebar-layout-computer-grid"));
        // IDE window settings stay hidden in ADE mode.
        for id in ["showHeader", "header-changes", "header-terminal"] {
            assert!(!has(id), "IDE setting `{id}` must be hidden in ADE mode");
        }
        // The old pickers are gone: no colour select, no template selects.
        for id in ["theme-pack", "sidebar-template", "workbench-template"] {
            assert!(!has(id), "{id}");
        }
        // A single creative entry and an explicit disclosure for developer tools.
        for id in ["enter-creative-mode", "advanced-style-tools"] {
            assert!(has(id), "{id}");
        }
        for id in [
            "template-studio-start",
            "template-studio-open",
            "template-studio-ai",
            "template-studio-copy",
            "template-studio-packages",
            "template-studio-apply",
            "template-studio-stop",
        ] {
            assert!(!has(id), "{id}");
        }
        let entry = snapshots
            .iter()
            .find(|s| s.path().contains(&ElementId::from("enter-creative-mode")))
            .unwrap();
        assert_eq!(entry.role(), Some(Role::Button));
        assert!(
            entry
                .label()
                .unwrap()
                .contains(crate::localization::t("creative.title"))
        );
    });
    // Each chooser is on the dialog stack, independent of the underlying Settings task.
    click_appearance(cx, "appearance-sidebar");
    for slug in [
        "computer-grid",
        "arc",
        "tree",
        "computer-rail",
        "machine-sections",
        "two-line",
    ] {
        let selector =
            Box::leak(format!("experimental-left-sidebar-layout-{slug}").into_boxed_str());
        assert!(cx.debug_bounds(selector).is_some(), "{slug}");
    }
    assert!(
        cx.debug_bounds("experimental-left-sidebar-card-mark-minimap")
            .is_some()
    );
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("experimental-left-sidebar-card-mark-minimap")
            .is_none()
    );
    assert!(cx.debug_bounds("enter-creative-mode").is_some());
    click_appearance(cx, "appearance-workspace");
    assert!(cx.debug_bounds("workspace-view-Files").is_some());
    assert!(cx.debug_bounds("workspace-view-Agent").is_some());
    click_appearance(cx, "workspace-view-Agent");

    // The shared Creative Mode entry stays when switching from ADE to IDE.
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.workspace_view = crate::features::settings::WorkspaceView::Files,
                cx,
            )
        })
    });
    draw(cx);
    assert!(
        cx.debug_bounds("experimental-switch-showHeader").is_some(),
        "IDE window controls must render in IDE mode"
    );
    assert!(
        cx.debug_bounds("experimental-left-sidebar-card-mark-minimap")
            .is_none(),
        "ADE sidebar controls must be hidden in IDE mode"
    );
    cx.update(|w, _| {
        let snapshots = gpui_kit::base::test_support::snapshots(w);
        let has = |id: &'static str| {
            snapshots
                .iter()
                .any(|s| s.path().contains(&ElementId::from(id)))
        };
        assert!(has("appearance-workspace") && !has("workspace-view-Agent"));
        assert!(has("enter-creative-mode"));
        assert!(
            has("style-colors-default.neutral"),
            "IDE View retains built-in Colors"
        );
        for id in ["showHeader", "header-changes", "header-terminal"] {
            assert!(has(id), "IDE setting `{id}` must show in IDE mode");
        }
        for id in [
            "style-official",
            "style-new",
            "style-toggle-all",
            "experimental-left-sidebar-layout-computer-grid",
            "template-studio-start",
        ] {
            assert!(!has(id), "ADE setting `{id}` must be hidden in IDE mode");
        }
    });
    // Bundled Official previews decode cleanly for both colour modes.
    assert!(crate::features::ui_templates::official_preview(true).is_some());
    assert!(crate::features::ui_templates::official_preview(false).is_some());
}

#[gpui::test]
fn creative_entry_uses_the_existing_new_style_action_once(cx: &mut TestAppContext) {
    use crate::features::sub_theme_catalog::{NewCreative, OpenCreative};
    let (view, cx) = setup(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1440.), px(960.)));
    view.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            p.change(
                |p| p.workspace_view = crate::features::settings::WorkspaceView::Agent,
                cx,
            )
        });
    });
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let record = calls.clone();
    let edits = std::rc::Rc::new(std::cell::Cell::new(0));
    let resume = edits.clone();
    cx.update(|_, cx| {
        cx.on_action(move |_: &NewCreative, _| record.set(record.get() + 1));
        cx.on_action(move |_: &OpenCreative, _| resume.set(resume.get() + 1));
    });
    view.update_in(cx, |s, w, cx| s.open_settings(Page::Appearance, w, cx));
    cx.run_until_parked();
    draw(cx);
    let picker = |s: &Shell, cx: &App| {
        s.dialogs
            .read(cx)
            .contains(crate::app::dialogs::DialogKey::AppearancePicker)
    };
    click_appearance(cx, "appearance-preview");
    assert!(view.read_with(cx, picker));
    command(&view, cx, Command::Escape);
    cx.run_until_parked();
    draw(cx);
    assert!(!view.read_with(cx, picker));
    click_appearance(cx, "enter-creative-mode");
    assert_eq!((calls.get(), edits.get()), (1, 0));
    assert!(!view.read_with(cx, picker));
    click_appearance(cx, "advanced-style-tools");
    // The settings sheet is shorter than the window. Bring the newly
    // expanded row into its scroll area before clicking it.
    let viewport = cx.update(|w, _| w.viewport_size());
    wheel_down(cx, point(viewport.width / 2., viewport.height / 2.));
    cx.run_until_parked();
    draw(cx);
    click_appearance(cx, "resume-creative-mode");
    assert_eq!((calls.get(), edits.get()), (1, 1));
}

/// `appearanceArchitecture`: the window resolves its Color Mode first and
/// only then reads the Sub Theme remembered for that mode.
#[gpui::test]
fn the_remembered_sub_theme_follows_the_effective_color_mode(cx: &mut TestAppContext) {
    use crate::features::settings::{SubThemeIds, ThemeMode};
    let (view, cx) = setup(cx);
    let root = tempfile::tempdir().unwrap();
    isolate_preferences(&view, cx, root.path());
    for (mode, expected) in [
        (ThemeMode::Light, "default.github"),
        (ThemeMode::Dark, "default.newspaper"),
        (ThemeMode::Light, "default.github"),
    ] {
        view.update(cx, |s, cx| {
            s.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.theme_mode = mode;
                        p.sub_theme_ids = SubThemeIds {
                            light: "default.github".into(),
                            dark: "default.newspaper".into(),
                        };
                    },
                    cx,
                )
            })
        });
        cx.run_until_parked();
        draw(cx);
        assert_eq!(crate::theme::pack_id(), expected, "{mode:?}");
    }
}

/// `updates the mounted App shell and editor appearance boundary from
/// preference actions`: changing the stored appearance (mode, type scale,
/// pointer cursors) applies to the open window without reopening it.
#[gpui::test]
fn appearance_preferences_apply_to_the_open_window(cx: &mut TestAppContext) {
    use crate::features::settings::ThemeMode;
    use crate::ui::appearance::ActiveAppearance as _;
    let (view, cx) = setup(cx);
    let root = tempfile::tempdir().unwrap();
    isolate_preferences(&view, cx, root.path());
    let store = view.read_with(cx, |s, _| s.prefs.store.clone());
    for (mode, scale, pointer, dark) in [
        (
            ThemeMode::Light,
            crate::typography::Scale::Large,
            true,
            false,
        ),
        (
            ThemeMode::Dark,
            crate::typography::Scale::Medium,
            false,
            true,
        ),
        // The test platform is light. Returning to System releases the dark override.
        (
            ThemeMode::System,
            crate::typography::Scale::Medium,
            false,
            false,
        ),
    ] {
        store.update(cx, |store, cx| {
            store.change(
                |p| {
                    p.theme_mode = mode;
                    p.text_scale = scale;
                    p.pointer_cursors = pointer;
                },
                cx,
            )
        });
        cx.run_until_parked();
        draw(cx);
        cx.update(|_, cx| {
            assert_eq!(cx.is_dark(), dark, "{mode:?}");
            assert_eq!(crate::theme::scale(), scale);
            assert_eq!(
                crate::theme::navigation_cursor() == gpui::CursorStyle::PointingHand,
                pointer
            );
        });
    }
}

#[gpui::test]
fn template_studio_switches_existing_views_when_the_window_appearance_changes(
    cx: &mut TestAppContext,
) {
    use crate::features::{settings::ThemeMode, ui_templates};
    use po_ui_templates::{
        bundle::{Adaptive, Bundle},
        surface::{Region, markdown, paragraph},
    };
    let (view, cx) = setup(cx);
    let root = tempfile::tempdir().unwrap();
    isolate_preferences(&view, cx, root.path());
    let source = root.path().join("ui-templates/ink");
    std::fs::create_dir_all(&source).unwrap();
    let snapshot = |paper| {
        let mut b = Bundle {
            schema_version: 2,
            id: "ink".into(),
            ..Default::default()
        };
        let mut md = markdown()
            .child(paragraph())
            .export(Region::FileMarkdown)
            .unwrap();
        md.root.paint.background = Some(paper);
        b.theme = Some(po_ui_templates::for_appearance(paper == 0x141027ff, || {
            po_ui_templates::theme::Snapshot::capture(|t| {
                let color = if po_ui_templates::is_dark() {
                    0x141027ff
                } else {
                    0xfffbf4ff
                };
                t.style.agent_sidebar = Some(gpui::rgba(color));
            })
            .unwrap()
        }));
        b.templates.insert(Region::FileMarkdown, md);
        b
    };
    let pair = Adaptive {
        schema_version: 3,
        id: "ink".into(),
        light: snapshot(0xfffbf4ff),
        dark: snapshot(0x141027ff),
    };
    std::fs::write(
        source.join("manifest.json"),
        serde_json::to_vec(&pair).unwrap(),
    )
    .unwrap();
    let templates = cx.update(|_, cx| {
        ui_templates::install_for_test(cx, source.parent().unwrap());
        ui_templates::global(cx)
    });
    let prefs = view.read_with(cx, |s, _| s.prefs.store.clone());
    for (mode, expected) in [
        (ThemeMode::Light, 0xfffbf4ff),
        (ThemeMode::Dark, 0x141027ff),
        (ThemeMode::Light, 0xfffbf4ff),
    ] {
        prefs.update(cx, |s, cx| {
            s.change(
                |p| {
                    p.workspace_view = crate::features::settings::WorkspaceView::Agent;
                    p.theme_mode = mode;
                    p.experimental.workbench_template = Some("ink".into());
                },
                cx,
            )
        });
        cx.run_until_parked();
        draw(cx);
        let paper = templates.read_with(cx, |t, _| {
            t.skin(Some("ink"))
                .root(Region::FileMarkdown)
                .paint
                .background
        });
        assert_eq!(paper, Some(expected));
        assert_eq!(crate::theme::pack_id(), "style:ink");
        let menu = crate::features::sub_theme_catalog::theme_menu(|key| key.to_owned().into());
        let gpui::MenuItem::Submenu(group) = &menu.items[0] else {
            panic!("missing theme submenu")
        };
        assert!(group.disabled);
        assert!(group.name.ends_with(" · ink"));
        assert!(matches!(group.items.as_slice(),
            [gpui::MenuItem::Action { name, checked: true, .. }] if name.as_ref() == "ink"
        ));
        let palette = cx.update(|_, cx| cx.palette());
        assert_eq!(palette.sidebar, gpui::rgba(expected));
    }
    prefs.update(cx, |s, cx| {
        s.change(
            |p| p.workspace_view = crate::features::settings::WorkspaceView::Files,
            cx,
        )
    });
    cx.run_until_parked();
    draw(cx);
    assert_eq!(crate::theme::pack_id(), crate::theme::DEFAULT_PACK);
}
