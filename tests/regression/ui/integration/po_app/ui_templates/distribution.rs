use super::*;
use crate::features::ui_templates::{Catalog, TemplateStore, watch};

#[test]
fn clean_install_is_a_data_only_catalog_with_an_editable_default() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    install(root, None).unwrap();
    let ids = names(&root.join("styles"));
    assert_eq!(
        ids,
        TemplateStore::bundled_ids().map(str::to_owned).collect()
    );
    assert_eq!(ids.len(), 12);
    assert!(root.join("styles/default/main.rs").is_file());
    assert!(root.join("styles/board/chat/activity.rs").is_file());
    let catalog = watch::Revision::default()
        .refresh(&root.join("ui-templates"), &Catalog::default())
        .unwrap()
        .unwrap();
    assert!(catalog.errors.is_empty(), "{:?}", catalog.errors);
    assert_eq!(catalog.bundles.len(), ids.len());
    assert_eq!(catalog.packages["default"].len(), 5);
    let store = TemplateStore {
        catalog,
        ..Default::default()
    };
    assert_eq!(store.workbench_choice(None), Some("default"));
    assert_eq!(store.workbench_choice(Some("official")), None);
    assert!(store.skin(None).preview.is_some());
    assert!(store.skin(Some("official")).preview.is_none());
    assert_eq!(
        store.resolve(&Default::default()),
        *super::super::builtin("computer_grid").unwrap()
    );
}

#[test]
fn upgrades_preserve_edits_and_deletions_and_restore_keeps_a_backup() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    setup(root).unwrap();
    let mut data = seeds().unwrap().remove("paper").unwrap();
    let path = root.join("styles/paper/theme.rs");
    seed(root, "paper", &data, false).unwrap();
    data.source.insert("theme.rs".into(), b"upgrade".to_vec());
    seed(root, "paper", &data, false).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"upgrade");
    fs::write(&path, b"my edits").unwrap();
    data.source
        .insert("theme.rs".into(), b"new release".to_vec());
    seed(root, "paper", &data, false).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"my edits");
    restore(root, "paper").unwrap();
    assert!(
        fs::read_dir(root.join("backups"))
            .unwrap()
            .flatten()
            .any(|e| fs::read(e.path().join("styles/theme.rs")).is_ok_and(|v| v == b"my edits"))
    );
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
    install(root, None).unwrap();
    assert!(!path.exists());
    assert!(restore(root, "../paper").is_err());
    restore(root, "paper").unwrap();
    assert!(path.is_file());
}

#[test]
fn migration_is_copy_only_and_imports_the_old_workspace_once() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Appearance");
    let old = temp.path().join("legacy");
    let src = old.join("templates/my-template");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("theme.rs"), "colors").unwrap();
    fs::create_dir_all(old.join("ui-templates/other")).unwrap();
    fs::write(old.join("ui-templates/other/manifest.json"), "data").unwrap();
    fs::create_dir_all(root.join("styles/soda")).unwrap();
    fs::write(root.join("styles/soda/theme.rs"), "personal").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&src, old.join("templates/linked")).unwrap();
    install(&root, Some(&old)).unwrap();
    assert_eq!(
        fs::read(root.join("styles/soda/theme.rs")).unwrap(),
        b"personal"
    );
    assert!(root.join("ui-templates/other/manifest.json").exists());
    assert!(!root.join("styles/linked").exists());
    let migrated = root.join("styles/my-template/theme.rs");
    assert_eq!(fs::read(&migrated).unwrap(), b"colors");
    fs::remove_file(&migrated).unwrap();
    install(&root, Some(&old)).unwrap();
    assert!(!migrated.exists());
    assert!(src.join("theme.rs").is_file());
}
