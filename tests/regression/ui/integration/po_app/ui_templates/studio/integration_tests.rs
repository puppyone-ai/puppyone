use super::*;
use crate::features::ui_templates::{Catalog, builtin, load, watch};
use po_ui_templates::{
    bundle::{Adaptive, Bundle},
    surface::*,
};
use std::{fs, path::Path};

pub(super) fn folder(path: &Path) -> Workspace {
    Workspace {
        id: ID.to_owned(),
        config: path.join("config space"),
        cache: path.join("cache"),
    }
}
fn pack() -> Adaptive {
    let mut light = Bundle {
        schema_version: 2,
        id: ID.into(),
        ..Default::default()
    };
    light.templates.insert(
        Region::FileMarkdown,
        markdown()
            .child(paragraph())
            .export(Region::FileMarkdown)
            .unwrap(),
    );
    light.panels.insert(
        "clock".into(),
        panel().child(local_time()).export(Region::Panel).unwrap(),
    );
    let view = builtin("computer_grid").unwrap().spec.clone();
    light.sidebar.insert("computer_grid".into(), view);
    let mut dark = Bundle::parse(&serde_json::to_vec(&light).unwrap(), ID).unwrap();
    dark.templates
        .get_mut(&Region::FileMarkdown)
        .unwrap()
        .root
        .paint
        .background = Some(0x141027ff);
    dark.panels.get_mut("clock").unwrap().root.paint.background = Some(0x171921ff);
    dark.sidebar
        .get_mut("computer_grid")
        .unwrap()
        .machine_header
        .as_mut()
        .unwrap()
        .height_px = 38;
    Adaptive {
        schema_version: 3,
        id: ID.into(),
        light,
        dark,
    }
}
fn stage(path: &Path, pair: &Adaptive) {
    let dir = path.join(ID);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("manifest.json"), serde_json::to_vec(pair).unwrap()).unwrap();
}
pub(super) fn scan(path: &Path, old: &Catalog) -> Catalog {
    load::scan(
        &load::root_dir(path).unwrap(),
        old,
        &mut watch::Revision::default(),
    )
    .unwrap()
}
#[test]
fn template_studio_workspace_keeps_user_sources_and_tracks_only_author_inputs() {
    let root = tempfile::tempdir().unwrap();
    let w = folder(root.path());
    w.create().unwrap();
    crate::features::ui_templates::distribution::install(&w.config, None).unwrap();
    let src = w.prepare().unwrap();
    assert!(src.join("AGENTS.md").exists());
    assert!(
        src.parent()
            .unwrap()
            .join("default/chat/markdown.rs")
            .is_file()
    );
    let file = src.join("context_drawer/files/layout.rs");
    let first = w.signature().unwrap();
    fs::write(src.join("notes.txt"), "ignore").unwrap();
    assert_eq!(w.signature().unwrap(), first);
    fs::write(&file, "// keep my edits").unwrap();
    assert_ne!(w.signature().unwrap(), first);
    w.prepare().unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "// keep my edits");
    fs::remove_file(&file).unwrap();
    w.prepare().unwrap();
    assert!(!file.exists());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(src.join("notes.txt"), &file).unwrap();
        assert!(w.signature().is_err());
    }
    assert!(!w.output().exists());
}
#[test]
fn template_studio_publication_validates_both_modes_and_never_runs_installed_source() {
    let root = tempfile::tempdir().unwrap();
    let w = folder(root.path());
    let staging = root.path().join("output");
    let mut pair = pack();
    stage(&staging, &pair);
    let cancel = AtomicBool::new(false);
    w.publish(&staging, &cancel).unwrap();
    let file = w.output().join("manifest.json");
    let good = fs::read(&file).unwrap();
    assert!(!w.source().exists());
    fs::write(w.output().join("extra.rs"), "not valid Rust").unwrap();
    let mut store = TemplateStore {
        catalog: scan(w.output().parent().unwrap(), &Catalog::default()),
        ..Default::default()
    };
    assert!(store.catalog.errors.is_empty());
    assert_eq!(store.workbenches(), [ID]);
    assert_eq!(store.choices().len(), 1);
    let original = store.skin(Some(ID));
    assert!(original.reading_style().paper.is_none());
    let light = store.panel(ID, "clock").unwrap();
    store.dark = true;
    assert!(store.skin(Some(ID)).reading_style().paper.is_some());
    assert_ne!(light.panels, store.panel(ID, "clock").unwrap().panels);
    let mut prefs = Preferences::default();
    prefs.experimental.left_sidebar_template = Some((ID.into(), "computer_grid".into()));
    assert_eq!(
        store
            .resolve(&prefs)
            .machine_header
            .as_ref()
            .unwrap()
            .height_px,
        38
    );
    store.author = Some(ID.into());
    store.studio.preview = true;
    assert!(store.skin(None).reading_style().paper.is_some());
    store.studio = Studio::default();
    assert!(store.skin(None).reading_style().paper.is_none());
    assert!(store.studio.session.is_none());
    cancel.store(true, Ordering::Release);
    assert!(w.publish(&staging, &cancel).is_err());
    cancel.store(false, Ordering::Release);
    pair.dark.templates.clear();
    stage(&staging, &pair);
    assert!(w.publish(&staging, &cancel).is_err());
    assert_eq!(fs::read(&file).unwrap(), good);
    fs::write(&file, serde_json::to_vec(&pair).unwrap()).unwrap();
    store.catalog = scan(w.output().parent().unwrap(), &store.catalog);
    assert!(store.catalog.errors.contains_key(ID));
    store.dark = false;
    assert!(Arc::ptr_eq(&store.skin(Some(ID)), &original));
}
#[test]
fn template_studio_never_overwrites_a_foreign_folder() {
    let root = tempfile::tempdir().unwrap();
    let w = folder(root.path());
    let staging = root.path().join("out");
    stage(&staging, &pack());
    fs::create_dir_all(w.output()).unwrap();
    let file = w.output().join("manifest.json");
    fs::write(&file, "foreign").unwrap();
    assert!(w.publish(&staging, &AtomicBool::new(false)).is_err());
    assert_eq!(fs::read_to_string(file).unwrap(), "foreign");
}

