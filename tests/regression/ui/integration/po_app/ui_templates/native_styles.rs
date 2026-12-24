use super::*;
use po_ui_templates::ui::{Input, Scene, Session, SessionId, State};

#[test]
fn bundled_native_styles_reuse_the_host_without_a_worker() {
    let c = catalog().unwrap();
    let mut ids: Vec<_> = super::super::TemplateStore::bundled_ids().collect();
    ids.sort_unstable();
    let mut installed = c.bundles.keys().map(String::as_str).collect::<Vec<_>>();
    installed.sort_unstable();
    assert_eq!(installed, ids);
    let default = default_bundle().unwrap();
    assert_eq!(default.sidebar.len(), 5);
    assert_eq!(default.templates.len(), 32);
    for (id, b) in c.bundles {
        for dark in [false, true] {
            let skin = b.appearance(dark);
            assert!(skin.program.is_none(), "{id}");
            assert!(
                skin.regions.pane_header.is_some(),
                "{id}: missing Default caption"
            );
            assert_eq!(skin.dark, dark);
            if id == "default" {
                assert!(skin.resolve_pane_header().header_secondary);
            }
            assert_eq!(
                skin.layouts.keys().collect::<Vec<_>>(),
                default.templates.keys().collect::<Vec<_>>(),
                "{id}"
            );
            if let Some(native) = skin.native {
                for width in [450, 1280] {
                    for count in [0, 3, 160] {
                        let input = Input {
                            dark,
                            width,
                            active: (count > 0).then_some(SessionId(1)),
                            sessions: (1..=count)
                                .map(|i| Session::new(i, "Test", "Demo", State::Idle))
                                .collect(),
                            ..Default::default()
                        };
                        Scene::render(&input, native.views)
                            .validate(&input)
                            .unwrap_or_else(|e| panic!("{id} {width} {count}: {e}"));
                    }
                }
            }
        }
    }
}
#[test]
fn matinee_wraps_default_with_an_independent_window_panel() {
    use po_ui_templates::ui::{Action, Kind, View};
    fn actions(node: &View, out: &mut Vec<Action>) {
        out.extend(node.action);
        for child in &node.children {
            actions(child, out);
        }
    }
    let catalog = catalog().unwrap();
    for dark in [false, true] {
        let skin = catalog.bundles["matinee"].appearance(dark);
        assert!(skin.preview.is_some());
        assert_eq!(skin.panels.len(), 2);
        for (panel, url) in [
            ("hongguo", "https://hongguoduanju.com/"),
            ("douyin", "https://www.douyin.com/"),
        ] {
            let [leaf] = skin.panels[panel].root.children.as_slice() else {
                panic!("Matinee panel {panel} should contain exactly one website");
            };
            assert_eq!(leaf.webview_url().unwrap().as_str(), url);
        }
        for (width, local, states, expected) in [
            (330, 1, vec![State::Running], None),
            (680, 0, vec![State::Running, State::Unread], Some(2)),
            (
                1280,
                1,
                vec![State::Unread, State::Waiting, State::Waiting],
                Some(2),
            ),
        ] {
            let input = Input {
                dark,
                width,
                local,
                drawer: width > 1000,
                sessions: states
                    .into_iter()
                    .enumerate()
                    .map(|(i, state)| Session::new(i as u64 + 1, "Test", "Demo", state))
                    .collect(),
                ..Default::default()
            };
            let view = Scene::render(&input, skin.native.unwrap().views);
            view.validate(&input).unwrap();
            let base = Scene::render(&input, Default::default());
            assert_eq!(
                view.root.find(&Kind::Workbench),
                base.root.find(&Kind::Workbench)
            );
            assert_eq!(
                view.root.find(&Kind::Sidebar),
                base.root.find(&Kind::Sidebar)
            );
            assert_eq!(view.root.find(&Kind::Drawer), base.root.find(&Kind::Drawer));
            assert_eq!(view.chat, base.chat);
            assert_eq!(view.turn, base.turn);
            let mut actual = Vec::new();
            actions(&view.root, &mut actual);
            let mut wanted: Vec<_> = expected
                .into_iter()
                .map(|id| Action::OpenChat(SessionId(id)))
                .collect();
            wanted.extend([Action::WindowToggle(0), Action::WindowToggle(1)]);
            assert_eq!(actual, wanted);
            for (bits, site) in [
                (0, Some("douyin")),
                (1, Some("hongguo")),
                (2, None),
                (3, None),
            ] {
                let mut data = input.clone();
                data.window_local = bits;
                let scene = Scene::render(&data, skin.native.unwrap().views);
                scene
                    .validate_with_panels(&data, |id| skin.panels.contains_key(id))
                    .unwrap();
                for name in ["douyin", "hongguo"] {
                    assert_eq!(
                        scene.root.has(&Kind::Panel(name.into())),
                        site == Some(name)
                    );
                }
                assert!(scene.root.has(&Kind::Workbench));
            }
        }
    }
}

