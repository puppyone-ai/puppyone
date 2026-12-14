use super::*;
use core::prelude::v1::test;

fn file_row(path: &str) -> crate::model::Row {
    crate::model::Row {
        path: PathBuf::from(path),
        name: path.rsplit('/').next().unwrap_or(path).into(),
        folder: false,
        expanded: false,
        depth: path.matches('/').count(),
        display: path.into(),
        extension: path.rsplit('.').next().map(str::to_owned),
        error: None,
        status: false,
    }
}

#[test]
fn cloud_resolver_returns_clean_workspace_relative_paths() {
    let rows = vec![file_row("Archived/H.md"), file_row("notes.md")];
    // Direct workspace-relative path (matches tooltip in Cloud Chat screenshot).
    assert_eq!(
        resolve_cloud_agent_file_relative("Archived/H.md", &rows),
        Some(PathBuf::from("Archived/H.md"))
    );
    // Bare basename resolves via loaded Cloud Explorer tree.
    assert_eq!(
        resolve_cloud_agent_file_relative("H.md", &rows),
        Some(PathBuf::from("Archived/H.md"))
    );
    // Remote Linux container absolute path strips mount prefix cleanly.
    assert_eq!(
        resolve_cloud_agent_file_relative("/workspace/Archived/H.md", &rows),
        Some(PathBuf::from("Archived/H.md"))
    );
    assert_eq!(
        resolve_cloud_agent_file_relative("/home/dev/myrepo/Archived/H.md", &rows),
        Some(PathBuf::from("Archived/H.md"))
    );
    // Path traversal is rejected.
    assert_eq!(
        resolve_cloud_agent_file_relative("../secret.txt", &rows),
        None
    );
}

#[test]
fn local_resolver_returns_workspace_relative_paths_including_nested_subdirs() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("puppy-one-rust/src/ui");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("motion.rs"), "// hi").unwrap();

    // Nested monorepo path resolves to workspace-relative path (not absolute!).
    let rel = resolve_local_agent_file_relative(dir.path(), "src/ui/motion.rs").unwrap();
    assert!(!rel.is_absolute());
    assert_eq!(rel, PathBuf::from("puppy-one-rust/src/ui/motion.rs"));

    // Basename BFS also returns workspace-relative path.
    let by_name = resolve_local_agent_file_relative(dir.path(), "motion.rs").unwrap();
    assert!(!by_name.is_absolute());
    assert_eq!(by_name, PathBuf::from("puppy-one-rust/src/ui/motion.rs"));

    // Absolute path inside workspace strips workspace root cleanly.
    let abs_inside = nested.join("motion.rs").to_string_lossy().into_owned();
    let stripped = resolve_local_agent_file_relative(dir.path(), &abs_inside).unwrap();
    assert!(!stripped.is_absolute());
    assert_eq!(stripped, PathBuf::from("puppy-one-rust/src/ui/motion.rs"));
}