#[test]
fn template_studio_replaces_wallpaper_only_after_both_appearances_validate() {
    use crate::features::ui_templates::afterglow_skin;
    use po_ui_templates::bundle::asset_name;
    let root = tempfile::tempdir().unwrap();
    let w = folder(root.path());
    let stage_root = root.path().join("stage");
    let mut pair = pack();
    let area = "context_drawer/files";
    let dir = stage_root.join(ID).join(area);
    fs::create_dir_all(&dir).unwrap();
    let light = include_bytes!(
        "../../../../../../../desktop/ui-templates/examples/afterglow/context_drawer/files/wallpaper.jpg"
    );
    let dark = include_bytes!(
        "../../../../../../../desktop/ui-templates/examples/afterglow/terminal/wallpaper.jpg"
    );
    let layout = afterglow_skin().layout(Region::Files).clone();
    let mut names = Vec::new();
    for (variant, data) in [(&mut pair.light, &light[..]), (&mut pair.dark, &dark[..])] {
        let digest = blake3::hash(data).to_hex().to_string();
        let file = asset_name(&digest).unwrap();
        fs::write(dir.join(&file), data).unwrap();
        names.push(file);
        variant.images.insert(area.into(), digest);
        variant.templates.insert(Region::Files, layout.clone());
    }
    let cancel = AtomicBool::new(false);
    stage(&stage_root, &pair);
    w.publish(&stage_root, &cancel).unwrap();
    let dest = w.output().join(area);
    assert_eq!(fs::read(dest.join(&names[0])).unwrap(), &light[..]);
    assert_eq!(fs::read(dest.join(&names[1])).unwrap(), &dark[..]);
    let old = fs::read(w.output().join("manifest.json")).unwrap();
    fs::write(dir.join(&names[1]), b"corrupt dark image").unwrap();
    assert!(w.publish(&stage_root, &cancel).is_err());
    assert_eq!(fs::read(w.output().join("manifest.json")).unwrap(), old);
    fs::write(dest.join("notes.txt"), "keep").unwrap();
    pair.dark.images = pair.light.images.clone();
    stage(&stage_root, &pair);
    w.publish(&stage_root, &cancel).unwrap();
    assert!(!dest.join(&names[1]).exists());
    assert!(dest.join(&names[0]).exists());
    assert!(dest.join("notes.txt").exists());
}

