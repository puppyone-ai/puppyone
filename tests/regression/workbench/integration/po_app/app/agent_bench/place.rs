use super::*;
use core::prelude::v1::test;

#[test]
fn list_immediate_subdirs_sorts_skips_hidden_and_detects_nested_children() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src/app")).unwrap();
    std::fs::create_dir_all(dir.path().join("Docs")).unwrap();
    std::fs::create_dir_all(dir.path().join(".git/objects")).unwrap();
    std::fs::create_dir_all(dir.path().join("node_modules/pkg")).unwrap();
    std::fs::write(dir.path().join("README.md"), "# hi").unwrap();

    let visible = list_immediate_subdirs(dir.path(), false);
    assert_eq!(
        visible
            .iter()
            .map(|e| (e.name.as_str(), e.has_children))
            .collect::<Vec<_>>(),
        vec![("Docs", false), ("src", true)]
    );
}