#[gpui::test]
fn native_page_mounts_are_single_owner_and_keep_unused_controls(cx: &mut gpui::TestAppContext) {
    use gpui::{div, prelude::*};
    use po_ui_templates::surface::{Region, Slot};
    use std::sync::Arc;
    let mut c = Catalog::default();
    let style = Style::new("pages", |_| Ok(()));
    install_with_regions(&mut c, &style, &Default::default(), |mut regions| {
        regions.git = Some(|ui| {
            assert_eq!(ui.region, Region::Git);
            let body = ui.take(Slot::ChangesViewport).unwrap();
            assert!(ui.take(Slot::ChangesViewport).is_none());
            let name = if ui.dark { "night-git" } else { "day-git" };
            div()
                .debug_selector(move || name.into())
                .child(body)
                .into_any_element()
        });
        regions
    })
    .unwrap();
    for dark in [false, true] {
        let skin = c.bundles["pages"].appearance(dark).clone();
        assert!(
            skin.native.is_none(),
            "a local override must not replace the root"
        );
        assert!(skin.custom(Region::Git).is_some());
        assert!(skin.custom(Region::Browser).is_none());
        assert!(skin.regions.pane_header.is_some());
        assert!(super::super::official().regions.git.is_none());
        struct Page(Arc<super::super::Skin>);
        impl gpui::Render for Page {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                _: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                self.0.page(
                    Region::Git,
                    [
                        (
                            Slot::GitToolbar,
                            div()
                                .debug_selector(|| "native-git-tools".into())
                                .h(gpui::px(22.))
                                .into_any_element(),
                        ),
                        (
                            Slot::ChangesViewport,
                            div()
                                .debug_selector(|| "native-git-list".into())
                                .h(gpui::px(44.))
                                .into_any_element(),
                        ),
                    ],
                )
            }
        }
        let (_, w) = cx.add_window_view(|_, _| Page(skin));
        w.update(|win, cx| win.draw(cx).clear(cx));
        let body = w.debug_bounds("native-git-list").unwrap();
        assert_eq!(body.size.height, gpui::px(44.));
        assert!(
            w.debug_bounds(if dark { "night-git" } else { "day-git" })
                .is_some()
        );
        assert!(w.debug_bounds("native-git-tools").unwrap().top() >= body.bottom());
    }
}

#[test]
fn one_rust_file_inherits_real_default_and_handles_zero_radius() {
    use gpui_kit::{Styled, px};
    use po_ui_templates::surface::*;
    let s = Style::new("mine", |b| {
        po_ui_templates::native::region(
            b,
            "chat",
            "user_message",
            user_message()
                .child(message_body().rounded(px(0.)))
                .child(message_actions()),
        )
    });
    let mut c = Catalog::default();
    install(&mut c, &s, &Default::default()).unwrap();
    let skin = &c.bundles["mine"].skin;
    assert_eq!(
        skin.layout(Region::Composer),
        super::super::official().layout(Region::Composer)
    );
    assert_ne!(
        skin.root(Region::UserMessage).find(Slot::Body),
        super::super::official()
            .root(Region::UserMessage)
            .find(Slot::Body)
    );
}