#[test]
fn workspace_tracks_theme_source_and_never_compiles_reference_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let w = folder(tmp.path());
    w.create().unwrap();
    crate::features::ui_templates::distribution::install(&w.config, None).unwrap();
    let src = w.prepare().unwrap();
    let file = src.join("theme.rs");
    assert_eq!(fs::read_dir(&w.cache).unwrap().count(), 0);
    let first = w.signature().unwrap();
    assert!(
        src.parent()
            .unwrap()
            .join("default/chat/layout.rs")
            .is_file()
    );
    assert!(!file.exists());
    let example = src.parent().unwrap().join("paper/theme.rs");
    let paper = fs::read(&example).unwrap();
    fs::write(example, "// reference only").unwrap();
    assert_eq!(first, w.signature().unwrap());
    fs::write(&file, &paper).unwrap();
    let edited = w.signature().unwrap();
    assert_ne!(edited, first);
    assert_eq!(w.theme_source().unwrap(), file);
    assert_eq!(fs::read(&file).unwrap(), paper);
    fs::remove_file(&file).unwrap();
    w.prepare().unwrap();
    assert!(!file.exists());
    assert_ne!(w.signature().unwrap(), edited);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(src.join("AGENTS.md"), &file).unwrap();
        assert!(w.signature().is_err());
        assert!(w.theme_source().is_err());
    }
}

#[test]
fn opening_a_theme_uses_bundled_sources_and_never_unpacks_the_legacy_sdk() {
    let tmp = tempfile::tempdir().unwrap();
    let w = folder(tmp.path());
    let src = w.create().unwrap();
    let file = w.theme_source().unwrap();
    let palette = src.join("palette.rs");
    assert_eq!(
        fs::read(&file).unwrap(),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../styles/default/theme.rs"
        ))
    );
    assert_eq!(
        fs::read(&palette).unwrap(),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../styles/default/palette.rs"
        ))
    );
    fs::write(&palette, "// user palette").unwrap();
    fs::remove_file(&file).unwrap();
    w.theme_source().unwrap();
    assert_eq!(fs::read_to_string(&palette).unwrap(), "// user palette");
    assert_eq!(fs::read_dir(&w.cache).unwrap().count(), 0);
    assert!(!w.output().exists());
}

#[test]
fn legacy_exporter_materializes_its_build_scripts_only_on_request() {
    let tmp = tempfile::tempdir().unwrap();
    let w = folder(tmp.path());
    w.create().unwrap();
    w.prepare().unwrap();
    let sdk = w.legacy_sdk().unwrap();
    let built = fs::metadata(sdk.join("desktop/ui-templates/build.rs"))
        .unwrap()
        .modified()
        .unwrap();
    assert!(built > std::time::UNIX_EPOCH + std::time::Duration::from_secs(86400));
    assert_eq!(w.legacy_sdk().unwrap(), sdk);
}

