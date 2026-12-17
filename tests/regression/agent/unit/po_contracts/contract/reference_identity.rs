use super::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn workspace_paths_stay_relative() {
    let norm = |v: &str| normalize_agent_workspace_relative_path(Some(&json!(v)));
    assert_eq!(norm("docs/./a.md").as_deref(), Some("docs/a.md"));
    assert_eq!(norm("docs\\a.md").as_deref(), Some("docs/a.md"));
    assert_eq!(norm("./").as_deref(), Some("."));
    assert_eq!(norm("../a"), None);
    assert_eq!(norm("/a"), None);
    assert_eq!(norm("C:a"), None);
    assert_eq!(norm("a\u{1}b"), None);
}

#[test]
fn mention_labels_name_the_entry() {
    let reference = json!({"kind": "workspace-entry", "relativePath": "docs/a.md", "displayName": "a.md", "workspaceName": "Other"});
    assert_eq!(
        agent_reference_mention_text(&reference),
        "@docs/a.md · Other"
    );
    let root = json!({"kind": "workspace-entry", "relativePath": ".", "displayName": "Project"});
    assert_eq!(agent_reference_mention_label(&root), "Project");
    assert_eq!(
        agent_reference_mention_label(&json!({"name": " \u{1}"})),
        "file"
    );
}
