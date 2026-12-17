use super::*;
use core::prelude::v1::test;

#[test]
fn a_status_says_what_happened_and_what_helps() {
    let path = Path::new("/Volumes/Archive/Notes");
    let missing = FolderStatus {
        state: State::Missing,
        found: None,
    };
    assert!(status_message(path, &missing).contains("Notes"));
    assert!(can_locate(&missing));
    let away = FolderStatus {
        state: State::Disconnected,
        found: None,
    };
    assert!(
        !can_locate(&away),
        "a disk that is away comes back by itself"
    );
    assert_eq!(
        status_caption(&away),
        "shell.folderStatus.caption.disconnected"
    );
    let renamed = FolderStatus {
        state: State::Missing,
        found: Some("/Volumes/Archive/Notes 2026".into()),
    };
    assert!(status_message(path, &renamed).contains("Notes 2026"));
    let home = crate::platform::paths::home_dir();
    assert_eq!(place_of(&home.join("Documents/Notes")), "~/Documents");
}
