use super::*;
use core::prelude::v1::test;
#[test]
fn only_paths_inside_the_workspace_become_public() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.rs"), "").unwrap();
    std::fs::write(dir.path().join("outside.txt"), "").unwrap();
    let cwd = root.to_str().unwrap();
    let read = |p: &str| resolve(p, Access::Read, cwd, &root).map(|t| t.relative);
    assert_eq!(read("src/a.rs").as_deref(), Some("src/a.rs"));
    assert_eq!(read("./src/../src/a.rs").as_deref(), Some("src/a.rs"));
    let absolute = root.join("src/a.rs");
    assert_eq!(
        read(absolute.to_str().unwrap()).as_deref(),
        Some("src/a.rs")
    );
    assert_eq!(read("../outside.txt"), None);
    assert_eq!(read("."), None);
    // A missing file is public only when it is being written.
    assert_eq!(read("src/new.rs"), None);
    let write = resolve("src/new/deep.rs", Access::Write, cwd, &root);
    assert_eq!(write.unwrap().relative, "src/new/deep.rs");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("outside.txt"), root.join("link")).unwrap();
        assert_eq!(read("link"), None);
    }
}
