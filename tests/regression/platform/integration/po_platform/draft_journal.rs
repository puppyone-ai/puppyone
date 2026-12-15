use super::*;

fn sample_entry(
    workspace_key: &str,
    resource_key: &str,
    text: &str,
    updated_at_ms: u64,
) -> DraftEntry {
    DraftEntry {
        workspace_key: workspace_key.into(),
        resource_key: resource_key.into(),
        path: PathBuf::from(resource_key),
        baseline_hash: blake3::hash(b"baseline").to_hex().to_string(),
        draft_text: text.into(),
        reason: DraftReason::SaveFailed,
        updated_at_ms,
    }
}

#[test]
fn write_read_list_and_remove_entries_under_hashed_layout() {
    let temp = tempfile::tempdir().unwrap();
    let journal = DraftJournal::new(temp.path());
    let ws = "file:///Users/alice/project/";
    let entry_a = sample_entry(ws, "docs/a.md", "unsaved a", 200);
    let entry_b = sample_entry(ws, "docs/b.md", "unsaved b", 100);

    journal.write_entry(&entry_a).unwrap();
    journal.write_entry(&entry_b).unwrap();

    let expected_path = temp
        .path()
        .join(blake3::hash(ws.as_bytes()).to_hex().as_str())
        .join(format!(
            "{}.json",
            blake3::hash(b"docs/a.md").to_hex().as_str()
        ));
    assert!(expected_path.is_file());

    assert_eq!(
        journal.read_entry(ws, "docs/a.md").unwrap(),
        Some(entry_a.clone())
    );
    assert_eq!(journal.read_entry(ws, "docs/missing.md").unwrap(), None);

    let listed = journal.list_workspace_entries(ws).unwrap();
    assert_eq!(listed, vec![entry_b.clone(), entry_a.clone()]);

    assert!(journal.remove_entry(ws, "docs/a.md").unwrap());
    assert!(!journal.remove_entry(ws, "docs/a.md").unwrap());
    assert_eq!(journal.read_entry(ws, "docs/a.md").unwrap(), None);
    assert!(journal.remove_entry(ws, "docs/b.md").unwrap());
    assert!(
        !temp
            .path()
            .join(blake3::hash(ws.as_bytes()).to_hex().as_str())
            .exists(),
        "empty workspace bucket directory should be pruned"
    );
}

#[test]
fn lru_eviction_removes_oldest_entries_when_budget_is_exceeded() {
    let temp = tempfile::tempdir().unwrap();
    let ws = "file:///Users/alice/project/";
    let e1 = sample_entry(ws, "one.md", &"1".repeat(300), 1_000);
    let e2 = sample_entry(ws, "two.md", &"2".repeat(300), 2_000);
    let e3 = sample_entry(ws, "three.md", &"3".repeat(300), 3_000);

    let one_size = serde_json::to_vec(&e1).unwrap().len() as u64;
    // Cap holds two entries comfortably, but not three.
    let journal = DraftJournal::with_max_bytes(temp.path(), one_size * 2 + 32);

    journal.write_entry(&e1).unwrap();
    journal.write_entry(&e2).unwrap();
    assert!(journal.read_entry(ws, "one.md").unwrap().is_some());
    assert!(journal.read_entry(ws, "two.md").unwrap().is_some());

    journal.write_entry(&e3).unwrap();
    assert!(journal.total_bytes().unwrap() <= journal.max_bytes());
    assert_eq!(
        journal.read_entry(ws, "one.md").unwrap(),
        None,
        "oldest entry must be evicted first"
    );
    assert_eq!(journal.read_entry(ws, "two.md").unwrap(), Some(e2));
    assert_eq!(journal.read_entry(ws, "three.md").unwrap(), Some(e3));
}

#[test]
fn clear_hosted_entries_removes_cloud_drafts_and_keeps_local_drafts() {
    let temp = tempfile::tempdir().unwrap();
    let journal = DraftJournal::new(temp.path());
    let local_ws = "file:///Users/alice/local-repo/";
    let cloud_ws = "https://api.puppyone.ai/projects/proj-123/";

    let local_entry = sample_entry(local_ws, "local.md", "keep local", 10);
    let mut cloud_entry = sample_entry(cloud_ws, "remote.md", "hosted conflict", 20);
    cloud_entry.reason = DraftReason::ConflictPending;

    journal.write_entry(&local_entry).unwrap();
    journal.write_entry(&cloud_entry).unwrap();

    let removed = journal.clear_hosted_entries().unwrap();
    assert_eq!(removed, 1);
    assert_eq!(
        journal.read_entry(local_ws, "local.md").unwrap(),
        Some(local_entry)
    );
    assert_eq!(journal.read_entry(cloud_ws, "remote.md").unwrap(), None);
}

#[test]
fn rejects_credentials_and_tolerates_corrupt_sibling_files() {
    let temp = tempfile::tempdir().unwrap();
    let journal = DraftJournal::new(temp.path());

    for bad_ws in [
        "https://user:secret@api.puppyone.ai/projects/1/",
        "https://api.puppyone.ai/projects/1/?access_token=abc",
        "https://api.puppyone.ai/projects/1/#token=abc",
    ] {
        let entry = sample_entry(bad_ws, "a.md", "draft", 1);
        assert!(matches!(
            journal.write_entry(&entry),
            Err(DraftJournalError::CredentialRejected)
        ));
    }

    let ws = "file:///Users/alice/project/";
    let valid = sample_entry(ws, "good.md", "hello", 50);
    journal.write_entry(&valid).unwrap();
    let ws_dir = temp
        .path()
        .join(blake3::hash(ws.as_bytes()).to_hex().as_str());
    std::fs::write(ws_dir.join("corrupt.json"), b"{not valid json").unwrap();

    let listed = journal.list_workspace_entries(ws).unwrap();
    assert_eq!(listed, vec![valid]);
}