#[test]
fn invalid_package_theme_keeps_the_entire_previous_style() {
    use po_ui_templates::theme::{Snapshot, rgb};
    let tmp = tempfile::tempdir().unwrap();
    let mut pair = pack();
    let palette = Snapshot::capture(|t| t.style.accent = Some(rgb(0xabc123))).unwrap();
    pair.light.theme = Some(palette.clone());
    pair.dark.theme = Some(palette);
    stage(tmp.path(), &pair);
    let old = scan(tmp.path(), &Catalog::default());
    assert!(old.errors.is_empty());
    let path = tmp.path().join(ID).join("manifest.json");
    let mut bad = serde_json::to_value(pair).unwrap();
    bad["dark"]["theme"]["style"]["unknown"] = serde_json::json!(1);
    bad["light"]["templates"]["file_markdown"]["root"]["paint"]["background"] =
        serde_json::json!(0x334455ff_u32);
    fs::write(path, serde_json::to_vec(&bad).unwrap()).unwrap();
    let next = scan(tmp.path(), &old);
    assert!(
        next.errors[ID].contains("unknown theme colour"),
        "{:?}",
        next.errors
    );
    assert!(next.bundles[ID] == old.bundles[ID]);
}

#[test]
fn sparse_draft_inherits_without_copying_and_tracks_rust_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let w = folder(tmp.path());
    w.create().unwrap();
    crate::features::ui_templates::distribution::install(&w.config, None).unwrap();
    let src = w.prepare().unwrap();
    assert!(!src.join("theme.rs").exists());
    assert!(!src.join("chat/composer.rs").exists());
    let reference = src.parent().unwrap().join("default");
    for name in [
        "main.rs",
        "chat/turn.rs",
        "chat/layout.rs",
        "chat/composer.rs",
        "theme.rs",
    ] {
        assert!(reference.join(name).is_file(), "{name}");
    }
    let empty = w.signature().unwrap();
    fs::write(src.join("main.rs"), "mod station;").unwrap();
    let root = w.signature().unwrap();
    assert_ne!(root, empty);
    let helper = src.join("station.rs");
    fs::write(&helper, "// application code").unwrap();
    assert_ne!(w.signature().unwrap(), root);
    fs::remove_file(helper).unwrap();
    assert_eq!(w.signature().unwrap(), root);
    fs::remove_file(src.join("main.rs")).unwrap();
    assert_eq!(w.signature().unwrap(), empty);
    assert_eq!(
        fs::read(w.theme_source().unwrap()).unwrap(),
        fs::read(reference.join("theme.rs")).unwrap()
    );
    assert_eq!(
        fs::read(src.join("palette.rs")).unwrap(),
        fs::read(reference.join("palette.rs")).unwrap()
    );
    let initial = w.signature().unwrap();
    fs::write(src.join("theme.rs"), "// manual theme").unwrap();
    w.prepare().unwrap();
    assert_ne!(w.signature().unwrap(), initial);
    assert_eq!(
        fs::read_to_string(w.theme_source().unwrap()).unwrap(),
        "// manual theme"
    );
}
#[test]
fn sparse_draft_rejects_build_hooks_and_linked_modules() {
    let tmp = tempfile::tempdir().unwrap();
    let w = folder(tmp.path());
    w.create().unwrap();
    crate::features::ui_templates::distribution::install(&w.config, None).unwrap();
    let src = w.prepare().unwrap();
    for name in ["build.rs", "Cargo.toml", ".cargo"] {
        fs::write(src.join(name), "untrusted").unwrap();
        assert!(w.signature().is_err(), "{name}");
        fs::remove_file(src.join(name)).unwrap();
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(src.parent().unwrap().join("default"), src.join("elsewhere"))
            .unwrap();
        assert!(w.signature().is_err());
    }
}

