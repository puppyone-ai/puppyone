use super::*;
fn binding(ws: &Workspace, path: &str, slot: u64) -> Binding {
    Binding {
        slot,
        path: path.into(),
        document: Some(ws.read(Path::new(path)).unwrap()),
    }
}
#[test]
fn directory_move_rebinds_all_descendants_and_keeps_editing_ids() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("from")).unwrap();
    std::fs::create_dir(root.path().join("to")).unwrap();
    for name in ["a.md", "b.csv"] {
        std::fs::write(root.path().join("from").join(name), name).unwrap();
    }
    let ws = Workspace::open(root.path()).unwrap();
    let bindings = vec![binding(&ws, "from/a.md", 1), binding(&ws, "from/b.csv", 2)];
    let result = execute(
        ws.clone(),
        &Operation::Move(vec!["from".into()], "to".into()),
        &bindings,
        None,
    );
    assert!(!result.uncertain && result.outcome.error.is_none());
    assert_eq!(result.updates.len(), 2);
    for update in result.updates {
        let Update::Document(id, document) = update else {
            panic!("text binding")
        };
        assert_eq!(
            document.id,
            bindings[id as usize - 1].document.as_ref().unwrap().id
        );
        assert!(document.relative.starts_with("to/from"));
        ws.save(&document, "after move").unwrap();
        assert_eq!(ws.read(&document.relative).unwrap().text, "after move");
    }
    assert!(!root.path().join("from").exists());
}
/// `rebases and closes a folder's complete editor subtree`: deleting a
/// folder removes every document under it, nested ones included, and
/// none beside it (a sibling whose name starts the same included).
#[test]
fn deleting_a_folder_removes_its_whole_document_subtree_only() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("docs/nested")).unwrap();
    std::fs::create_dir(root.path().join("docs2")).unwrap();
    for name in ["docs/a.md", "docs/nested/b.md", "docs2/c.md", "other.md"] {
        std::fs::write(root.path().join(name), name).unwrap();
    }
    let ws = Workspace::open(root.path()).unwrap();
    let bindings = vec![
        binding(&ws, "docs/a.md", 1),
        binding(&ws, "docs/nested/b.md", 2),
        binding(&ws, "docs2/c.md", 3),
        binding(&ws, "other.md", 4),
    ];
    let result = execute(
        ws.clone(),
        &Operation::Delete(vec!["docs".into()]),
        &bindings,
        None,
    );
    assert!(!result.uncertain && result.outcome.error.is_none());
    let removed: Vec<u64> = result
        .updates
        .iter()
        .map(|update| match update {
            Update::Removed(slot) => *slot,
            _ => panic!("a removal, not a rebinding"),
        })
        .collect();
    assert_eq!(removed, [1, 2]);
    assert!(root.path().join("docs2/c.md").exists());
}
#[test]
fn lost_rename_receipt_is_reconciled_without_replaying_the_mutation() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("old.md"), "retained").unwrap();
    let ws = Workspace::open(root.path()).unwrap();
    let bindings = vec![binding(&ws, "old.md", 1)];
    ws.rename_entry(Path::new("old.md"), "new.md").unwrap();
    let receipt = Receipt {
        mutations: vec![Mutation {
            from: "old.md".into(),
            to: Some("new.md".into()),
            state: State::Unknown("lost response".into()),
        }],
        ..Default::default()
    };
    let result = execute(
        ws,
        &Operation::Rename {
            path: "old.md".into(),
            name: "new.md".into(),
        },
        &bindings,
        Some(receipt),
    );
    assert!(!result.uncertain && result.outcome.error.is_none());
    assert!(matches!(&result.updates[0], Update::Document(1, doc) if doc.text == "retained"));
}
#[test]
fn mismatching_destination_keeps_the_receipt_for_later_reconciliation() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("old.md"), "retained").unwrap();
    let ws = Workspace::open(root.path()).unwrap();
    let bindings = vec![binding(&ws, "old.md", 1)];
    ws.rename_entry(Path::new("old.md"), "new.md").unwrap();
    std::fs::write(root.path().join("new.md"), "external").unwrap();
    let receipt = Receipt {
        mutations: vec![Mutation {
            from: "old.md".into(),
            to: Some("new.md".into()),
            state: State::Applied,
        }],
        ..Default::default()
    };
    let op = Operation::Rename {
        path: "old.md".into(),
        name: "new.md".into(),
    };
    let result = execute(ws.clone(), &op, &bindings, Some(receipt));
    assert!(result.uncertain && result.updates.is_empty());
    assert_eq!(
        std::fs::read_to_string(root.path().join("new.md")).unwrap(),
        "external"
    );
    std::fs::write(root.path().join("new.md"), "retained").unwrap();
    let result = execute(ws, &op, &bindings, Some(result.receipt));
    assert!(!result.uncertain && result.updates.len() == 1);
}
#[test]
fn failed_delete_reconciliation_releases_the_unchanged_source() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("keep.md"), "kept").unwrap();
    let ws = Workspace::open(root.path()).unwrap();
    let bindings = vec![binding(&ws, "keep.md", 1)];
    let receipt = Receipt {
        mutations: vec![Mutation {
            from: "keep.md".into(),
            to: None,
            state: State::Unknown("transport failed".into()),
        }],
        ..Default::default()
    };
    let result = execute(
        ws,
        &Operation::Delete(vec!["keep.md".into()]),
        &bindings,
        Some(receipt),
    );
    assert!(!result.uncertain && result.outcome.error.is_some());
    assert!(result.updates.is_empty());
    assert_eq!(
        std::fs::read_to_string(root.path().join("keep.md")).unwrap(),
        "kept"
    );
}
