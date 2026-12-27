use super::*;
use std::fs;

fn write_pack(root: &std::path::Path) -> PathBuf {
    let folder = root.join("roomy");
    fs::create_dir_all(folder.join("agent_sidebar")).unwrap();
    fs::write(
        folder.join("manifest.json"),
        r#"{"schema_version":1,"id":"roomy","target":"agent_sidebar","views":["computer_grid"]}"#,
    )
    .unwrap();
    let path = folder.join("agent_sidebar/computer_grid.json");
    fs::write(&path, r#"{"machine_header":{"height_px":40}}"#).unwrap();
    path
}

#[test]
fn sparse_override_is_scoped_to_its_official_view_and_round_trips_preferences() {
    let root = tempfile::tempdir().unwrap();
    let file = write_pack(root.path());
    let mut store = TemplateStore::default();
    store.catalog = scan(root.path(), &store.catalog).unwrap();
    let mut state = Preferences::default();
    assert_eq!(store.resolve(&state), *builtin("computer_grid").unwrap());
    state.experimental.left_sidebar_template = Some(("roomy".into(), "computer_grid".into()));
    let saved = serde_json::to_vec(&state).unwrap();
    let mut state: Preferences = serde_json::from_slice(&saved).unwrap();
    let snapshot = store.resolve(&state);
    assert_eq!(snapshot.machine_header.as_ref().unwrap().height_px, 40);
    assert!(!snapshot.groups_by_path());
    assert_eq!(snapshot.layout, builtin("computer_grid").unwrap().layout);
    state.experimental.left_sidebar_template = Some(("roomy".into(), "tree".into()));
    assert_eq!(store.resolve(&state), *builtin("tree").unwrap());
    fs::write(&file, r#"{"machine_header":{"height_px":5}}"#).unwrap();
    let fresh = scan(root.path(), &Catalog::default()).unwrap();
    assert!(fresh.packages.is_empty() && fresh.errors.contains_key("roomy"));
    let retained = scan(root.path(), &store.catalog).unwrap();
    assert_eq!(retained.packages["roomy"]["computer_grid"], snapshot);
    fs::write(&file, "{}").unwrap();
    let reset = scan(root.path(), &retained).unwrap();
    let grid = &reset.packages["roomy"]["computer_grid"];
    assert_eq!(grid.layout, builtin("computer_grid").unwrap().layout);
    assert_eq!(grid.machine_header, Some(Default::default()));
}

#[test]
fn cannot_load_an_oversized_file_or_a_path_from_the_manifest() {
    let root = tempfile::tempdir().unwrap();
    let file = write_pack(root.path());
    fs::write(file, vec![b' '; po_ui_templates::package::MAX_BYTES + 1]).unwrap();
    let rejected = scan(root.path(), &Catalog::default()).unwrap();
    assert!(rejected.packages.is_empty() && rejected.errors.contains_key("roomy"));
    fs::write(
        root.path().join("roomy/manifest.json"),
        r#"{"schema_version":1,"id":"roomy","target":"agent_sidebar","views":["../escape"]}"#,
    )
    .unwrap();
    let rejected = scan(root.path(), &Catalog::default()).unwrap();
    assert!(rejected.packages.is_empty() && rejected.errors.contains_key("roomy"));
}

fn scan(path: &std::path::Path, previous: &Catalog) -> Result<Catalog, String> {
    watch::Revision::default()
        .refresh(path, previous)
        .map(Option::unwrap)
}

#[test]
fn unchanged_snapshots_skip_parsing_and_nested_edits_are_detected() {
    let root = tempfile::tempdir().unwrap();
    let file = write_pack(root.path());
    let mut revision = watch::Revision::default();
    let current = revision
        .refresh(root.path(), &Catalog::default())
        .unwrap()
        .unwrap();
    assert!(revision.refresh(root.path(), &current).unwrap().is_none());
    fs::write(&file, r#"{"machine_header":{"height_px":46}}"#).unwrap();
    let snapshot = revision.refresh(root.path(), &current).unwrap().unwrap();
    assert_eq!(
        snapshot.packages["roomy"]["computer_grid"]
            .machine_header
            .as_ref()
            .unwrap()
            .height_px,
        46
    );
}

#[test]
fn a_broken_second_view_cannot_publish_a_partial_package() {
    let root = tempfile::tempdir().unwrap();
    let file = write_pack(root.path());
    let mut revision = watch::Revision::default();
    let original = revision
        .refresh(root.path(), &Catalog::default())
        .unwrap()
        .unwrap();
    fs::write(&file, "{}").unwrap();
    fs::write(root.path().join("roomy/manifest.json"),
        r#"{"schema_version":1,"id":"roomy","target":"agent_sidebar","views":["computer_grid","tree"]}"#
    ).unwrap();
    let failed = revision.refresh(root.path(), &original).unwrap().unwrap();
    assert!(failed.errors.contains_key("roomy"));
    assert_eq!(failed.packages, original.packages);
    fs::write(file.with_file_name("tree.json"), "{}").unwrap();
    let repaired = revision.refresh(root.path(), &failed).unwrap().unwrap();
    assert!(repaired.errors.is_empty());
    assert_eq!(repaired.packages["roomy"].len(), 2);
    let grid = &repaired.packages["roomy"]["computer_grid"];
    assert_eq!(grid.layout, builtin("computer_grid").unwrap().layout);
    assert_eq!(grid.machine_header, Some(Default::default()));
}

#[cfg(unix)]
#[test]
fn view_symlinks_are_rejected_even_if_the_target_is_valid() {
    let root = tempfile::tempdir().unwrap();
    let file = write_pack(root.path());
    let external = tempfile::NamedTempFile::new().unwrap();
    fs::write(external.path(), "{}").unwrap();
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(external.path(), &file).unwrap();
    let snapshot = scan(root.path(), &Catalog::default()).unwrap();
    assert!(snapshot.packages.is_empty());
    assert!(snapshot.errors.contains_key("roomy"));
}

#[test]
fn replacing_wallpaper_is_transactional_and_json_edits_reuse_the_texture() {
    let root = tempfile::tempdir().unwrap();
    let file = write_pack(root.path());
    let publish = |name: &str| {
        use po_ui_templates::sidebar::*;
        let template = sidebar()
            .child(wallpaper("wallpaper.jpg"))
            .child(text(name))
            .child(computer_grid())
            .child(machine_header())
            .child(search_box())
            .child(chat_list(SelectedMachine, SingleLine))
            .child(account_footer())
            .export()
            .unwrap();
        fs::write(&file, serde_json::to_vec(&template).unwrap()).unwrap();
    };
    publish("Night");
    let image = file.with_file_name("wallpaper.jpg");
    let mut revision = watch::Revision::default();
    let refresh = |revision: &mut watch::Revision, prior: &Catalog| {
        revision.refresh(root.path(), prior).unwrap().unwrap()
    };
    let missing = refresh(&mut revision, &Catalog::default());
    assert!(missing.packages.is_empty());
    let write_image = |color| {
        let data = image::RgbImage::from_pixel(4, 8, image::Rgb(color));
        data.save(&image).unwrap();
    };
    write_image([255, 0, 0]);
    let first = refresh(&mut revision, &missing);
    let texture = |c: &Catalog| {
        c.packages["roomy"]["computer_grid"]
            .artwork
            .as_ref()
            .unwrap()
            .image
            .clone()
    };
    let red = texture(&first);
    assert!(red.as_bytes(0).unwrap()[2] > 240);
    publish("Serenade");
    let edited = refresh(&mut revision, &first);
    assert!(Arc::ptr_eq(&red, &texture(&edited)));
    fs::write(&image, b"bad").unwrap();
    let retained = refresh(&mut revision, &edited);
    assert!(retained.errors.contains_key("roomy"));
    assert!(Arc::ptr_eq(&red, &texture(&retained)));
    write_image([0, 0, 255]);
    let replaced = refresh(&mut revision, &retained);
    assert!(replaced.errors.is_empty());
    assert!(!Arc::ptr_eq(&red, &texture(&replaced)));
    assert!(texture(&replaced).as_bytes(0).unwrap()[0] > 240);
}

#[test]
fn a_panel_and_partial_chat_skin_install_together_and_recover_as_one() {
    use po_ui_templates::{bundle::Bundle, surface::*};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("desk");
    fs::create_dir_all(&dir).unwrap();
    let mut b = Bundle {
        id: "desk".into(),
        schema_version: 2,
        ..Default::default()
    };
    b.panels.insert(
        "time".into(),
        panel().child(local_time()).export(Region::Panel).unwrap(),
    );
    b.templates.insert(
        Region::Layout,
        chat_page()
            .column_width(gpui::px(888.))
            .child(task_bar())
            .child(status_region())
            .child(transcript_region())
            .child(dock())
            .export(Region::Layout)
            .unwrap(),
    );
    let file = dir.join("manifest.json");
    fs::write(&file, serde_json::to_vec(&b).unwrap()).unwrap();
    let mut store = TemplateStore::default();
    store.catalog = scan(tmp.path(), &store.catalog).unwrap();
    assert_eq!(store.skin(Some("desk")).width(), 888.);
    assert_eq!(
        store.skin(Some("desk")).root(Region::Composer),
        official().root(Region::Composer)
    );
    for style in [None, Some("official"), Some("default"), Some("missing")] {
        assert!(
            store.panels(style).is_empty(),
            "{style:?} cannot borrow another appearance's panels"
        );
    }
    assert_eq!(
        store.panels(Some("desk")),
        vec![("desk".into(), "time".into())]
    );
    assert!(store.choices().is_empty());
    b.templates
        .get_mut(&Region::Layout)
        .unwrap()
        .root
        .children
        .pop();
    fs::write(&file, serde_json::to_vec(&b).unwrap()).unwrap();
    store.catalog = scan(tmp.path(), &store.catalog).unwrap();
    assert!(store.diagnostic().is_some());
    assert_eq!(store.skin(Some("desk")).width(), 888.);
    assert!(store.panel("desk", "time").is_some());
    fs::remove_dir_all(&dir).unwrap();
    store.catalog = scan(tmp.path(), &store.catalog).unwrap();
    assert_eq!(store.skin(Some("desk")).width(), 680.);
    assert!(store.panels(Some("desk")).is_empty());
}

// Compile only the checked-in Rust examples here. Installed packages are always data.
pub(crate) fn soda_skin() -> Arc<Skin> {
    presets::catalog().unwrap().bundles["soda"].skin.clone()
}

pub(crate) fn studio_skin() -> Arc<Skin> {
    use po_ui_templates::surface::Region;
    let mut skin = official().as_ref().clone();
    macro_rules! mount {
        ($source:ident,$region:ident) => {
            mod $source {
                include!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../ui-templates/examples/studio/chat/",
                    stringify!($source),
                    ".rs"
                ));
            }
            let region = Region::$region;
            let layout = $source::view().export(region).unwrap();
            skin.set_layout(region, layout).unwrap();
        };
    }
    mount!(layout, Layout);
    mount!(composer, Composer);
    mount!(assistant_message, AssistantMessage);
    mount!(user_message, UserMessage);
    mount!(activity, Activity);
    mount!(markdown, Markdown);
    Arc::new(skin)
}

/// Exercise the public examples with the same validation as installed packages.
pub(crate) fn afterglow_skin() -> Arc<Skin> {
    use po_ui_templates::surface::Region;
    let mut skin = official().as_ref().clone();
    macro_rules! mount {
        ($source:literal,$region:ident) => {{
            mod source {
                include!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../ui-templates/examples/afterglow/",
                    $source,
                    ".rs"
                ));
            }
            let region = Region::$region;
            let layout = source::view().export(region).unwrap();
            skin.set_layout(region, layout).unwrap();
        }};
    }
    mount!("chat/composer", Composer);
    mount!("chat/assistant_message", AssistantMessage);
    mount!("chat/user_message", UserMessage);
    mount!("chat/activity", Activity);
    mount!("chat/markdown", Markdown);
    mount!("terminal/layout", Terminal);
    mount!("terminal/theme", TerminalTheme);
    mount!("agent_sidebar/components/chat_card", ChatCard);
    mount!("context_drawer/files/tree", FileTree);
    mount!("context_drawer/files/state", FileState);
    mount!("context_drawer/files/preview", Preview);
    mount!("context_drawer/files/markdown", FileMarkdown);
    mount!("context_drawer/screen/layout", Screen);
    mount!("context_drawer/screen/activation", ScreenActivation);
    mount!("context_drawer/browser/layout", Browser);
    mount!("context_drawer/history/git", Git);
    mount!("context_drawer/history/layout", History);
    mount!("context_drawer/history/record", Record);
    mount!("context_drawer/settings/layout", ComputerSettings);
    mount!("context_drawer/host_tools/layout", ComputerTools);
    mount!("context_drawer/layout", Drawer);
    mount!("context_drawer/files/layout", Files);
    mount!("context_drawer/files/card", FileCard);
    Arc::new(skin)
}

