use super::*;
use core::prelude::v1::test;
use std::path::PathBuf;

#[test]
fn project_names_and_folders_display_like_the_product() {
    let project = |name: &str, path: &str| RecentProject {
        path: PathBuf::from(path),
        name: name.into(),
        opened_at: 0,
        shared_folder_id: None,
        fs_identity: None,
    };
    assert_eq!(project_name(&project("Notes", "/a/notes")), "Notes");
    assert_eq!(project_name(&project("", "/a/notes")), "notes");
    assert_eq!(project_name(&project("/a/notes", "/a/notes")), "notes");
    assert_eq!(
        parent_for_display(Path::new("/Users/ada/project/x")),
        "~/project"
    );
    assert_eq!(parent_for_display(Path::new("/Users/ada/x")), "~");
    assert_eq!(
        parent_for_display(Path::new("/private/tmp/x")),
        "/private/tmp"
    );
    assert_eq!(compact_display_path("~/project", 1), "~/project");
    assert_eq!(
        compact_display_path("~/Documents/Work", 1),
        "~/Documents/Work"
    );
    assert_eq!(
        compact_display_path("~/Documents/Clients/2026", 1),
        "~/…/2026"
    );
    assert_eq!(
        compact_display_path("/Volumes/Disk/Clients/2026", 1),
        "/…/2026"
    );
    assert_eq!(
        compact_display_path("C:\\Users\\ada\\Clients\\2026", 1),
        "C:\\…\\2026"
    );
}

#[test]
fn modification_times_round_down_to_minutes_hours_and_days() {
    let now = SystemTime::now();
    let ago = |secs: u64| modification_time(now - Duration::from_secs(secs), now);
    assert_eq!(ago(5), "Just now");
    assert_eq!(ago(150), "2 minutes ago");
    assert_eq!(ago(3 * 3600 + 5), "3 hours ago");
    assert_eq!(ago(26 * 3600), "1 day ago");
}
