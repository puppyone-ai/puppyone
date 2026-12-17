use super::*;

/// A key written is read back, private to this user, under a name that
/// cannot leave its folder; deleting it twice is fine and it is gone.
#[test]
fn keys_live_in_private_files_named_by_their_item() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("keys");
    let keys = FileKeys::new(&dir);
    assert_eq!(keys.get("device:abc").unwrap(), None);

    keys.put("../../escape", b"seed-one").unwrap();
    keys.put("../../escape", b"seed-two").unwrap();
    assert_eq!(keys.get("../../escape").unwrap(), Some(b"seed-two".to_vec()));

    let files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "no staging file is left behind");
    assert_eq!(files[0].parent().unwrap(), dir);
    let metadata = std::fs::metadata(&files[0]).unwrap();
    assert!(crate::platform::fs::is_private_metadata(&metadata));

    keys.delete("../../escape").unwrap();
    keys.delete("../../escape").unwrap();
    assert_eq!(keys.get("../../escape").unwrap(), None);
}

/// The Host service's key source opens the same folder every time.
#[test]
fn the_shared_source_reads_what_an_earlier_store_wrote() {
    let temp = tempfile::tempdir().unwrap();
    let source = FileKeys::shared(key_dir(temp.path()));
    source().put("host-device", b"seed").unwrap();
    assert_eq!(source().get("host-device").unwrap(), Some(b"seed".to_vec()));
    assert!(key_dir(temp.path()).starts_with(temp.path().join("host-service")));
}
