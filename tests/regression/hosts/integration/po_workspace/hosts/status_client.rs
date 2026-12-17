use super::*;

#[test]
fn next_status_generation_increments_monotonically_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(next_status_generation(dir.path()), 1);
    assert_eq!(next_status_generation(dir.path()), 2);
    assert_eq!(next_status_generation(dir.path()), 3);
}
