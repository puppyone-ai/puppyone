use super::*;
use core::prelude::v1::test;

#[test]
fn local_place_folders_keeps_registered_entries_flat_and_includes_uncovered_current() {
    let home = PathBuf::from("/Users/test");
    let repo = PathBuf::from("/Users/test/project/puppyone-qubits");
    let sub = repo.join("puppy-one-rust");
    let downloads = PathBuf::from("/Users/test/Downloads");
    let other = PathBuf::from("/Users/test/Documents/notes");

    let folders = local_place_folders(
        vec![
            (home.clone(), "test".into()),
            (sub.clone(), "puppy-one-rust".into()),
            (repo.clone(), "puppyone-qubits".into()),
            (repo.clone(), "puppyone-qubits".into()),
            (downloads.clone(), "Downloads".into()),
        ],
        Some(&sub),
        &home,
    );
    assert_eq!(
        folders,
        vec![
            (sub.clone(), "puppy-one-rust".into()),
            (repo.clone(), "puppyone-qubits".into()),
            (downloads.clone(), "Downloads".into()),
        ],
        "registered folders stay flat without collapsing nested entries, skipping home and exact duplicates"
    );

    let with_other = local_place_folders(folders, Some(&other), &home);
    assert_eq!(with_other[0], (other, "notes".into()));
}