#[test]
fn sparse_preview_inherits_default_instead_of_mixing_the_previous_packages() {
    use super::super::{official, presets};
    let mut store = TemplateStore {
        catalog: presets::catalog().unwrap(),
        ..TemplateStore::default()
    };
    let mut prefs = Preferences::default();
    prefs.experimental.left_sidebar_template = Some(("soda".into(), "soda".into()));
    prefs.experimental.workbench_template = Some("board".into());
    let selected = prefs.experimental.workbench_template.as_deref();
    let previous = store.resolve(&prefs);
    assert_ne!(previous, *builtin("computer_grid").unwrap());
    assert!(store.skin(selected).program.is_some());

    let tmp = tempfile::tempdir().unwrap();
    let workspace = folder(tmp.path());
    workspace.create().unwrap();
    workspace.prepare().unwrap();
    workspace
        .build(workspace.signature().unwrap(), &AtomicBool::new(false))
        .unwrap()
        .unwrap();
    let draft = scan(workspace.output().parent().unwrap(), &Catalog::default());
    store.catalog.bundles.extend(draft.bundles);
    store.author = Some(ID.into());
    store.studio.preview = true;
    assert_eq!(store.resolve(&prefs), *builtin("computer_grid").unwrap());
    assert_eq!(
        store.skin(selected),
        crate::features::ui_templates::official()
    );

    // A sidebar-only draft must remain visible even if the previous
    // root omitted the sidebar. A panel-only package changes neither.
    store.catalog.bundles.remove(ID);
    store
        .catalog
        .packages
        .insert(ID.into(), [("soda".into(), previous.clone())].into());
    assert_eq!(store.resolve(&prefs), previous);
    assert_eq!(store.skin(selected), official());
    store.catalog.packages.remove(ID);
    assert!(store.skin(selected).program.is_some());

    store.studio.preview = false;
    assert_eq!(store.resolve(&prefs), previous);
    assert!(store.skin(selected).program.is_some());
}

#[test]
fn authoring_two_styles_keeps_trial_output_private_until_apply() {
    let temp = tempfile::tempdir().unwrap();
    let mut w = folder(temp.path());
    let cancel = AtomicBool::new(false);
    for id in ["a-style", "b-style"] {
        w.id = id.into();
        w.create().unwrap();
        assert!(w.create().is_err());
        w.prepare().unwrap();
        let trial = w.preview(w.signature().unwrap(), &cancel).unwrap().unwrap();
        assert!(!w.output().exists());
        assert!(trial.catalog.bundles.contains_key(id));
        fs::write(w.source().join("theme.rs"), "changed").unwrap();
        assert!(w.apply(&trial, &cancel).is_err());
        assert!(!w.output().exists());
        fs::remove_file(w.source().join("theme.rs")).unwrap();
        w.apply(&trial, &cancel).unwrap();
        assert!(w.output().join("manifest.json").is_file());
    }
    assert_eq!(
        scan(w.output().parent().unwrap(), &Catalog::default())
            .bundles
            .len(),
        2
    );
    w.id = "../bad".into();
    assert!(w.create().is_err());
    assert!(w.prepare().is_err());
}

#[test]
fn blank_drafts_inherit_classic_geometry_and_default_matches_embedded_recovery() {
    let tmp = tempfile::tempdir().unwrap();
    let w = folder(tmp.path());
    w.create().unwrap();
    crate::features::ui_templates::distribution::install(&w.config, None).unwrap();
    w.prepare().unwrap();
    w.build(
        w.signature().unwrap(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap()
    .unwrap();
    let store = scan(w.output().parent().unwrap(), &Catalog::default());
    assert!(store.errors.is_empty(), "{:?}", store.errors);
    let default = crate::features::ui_templates::official();

    // The Default template inherits geometry from its visual roles.
    assert_eq!(default.root(Region::ComputerTile).paint.width_px(), None);
    let tile = default.resolve_computer_tile();
    assert_eq!((tile.edge, tile.mark), (32., 18.));
    for id in ["default", ID] {
        let fallback = &default;
        let style = &store.bundles[id];
        for skin in [&style.skin, &style.dark.as_ref().unwrap().1] {
            let actual = skin.resolve_computer_tile();
            assert_eq!((actual.edge, actual.mark), (tile.edge, tile.mark), "{id}");
            assert_eq!(skin.layouts, fallback.layouts, "{id}");
            assert_eq!(skin.activity, fallback.activity, "{id}");
            assert_eq!(skin.panels, fallback.panels, "{id}");
            assert!(skin.program.is_none());
        }
    }
}