pub(crate) fn install_afterglow(cx: &mut App) {
    let mut bundle = po_ui_templates::bundle::Bundle {
        schema_version: 2,
        id: "afterglow".into(),
        templates: afterglow_skin().layouts.clone(),
        ..Default::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(&bundle.id);
    for area in bundle.image_areas() {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../ui-templates/examples/afterglow")
            .join(area)
            .join("wallpaper.jpg");
        let bytes = fs::read(source).unwrap();
        bundle
            .images
            .insert(area.to_string(), blake3::hash(&bytes).to_hex().to_string());
        fs::create_dir_all(path.join(area)).unwrap();
        fs::write(path.join(area).join("wallpaper.jpg"), bytes).unwrap();
    }
    fs::write(
        path.join("manifest.json"),
        serde_json::to_vec(&bundle).unwrap(),
    )
    .unwrap();
    install_for_test(cx, tmp.path());
    let store = global(cx);
    assert!(store.read(cx).diagnostic().is_none());
    assert_eq!(
        store.read(cx).skin(Some("afterglow")).layouts,
        bundle.templates
    );
}

#[test]
fn nested_drawer_art_reloads_atomically_without_replacing_other_regions() {
    use po_ui_templates::{bundle::Bundle, surface::Region};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("part");
    let area = "context_drawer/screen";
    let wallpaper = dir.join(area).join("wallpaper.jpg");
    let image = include_bytes!(
        "../../../../../../desktop/ui-templates/examples/afterglow/context_drawer/screen/wallpaper.jpg"
    );
    fs::create_dir_all(wallpaper.parent().unwrap()).unwrap();
    fs::write(&wallpaper, image).unwrap();
    let mut b = Bundle {
        id: "part".into(),
        schema_version: 2,
        ..Default::default()
    };
    b.templates.insert(
        Region::Screen,
        afterglow_skin().layout(Region::Screen).clone(),
    );
    b.images
        .insert(area.into(), blake3::hash(image).to_hex().to_string());
    let manifest = dir.join("manifest.json");
    fs::write(&manifest, serde_json::to_vec(&b).unwrap()).unwrap();
    let mut rev = watch::Revision::default();
    let reload =
        |rev: &mut watch::Revision, c: &Catalog| rev.refresh(root.path(), c).unwrap().unwrap();
    let good = reload(&mut rev, &Catalog::default());
    let skin = good.bundles["part"].skin.clone();
    for (&r, l) in &official().layouts {
        if r != Region::Screen {
            assert_eq!(skin.layout(r), l);
        }
    }
    assert!(rev.refresh(root.path(), &good).unwrap().is_none());
    fs::write(&wallpaper, b"broken").unwrap();
    let bad = reload(&mut rev, &good);
    assert!(bad.errors.contains_key("part"));
    assert!(Arc::ptr_eq(&bad.bundles["part"].skin, &skin));
    fs::write(&wallpaper, image).unwrap();
    let repaired = reload(&mut rev, &bad);
    assert!(repaired.errors.is_empty());
    #[cfg(unix)]
    {
        let orig = dir.join("context_drawer");
        let moved = dir.join("other");
        fs::rename(&orig, &moved).unwrap();
        std::os::unix::fs::symlink("other", &orig).unwrap();
        assert!(reload(&mut rev, &repaired).errors.contains_key("part"));
    }
}

#[test]
fn nested_drawer_document_only_pack_leaves_chat_and_preview_controls_alone() {
    use po_ui_templates::{bundle::Bundle, surface::Region};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("reader");
    fs::create_dir(&dir).unwrap();
    let mut bundle = Bundle {
        id: "reader".into(),
        schema_version: 2,
        ..Default::default()
    };
    let sample = afterglow_skin();
    let key = Region::FileMarkdown;
    bundle.templates.insert(key, sample.layout(key).clone());
    let manifest = dir.join("manifest.json");
    fs::write(&manifest, serde_json::to_vec(&bundle).unwrap()).unwrap();
    let good = scan(root.path(), &Catalog::default()).unwrap();
    let skin = &good.bundles["reader"].skin;
    assert_eq!(official().reading_style(), Default::default());
    assert_eq!(skin.reading_style(), sample.reading_style());
    assert_eq!(skin.reading_style().width, Some(620));
    assert_eq!(skin.reading_style().gutter, Some(28));
    assert!(skin.reading_style().code_text.is_some());
    assert!(skin.reading_style().table_text.is_some());
    assert_eq!(skin.reading_style().size, Some(17));
    assert_eq!(skin.reading_style().line_height, Some(29));
    for (&region, layout) in &official().layouts {
        if region != key {
            assert_eq!(skin.layout(region), layout);
        }
    }
    // A corrupt refresh cannot replace an already installed, valid document skin.
    bundle
        .templates
        .insert(key, sample.layout(Region::Preview).clone());
    fs::write(&manifest, serde_json::to_vec(&bundle).unwrap()).unwrap();
    let bad = scan(root.path(), &good).unwrap();
    assert!(bad.errors.contains_key("reader"));
    assert!(Arc::ptr_eq(&bad.bundles["reader"].skin, skin));
}

#[test]
fn shipped_rust_presets_use_the_regular_loader_and_can_be_overridden() {
    let shipped = presets::catalog().unwrap();
    let store = TemplateStore {
        catalog: shipped.clone(),
        ..Default::default()
    };
    assert_eq!(store.styles().len(), 11);
    assert_eq!(store.styles().iter().filter(|s| s.colors).count(), 11);
    for id in ["wall", "board", "receipt", "headline", "metro"] {
        assert!(shipped.bundles[id].skin.program.is_some(), "{id}");
    }
    for style in store.styles() {
        assert!(style.themed);
        let bundle = &store.catalog.bundles[&style.id];
        assert!(bundle.dark.is_some());
        for skin in [&bundle.skin, &bundle.dark.as_ref().unwrap().1] {
            use po_ui_templates::ui::{ActivityKind, ActivityStatus};
            let layouts = skin
                .activity
                .as_ref()
                .unwrap_or_else(|| panic!("{} has no activity layouts", style.id));
            let get = |kind, status| {
                layouts
                    .get(kind, status)
                    .unwrap_or_else(|| panic!("{} missing {kind:?} {status:?}", style.id))
            };
            assert_ne!(
                get(ActivityKind::Command, ActivityStatus::Completed),
                get(ActivityKind::Command, ActivityStatus::Failed)
            );
            assert_ne!(
                get(ActivityKind::Timeline, ActivityStatus::Completed),
                get(ActivityKind::Thinking, ActivityStatus::Completed)
            );
        }
        if bundle.skin.program.is_some() {
            assert!(bundle.dark.as_ref().unwrap().1.program.is_some());
            continue;
        }
        let palette = bundle.family.as_ref().unwrap();
        assert_eq!(palette.themes.len(), 2);
        assert_ne!(palette.themes[0].style, palette.themes[1].style);
        assert_eq!(bundle.skin.layouts.len(), official().layouts.len());
    }
    let poster = shipped.bundles["poster"].family.clone().unwrap();
    let registry = po_theme::Registry::with_installed(vec![poster]);
    assert_eq!(
        registry
            .resolve("style:poster", po_theme::Appearance::Light)
            .0
            .style
            .agent_sidebar
            .packed(),
        0xffda39ff
    );
    assert!(shipped.bundles["paper"].skin.art.contains_key("chat"));
    assert!(shipped.packages.contains_key("soda"));
    // A pre-existing data-only install wins as a whole, including when
    // its id also appears in the seed archive.
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("ui-templates/soda");
    fs::create_dir_all(&data).unwrap();
    let package = br#"{"schema_version":2,"id":"soda","templates":{"workbench":{"root":{"slot":"column","children":[{"slot":"pane_tree"}]}}}}"#;
    fs::write(data.join("manifest.json"), package).unwrap();
    distribution::install(root.path(), None).unwrap();
    assert_eq!(fs::read(data.join("manifest.json")).unwrap(), package);
    let catalog = scan(data.parent().unwrap(), &Catalog::default()).unwrap();
    assert!(catalog.errors.is_empty(), "{:?}", catalog.errors);
    assert!(!catalog.packages.contains_key("soda"));
    assert!(catalog.bundles["soda"].family.is_none());
    assert!(!root.path().join("styles/soda").exists());
}

#[test]
fn a_dynamic_decoration_inherits_static_chat_metrics_and_can_override_them() {
    use po_ui_templates::{
        surface::Region,
        ui::{Input, Kind, Scene},
    };
    let mut skin = super::skin::official().as_ref().clone();
    let metrics = &mut skin.layouts.get_mut(&Region::Layout).unwrap().metrics;
    metrics.width = Some(744);
    metrics.gutter = Some(17);
    let mut scene = Scene::render(&Input::default(), Default::default());
    scene.chat = po_ui_templates::ui::column().child(scene.chat);
    skin.scene = Some(Arc::new(scene.clone()));
    assert!(skin.chat_layout().is_some());
    assert_eq!(
        (skin.width(), skin.gutter(), skin.composer_width()),
        (744., 17., 744.)
    );
    skin.layouts
        .get_mut(&Region::Layout)
        .unwrap()
        .metrics
        .composer_width = Some(801);
    assert_eq!(skin.composer_width(), 801.);
    scene.chat = po_ui_templates::ui::column().child(Kind::Composer.view().max_w(512.));
    skin.scene = Some(Arc::new(scene));
    assert_eq!(skin.composer_width(), 512.);
}
