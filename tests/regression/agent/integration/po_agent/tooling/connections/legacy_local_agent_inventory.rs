use super::*;
#[test]
fn catalog_is_alphabetical_and_built_in_comes_last() {
    let labels: Vec<_> = local_agents().iter().map(|a| a.label).collect();
    let mut sorted = labels.clone();
    sorted.sort_by_key(|l| l.to_lowercase());
    assert_eq!(labels, sorted);
    let found = discover_from(|_| Ok(None)).installations;
    assert_eq!(found.last().unwrap().id, BUILT_IN_AGENT_ID);
    assert_eq!(found.last().unwrap().label, "Built-in Agent");
}
#[cfg(unix)]
#[test]
fn executable_probe_distinguishes_absence_permissions_and_metadata_errors() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("agent");
    assert!(!executable(&file).unwrap());
    assert!(!executable(dir.path()).unwrap());
    std::fs::write(&file, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!executable(&file).unwrap());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(executable(&file).unwrap());
    let cycle = dir.path().join("cycle");
    symlink(&cycle, &cycle).unwrap();
    assert!(
        executable(&cycle).is_err(),
        "a metadata error is not proof of absence"
    );
}