#[test]
fn local_reference_edits_never_publish_or_replace_official_styles() {
    use super::super::distribution::{prepare_sources, restore_source};
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    prepare_sources(root).unwrap();
    assert!(!root.join("ui-templates").exists());
    let source = root.join("styles/default/theme.rs");
    let official = fs::read(&source).unwrap();
    fs::write(&source, b"compile_error!(\"must never be run\")").unwrap();
    let package = root.join("ui-templates/default/manifest.json");
    fs::create_dir_all(package.parent().unwrap()).unwrap();
    fs::write(&package, "not a real package").unwrap();
    prepare_sources(root).unwrap();
    assert_ne!(fs::read(&source).unwrap(), official);
    assert!(restore_source(root, "../default").is_err());
    restore_source(root, "default").unwrap();
    assert_eq!(fs::read(source).unwrap(), official);
    assert_eq!(fs::read_to_string(package).unwrap(), "not a real package");
    let backup = fs::read_dir(root.join("backups"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(
        fs::read_to_string(backup.join("styles/theme.rs"))
            .unwrap()
            .contains("compile_error!")
    );
}

#[test]
fn native_appearance_rejects_missing_artwork_without_altering_previous_layout() {
    let mut c = catalog().unwrap();
    let before = c.clone();
    let mut bad = definitions()
        .into_iter()
        .find(|s| !s.files.is_empty())
        .unwrap();
    bad.files.clear();
    assert!(install(&mut c, &bad, &Default::default()).is_err());
    assert!(c == before);
}

#[test]
fn a_renamed_default_grid_keeps_titlebar_placement_unless_explicitly_overridden() {
    let mut store = super::super::TemplateStore {
        catalog: catalog().unwrap(),
        ..Default::default()
    };
    let mut copy = preset_default::style();
    copy.id = "personal-grid";
    install_with_regions(
        &mut store.catalog,
        &copy,
        &Default::default(),
        preset_default::regions,
    )
    .unwrap();
    for dark in [false, true] {
        store.dark = dark;
        let mut prefs = super::super::Preferences::default();
        let builtin = store.resolve(&prefs);
        prefs.experimental.workbench_template = Some(copy.id.into());
        assert!(!std::sync::Arc::ptr_eq(&builtin, &store.resolve(&prefs)));
        assert!(store.uses_default_grid(&prefs));
        prefs.experimental.left_sidebar_template = Some((copy.id.into(), "computer_grid".into()));
        assert!(!store.uses_default_grid(&prefs));
    }
}

#[test]
fn shipped_grid_keeps_web_group_spacing_and_title_mark_in_both_modes() {
    let catalog = catalog().unwrap();
    for dark in [false, true] {
        let skin = catalog.bundles["default"].appearance(dark);
        assert_eq!(skin.resolve_path_heading().margin_top, 0.);
        assert_eq!(skin.resolve_path_heading().height, 32.);
        assert_eq!(skin.resolve_pane_header().header_mark, 14.);
    }
}

#[test]
fn sparse_and_shipped_styles_have_one_default_for_cards_launcher_and_grid() {
    use po_ui_templates::surface::Region;
    let store = super::super::TemplateStore {
        catalog: catalog().unwrap(),
        ..Default::default()
    };
    let mut prefs = super::super::Preferences::default();
    let default = super::super::official();
    for style in definitions() {
        prefs.experimental.workbench_template = Some(style.id.into());
        for dark in [true, false] {
            let data = style.appearance(dark).unwrap();
            let skin = store.catalog.bundles[style.id].appearance(dark);
            for region in [Region::Launcher, Region::ComputerTile, Region::ChatCard] {
                if !data.templates.contains_key(&region) {
                    assert_eq!(
                        skin.layout(region),
                        default.layout(region),
                        "{} {region:?}",
                        style.id
                    );
                }
            }
            if data.sidebar.is_empty() {
                assert_eq!(
                    store.resolve(&prefs),
                    *super::super::builtin("computer_grid").unwrap(),
                    "{}",
                    style.id
                );
            }
        }
    }
}

#[gpui::test]
fn reading_type_survives_a_renamed_copy_and_keeps_compact_controls(cx: &mut gpui::TestAppContext) {
    use crate::features::{settings::WorkspaceView, ui_templates};
    use crate::{theme, typography::Scale, ui::appearance::Appearance};
    cx.update(|cx| {
        let store = ui_templates::global(cx);
        store.update(cx, |s, _| {
            s.catalog = catalog().unwrap();
            let mut copy = preset_default::style();
            copy.id = "my-copy";
            install_with_regions(
                &mut s.catalog,
                &copy,
                &Default::default(),
                preset_default::regions,
            )
            .unwrap();
            install(
                &mut s.catalog,
                &Style::new("sparse", |_| Ok(())),
                &Default::default(),
            )
            .unwrap();
        });
        let mut prefs = ui_templates::Preferences::default();
        for dark in [false, true] {
            for id in [
                None,
                Some("default"),
                Some("official"),
                Some("matinee"),
                Some("my-copy"),
                Some("sparse"),
            ] {
                prefs.experimental.workbench_template = id.map(str::to_owned);
                let v = ui_templates::selected_visuals(&prefs, dark, cx);
                for (scale, body, compact) in [
                    (Scale::Small, 13., 12.),
                    (Scale::Medium, 14., 13.),
                    (Scale::Large, 16., 15.),
                ] {
                    Appearance::new(dark, theme::DEFAULT_PACK, scale, false)
                        .with_visuals(v.clone())
                        .with_agent_stage(true)
                        .apply(None, cx);
                    assert_eq!(theme::conversation_size(), body);
                    assert_eq!(theme::conversation_weight(), gpui::FontWeight(430.));
                    assert_eq!(theme::reply_weight(), gpui::FontWeight::MEDIUM);
                    assert_eq!(theme::visuals::conversation().unwrap().unread, compact);
                    assert_eq!(theme::ty().left.content, compact, "composer and table");
                    let components = theme::visuals::components();
                    assert_eq!(components.pane_header.height, 48.);
                    assert_eq!(
                        components.pane_header.height,
                        theme::visuals::drawer().controls.header
                    );
                    assert_eq!(
                        components.drawer.divider,
                        po_theme::visuals::DrawerDivider::Inset(14.)
                    );
                    assert_eq!(theme::visuals::drawer().files.toolbar, 44.);
                    assert!(!components.drawer.header_secondary);
                    let drawer = components
                        .drawer
                        .reading
                        .expect("Default drawer reading")
                        .at(scale.index());
                    assert_eq!(drawer.title, body);
                    assert_eq!(drawer.title_weight, 600.);
                    assert_eq!(drawer.tile_name, body);
                    assert_eq!(drawer.list_name, body);
                    assert_eq!(drawer.body, body);
                    if scale == Scale::Medium {
                        assert_eq!(drawer.body_line_height, 24.);
                        assert_eq!(drawer.headings, [20., 17., 15., 14., 14., 14.]);
                        assert_eq!((drawer.edge, drawer.top), (20., 18.));
                        assert_eq!(
                            (drawer.code, drawer.code_line_height, drawer.code_indent),
                            (13., 21., 42.)
                        );
                        assert_eq!(
                            (
                                drawer.table,
                                drawer.table_row,
                                drawer.table_cell_x,
                                drawer.table_header_weight,
                            ),
                            (13., 32., 9., 600.)
                        );
                        assert_eq!((drawer.meta, drawer.control), (12., 13.));
                    }
                }
            }
            for id in definitions().iter().map(|s| s.id) {
                if !matches!(id, "default" | "matinee") {
                    prefs.experimental.workbench_template = Some(id.to_owned());
                    let v = ui_templates::selected_visuals(&prefs, dark, cx);
                    assert!(v.conversation.is_none(), "{id}");
                    Appearance::new(dark, theme::DEFAULT_PACK, Scale::Medium, false)
                        .with_visuals(v)
                        .with_agent_stage(true)
                        .apply(None, cx);
                    assert_eq!(theme::conversation_size(), theme::ty().left.content, "{id}");
                    assert_eq!(theme::conversation_weight(), gpui::FontWeight::NORMAL);
                    assert_eq!(theme::reply_weight(), gpui::FontWeight::NORMAL);
                }
            }
        }
        prefs.experimental.workbench_template = None;
        prefs.workspace_view = WorkspaceView::Files;
        let files = ui_templates::selected_visuals(&prefs, false, cx);
        Appearance::default().with_visuals(files).apply(None, cx);
        assert!(theme::visuals::conversation().is_none());
        Appearance::default().apply(None, cx);
    });
}

#[test]
fn visual_only_styles_validate_each_mode_and_publish_atomically() {
    use po_ui_templates::visuals::Visuals;
    let mut catalog = catalog().unwrap();
    let mut custom = Style::new("custom", |_| Ok(()));
    custom.visuals = Some(|dark| {
        let mut v = Visuals::for_mode(dark);
        v.chat.bubble_fraction = if dark { 0.55 } else { 0.73 };
        v.tools.card_radius = 0.;
        v.files.date_width = 124.;
        v
    });
    install(&mut catalog, &custom, &Default::default()).unwrap();
    for dark in [false, true] {
        let custom = &catalog.bundles["custom"];
        assert!(custom.themed);
        let v = &custom.appearance(dark).visuals;
        assert_eq!(v.chat.bubble_fraction, if dark { 0.55 } else { 0.73 });
        assert_eq!(v.tools.card_radius, 0.);
        assert_eq!(v.files.date_width, 124.);
        let default = &catalog.bundles["default"].appearance(dark).visuals;
        assert_eq!(default.as_ref(), &Visuals::for_mode(dark));
        assert_eq!(v.sidebar, default.sidebar);
        assert_eq!(v.screen, default.screen);
        assert_ne!(v.chat.bubble_fraction, default.chat.bubble_fraction);
    }
    let before = catalog.clone();
    custom.visuals = Some(|dark| {
        let mut v = Visuals::for_mode(dark);
        if dark {
            v.spacing.inline = f32::NAN;
        }
        v
    });
    assert!(
        install(&mut catalog, &custom, &Default::default())
            .unwrap_err()
            .contains("Spacing.inline")
    );
    assert!(catalog == before);
    let mut v = Visuals::for_mode(false);
    v.files.row_height = 0.;
    assert!(v.validate().is_err());
    v = Visuals::for_mode(false);
    v.chat.bubble_fraction = 2.;
    assert!(v.validate().is_err());
}

#[test]
fn reject_bad_sidebar_and_attachment_values_before_replacing_either_mode() {
    use po_ui_templates::visuals::Visuals;
    let mut catalog = catalog().unwrap();
    let mut custom = Style::new("card", |_| Ok(()));
    custom.visuals = Some(|dark| {
        let mut v = Visuals::for_mode(dark);
        v.attachments.card = if dark { 48. } else { 52. };
        v.indicators.sidebar_machine = 0x123456ff;
        v
    });
    install(&mut catalog, &custom, &Default::default()).unwrap();
    for dark in [false, true] {
        let v = &catalog.bundles["card"].appearance(dark).visuals;
        assert_eq!(v.attachments.card, if dark { 48. } else { 52. });
        assert_eq!(v.indicators.sidebar_machine, 0x123456ff);
    }
    let before = catalog.clone();
    custom.visuals = Some(|dark| {
        let mut v = Visuals::for_mode(dark);
        if dark {
            v.attachments.image_stroke = f32::NAN;
        }
        v
    });
    let error = install(&mut catalog, &custom, &Default::default()).unwrap_err();
    assert!(error.contains("Attachments.image_stroke"), "{error}");
    assert!(catalog == before);

    let mut v = Visuals::for_mode(false);
    v.tints.location_muted = 1.1;
    assert!(v.validate().unwrap_err().contains("Tints.location_muted"));
    let mut v = Visuals::for_mode(true);
    v.attachments.remove_icon = v.attachments.remove_button + 1.;
    assert!(v.validate().is_err());
    let mut v = Visuals::for_mode(true);
    v.sidebar.attention_dot = v.sidebar.attention_outer + 1.;
    assert!(v.validate().is_err());
    let mut v = Visuals::for_mode(false);
    v.marks.windows_rgb = 0xff00ff00;
    assert!(v.validate().is_err());
}

#[test]
fn sidebar_tile_frame_and_chat_card_states_use_the_final_skin() {
    use gpui_kit::{Styled, px, rgb};
    use po_ui_templates::{surface::*, visuals::Visuals};
    let mut skin = (*super::super::official()).clone();
    let mut v = Visuals::for_mode(false);
    v.sidebar.tile_size = 40.;
    skin.visuals = v.into();
    let grid = skin.resolve_computer_tile();
    assert_eq!(grid.edge, 40.);
    assert_eq!(grid.left + grid.edge / 2., 30.);
    let replacement = computer_tile()
        .w(px(28.))
        .h(px(28.))
        .child(computer_icon().w(px(16.)).h(px(16.)))
        .export(Region::ComputerTile)
        .unwrap();
    skin.set_layout(Region::ComputerTile, replacement).unwrap();
    let small = skin.resolve_computer_tile();
    assert_eq!((small.edge, small.mark), (28., 16.));
    assert_eq!(small.left + small.edge / 2., grid.left + grid.edge / 2.);
    let t = crate::theme::pack_theme(crate::theme::DEFAULT_PACK, false);
    for combined in [true, false] {
        let card = chat_card()
            .selected_text_color(rgb(0x2244ee))
            .selected_bg(rgb(0x139abc))
            .hover_bg(rgb(0x987654));
        let card = if combined {
            card.child(card_body())
        } else {
            card.child(agent_icon())
                .child(chat_title())
                .child(running_indicator())
                .child(unread_indicator())
        };
        skin.set_layout(Region::ChatCard, card.export(Region::ChatCard).unwrap())
            .unwrap();
        for (draft, unread) in [(false, false), (true, false), (false, true)] {
            let colors = skin.resolve_chat_card(&t, true, draft, unread);
            assert_eq!(colors.title, gpui::rgb(0x2244ee));
            assert_eq!(colors.selected_title, Some(colors.title));
            assert_eq!(colors.selected_bg, Some(gpui::rgb(0x139abc)));
            assert_eq!(colors.hover, Some(gpui::rgb(0x987654)));
        }
        let idle = skin.resolve_chat_card(&t, false, false, true);
        assert_eq!(idle.title, t.text);
        assert!(idle.selected_title.is_none() && idle.selected_bg.is_none());
    }
}

#[test]
fn sparse_components_keep_the_visuals_source_contract_and_validate_both_modes() {
    use po_ui_templates::visuals::*;
    let mut c = catalog().unwrap();
    let mut style = Style::new("parts", |_| Ok(()));
    style.visuals = Some(|dark| {
        let mut v = Visuals::for_mode(dark);
        v.spacing.group = 19.;
        v
    });
    style.components = Some(|v, dark| {
        let mut parts = Components::for_mode(v, dark);
        parts.sidebar_divider = 7.;
        parts.header_height = if dark { 48. } else { 54. };
        parts
    });
    install(&mut c, &style, &Default::default()).unwrap();
    for mode in [false, true] {
        let skin = c.bundles["parts"].appearance(mode);
        assert_eq!(skin.visuals.components.sidebar.divider, 7.);
        assert_eq!(skin.visuals.components.composer.attachment_padding, 19.);
        assert_eq!(
            skin.resolve_pane_header().header_height,
            if mode { 48. } else { 54. }
        );
    }
    let previous = c.clone();
    style.components = Some(|v, dark| {
        let mut p = Components::for_mode(v, dark);
        if dark {
            p.header_height = f32::NAN;
        }
        p
    });
    assert!(install(&mut c, &style, &Default::default()).is_err());
    assert!(previous == c);
}

#[test]
fn grouped_component_overrides_are_local_and_reject_bad_geometry_before_install() {
    use po_ui_templates::visuals::*;
    let mut catalog = catalog().unwrap();
    let mut style =
        po_ui_templates::native::GroupedStyle::with_component_type("grouped", |_| Ok(()));
    style.components = Some(|v, dark| {
        let mut c = ComponentStyles::for_mode(v, dark);
        c.path_heading.height = if dark { 24. } else { 96. };
        c.path_heading.margin_top = if dark { 0. } else { 96. };
        c.computer_tile.size = 40.;
        c.sidebar.width = Some(300.);
        c
    });
    install(&mut catalog, &style, &Default::default()).unwrap();
    for dark in [false, true] {
        let skin = catalog.bundles["grouped"].appearance(dark);
        let base = ComponentStyles::for_mode(&skin.visuals, dark);
        assert_eq!(
            skin.resolve_path_heading().total_height(),
            if dark { 24. } else { 192. }
        );
        assert_eq!(skin.visuals.components.composer, base.composer);
        assert_eq!(skin.resolve_computer_tile().edge, 40.);
        assert_eq!(skin.visuals.components.sidebar.width, Some(300.));
    }
    let prior = catalog.clone();
    style.components = Some(|v, dark| {
        let mut c = ComponentStyles::for_mode(v, dark);
        if !dark {
            c.path_heading.margin_top = f32::INFINITY;
        }
        c
    });
    let error = install(&mut catalog, &style, &Default::default()).unwrap_err();
    assert!(error.contains("path_heading"), "{error}");
    assert!(catalog == prior);
}

#[test]
fn old_component_literals_keep_all_mapped_roles_and_inherit_new_ones() {
    use po_ui_templates::visuals::*;
    for dark in [false, true] {
        let mut v = Visuals::for_mode(dark);
        v.spacing.normal = 16.;
        v.sidebar.tile_size = 40.;
        let legacy = Components {
            header_height: 45.,
            header_leading: 1.,
            header_trailing: 2.,
            header_mark: 18.,
            header_title_gap: 3.,
            location: Location::DrawerButton,
            header_secondary: true,
            compact_account: false,
            machine_details: false,
            tile_badges: true,
            sidebar_width: Some(320.),
            tile_center: 41.,
            sidebar_divider: 4.,
            sidebar_customization: 5.,
            attachment_padding: 6.,
            launcher_inset: 7.,
            new_machine_gap: 8.,
            dialog_padding: 9.,
            prompt_padding: 10.,
            history_padding: 11.,
            model_menu_gap: 12.,
            code_padding: 13.,
        };
        let grouped = legacy.into_styles(&v, dark);
        grouped.validate().unwrap();
        assert_eq!(Components::from(grouped), legacy);
        assert_eq!(
            grouped.path_heading,
            ComponentStyles::for_mode(&v, dark).path_heading
        );
        assert_eq!(grouped.computer_tile.size, 40.);
        assert!(grouped.computer_tile.badges);
        assert_eq!(grouped.composer.attachment_padding, 6.);
        assert_eq!(grouped.sidebar.width, Some(320.));
        assert_eq!(
            grouped.drawer.divider,
            DrawerDivider::Inset(v.spacing.group)
        );
        assert_eq!(grouped.drawer.reading, Some(DrawerReading::balanced()));
    }
}

#[test]
fn drawer_component_contract_overrides_validate_and_project_into_skin() {
    use po_ui_templates::visuals::*;
    let mut catalog = catalog().unwrap();
    let mut style =
        po_ui_templates::native::GroupedStyle::with_component_type("drawer-custom", |_| Ok(()));
    style.components = Some(|v, dark| {
        let mut c = ComponentStyles::for_mode(v, dark);
        c.drawer.divider = if dark {
            DrawerDivider::None
        } else {
            DrawerDivider::Inset(22.)
        };
        c.drawer.header_secondary = false;
        let mut reading = DrawerReading::balanced();
        reading.medium.body = 15.;
        reading.medium.body_line_height = 26.;
        reading.medium.edge = 26.;
        c.drawer.reading = if dark { None } else { Some(reading) };
        c
    });
    install(&mut catalog, &style, &Default::default()).unwrap();

    let light = catalog.bundles["drawer-custom"].appearance(false);
    assert_eq!(light.resolve_drawer().divider, DrawerDivider::Inset(22.));
    assert!(!light.resolve_drawer().header_secondary);
    assert_eq!(light.reading_style(), Default::default());
    let light_reading = light
        .drawer_reading_style()
        .drawer
        .expect("custom light drawer reading");
    assert_eq!(
        (
            light_reading.medium.body,
            light_reading.medium.body_line_height,
            light_reading.medium.edge
        ),
        (15., 26., 26.)
    );

    let dark = catalog.bundles["drawer-custom"].appearance(true);
    assert_eq!(dark.resolve_drawer().divider, DrawerDivider::None);
    assert_eq!(dark.drawer_reading_style().drawer, None);

    let prior = catalog.clone();
    style.components = Some(|v, dark| {
        let mut c = ComponentStyles::for_mode(v, dark);
        if !dark {
            c.drawer.divider = DrawerDivider::Inset(99.);
        }
        c
    });
    assert!(
        install(&mut catalog, &style, &Default::default())
            .unwrap_err()
            .contains("drawer.divider")
    );
    assert!(catalog == prior);

    style.components = Some(|v, dark| {
        let mut c = ComponentStyles::for_mode(v, dark);
        if dark {
            let mut r = DrawerReading::balanced();
            r.medium.body_line_height = r.medium.body - 1.;
            c.drawer.reading = Some(r);
        }
        c
    });
    assert!(
        install(&mut catalog, &style, &Default::default())
            .unwrap_err()
            .contains("drawer.reading")
    );
    assert!(catalog == prior);

    style.components = Some(|v, dark| {
        let mut c = ComponentStyles::for_mode(v, dark);
        if !dark {
            let mut r = DrawerReading::balanced();
            r.medium.code_indent = r.medium.code_num_width;
            c.drawer.reading = Some(r);
        }
        c
    });
    assert!(
        install(&mut catalog, &style, &Default::default())
            .unwrap_err()
            .contains("drawer.reading")
    );
    assert!(catalog == prior);
}

#[test]
fn custom_reading_scales_validate_both_modes_before_replacing_a_style() {
    use po_theme::visuals::Visuals;
    let mut c = Catalog::default();
    let mut style = Style::new("reading", |_| Ok(()));
    style.visuals = Some(|dark| {
        let mut v = Visuals::for_mode(dark);
        v.conversation.as_mut().unwrap()[1].content = if dark { 18. } else { 17. };
        v
    });
    install(&mut c, &style, &Default::default()).unwrap();
    style.visuals = Some(|dark| {
        let mut v = Visuals::for_mode(dark);
        if dark {
            v.conversation.as_mut().unwrap()[2].reply_weight = f32::NAN;
        }
        v
    });
    assert!(
        install(&mut c, &style, &Default::default())
            .unwrap_err()
            .contains("conversation")
    );
    for dark in [false, true] {
        let v = &c.bundles["reading"].appearance(dark).visuals;
        assert_eq!(
            v.conversation.unwrap()[1].content,
            if dark { 18. } else { 17. }
        );
    }
}

#[gpui::test]
fn drawer_style_projects_navigation_and_rejects_invalid_sizes(cx: &mut gpui::TestAppContext) {
    use crate::{theme, typography::Scale, ui::appearance::Appearance};
    use po_theme::visuals::Visuals;
    let mut catalog = Catalog::default();
    let mut style = Style::new("custom-drawer", |_| Ok(()));
    style.visuals = Some(|dark| {
        let mut v = Visuals::for_mode(dark);
        v.drawer.controls.header = 48.;
        v.drawer.files.toolbar = 42.;
        v.drawer.tints.tab_selected = if dark { 0.23 } else { 0.71 };
        v.drawer.tints.hover = 0.41;
        v
    });
    install(&mut catalog, &style, &Default::default()).unwrap();
    cx.update(|cx| {
        for dark in [false, true] {
            let v = catalog.bundles["custom-drawer"]
                .appearance(dark)
                .visuals
                .clone();
            let active = Appearance::new(dark, theme::DEFAULT_PACK, Scale::Medium, false)
                .with_agent_stage(true)
                .with_visuals(v);
            let t = active.palette;
            active.apply(None, cx);
            let colors = t.drawer_colors();
            assert_eq!(
                colors.selected,
                theme::alpha(t.hover, if dark { 0.23 } else { 0.71 })
            );
            assert_eq!(colors.hover, theme::alpha(t.hover, 0.41));
            assert_eq!(theme::visuals::drawer().controls.header, 48.);
            assert_eq!(theme::visuals::drawer().files.toolbar, 42.);
            let files = t.with_agent_stage(false);
            assert_eq!(files.drawer_colors().selected, files.selected);
        }
        Appearance::default().apply(None, cx);
    });
    let before = catalog.clone();
    style.visuals = Some(|dark| {
        let mut v = Visuals::for_mode(dark);
        if dark {
            v.drawer.controls.button = v.drawer.files.toolbar + 1.;
        }
        v
    });
    assert!(
        install(&mut catalog, &style, &Default::default())
            .unwrap_err()
            .contains("drawer")
    );
    assert!(catalog == before);
    let mut v = Visuals::for_mode(true);
    v.drawer.tints.tab_selected = f32::NAN;
    assert!(
        v.validate()
            .unwrap_err()
            .contains("DrawerTints.tab_selected")
    );
}
