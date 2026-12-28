use super::*;

#[test]
fn concurrent_server_launch_elects_one_owner_until_shutdown() {
    let root = tempfile::tempdir().unwrap();
    let first = claim_server(root.path()).unwrap().unwrap();
    assert!(claim_server(root.path()).unwrap().is_none());
    let dir = state_dir(root.path());
    let reporter = claim_reporter(&dir).unwrap().unwrap();
    assert!(claim_reporter(&dir).unwrap().is_none());
    // Simulate a concurrent fork holding a duplicate until exec. A drop
    // that relies only on closing the original would keep the role busy.
    #[cfg(unix)]
    let _inherited_reporter = reporter._lock.0.try_clone().unwrap();
    #[cfg(unix)]
    let _inherited_server = first.0.try_clone().unwrap();
    drop(reporter);
    assert!(claim_reporter(&dir).unwrap().is_some());
    let other = tempfile::tempdir().unwrap();
    assert!(claim_server(other.path()).unwrap().is_some());
    drop(first);
    assert!(claim_server(root.path()).unwrap().is_some());
}

#[test]
fn a_profile_switch_cannot_launch_two_engines_for_one_identity() {
    let root = tempfile::tempdir().unwrap();
    let legacy = root.path().join("previous");
    let current = root.path().join("current");
    let first = claim_profile(&legacy, root.path()).unwrap().unwrap();
    assert!(claim_profile(&current, root.path()).unwrap().is_none());
    // An older launcher still contends on the actual data root.
    assert!(claim_server(&legacy).unwrap().is_none());
    drop(first);
    assert!(claim_profile(&current, root.path()).unwrap().is_some());
}

#[test]
fn next_status_generation_increments_monotonically_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(claim_reporter(dir.path()).unwrap().unwrap().generation(), 1);
    assert_eq!(claim_reporter(dir.path()).unwrap().unwrap().generation(), 2);
    assert_eq!(claim_reporter(dir.path()).unwrap().unwrap().generation(), 3);
}

#[test]
fn publisher_cannot_reuse_a_generation_after_read_or_overflow_errors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("status-generation.txt");
    for value in ["corrupt".to_owned(), u64::MAX.to_string()] {
        std::fs::write(&path, &value).unwrap();
        assert!(claim_reporter(dir.path()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), value);
    }
    std::fs::write(&path, "7\n").unwrap();
    let owner = claim_reporter(dir.path()).unwrap().unwrap();
    assert_eq!(owner.generation(), 8);
    assert!(claim_reporter(dir.path()).unwrap().is_none());
    drop(owner);
    assert_eq!(claim_reporter(dir.path()).unwrap().unwrap().generation(), 9);
}
