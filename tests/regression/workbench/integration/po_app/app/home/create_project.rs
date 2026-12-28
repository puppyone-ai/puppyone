use super::*;
use core::prelude::v1::test;

#[test]
fn project_names_follow_the_product_rules() {
    assert_eq!(validate_name("  My project  "), Ok("My project"));
    // Like `requireProjectName`, surrounding spaces are trimmed first.
    assert_eq!(validate_name("name "), Ok("name"));
    for bad in [
        "",
        "  ",
        ".",
        "..",
        "../escape",
        "a/b",
        "a:b",
        "trailing.",
        "CON",
        "lpt1.txt",
    ] {
        assert!(validate_name(bad).is_err(), "{bad:?}");
    }
    assert!(validate_name(&"x".repeat(121)).is_err());
    assert!(validate_name("COM0").is_ok());
}

/// `OnboardingProjectEntryDialog`: who can open it decides what is
/// offered; a retry of the same project repeats its operation.
#[test]
fn the_audience_decides_where_a_new_project_is_kept() {
    use po_client::cloud_access::organizations::OrganizationMembership;
    assert_eq!(audiences(false, 0), vec![Audience::Local]);
    assert_eq!(
        audiences(true, 2),
        vec![Audience::Local, Audience::Devices, Audience::Team]
    );
    let space = |id: &str, own, can| OrganizationMembership {
        id: id.into(),
        name: id.into(),
        is_default: own,
        can_create_projects: can,
        ..Default::default()
    };
    let teams = creatable_teams(&[
        space("me", true, true),
        space("a", false, true),
        space("b", false, false),
    ]);
    // Every space this account can add to, its own included (v0.4.4).
    assert_eq!(
        teams,
        vec![
            ("me".to_owned(), "me".to_owned()),
            ("a".to_owned(), "a".to_owned())
        ]
    );
    let mut current = None;
    let first = operation(&mut current, "a", "Notes");
    assert_eq!(operation(&mut current, "a", "Notes"), first);
    assert_ne!(operation(&mut current, "a", "Notes 2"), first);
    assert_ne!(operation(&mut current, "b", "Notes"), first);
}

/// A new project starts with Getting started v2 (its guide and three
/// samples), in the app's language, and opens on the guide; an
/// existing folder is never reused.
#[test]
fn a_new_project_starts_with_its_guide() {
    let temp = tempfile::tempdir().unwrap();
    let initializer = Initializer::new(None);
    let id = || uuid::Uuid::new_v4().to_string();
    let (created, open) =
        create_folder(&initializer, temp.path(), "Notes", "zh-Hans", &id()).unwrap();
    assert_eq!(open.as_deref(), Some("Getting Started.md"));
    let guide = std::fs::read_to_string(created.join("Getting Started.md")).unwrap();
    assert!(guide.starts_with("# "));
    let mut files: Vec<String> = std::fs::read_dir(&created)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            "Formats.csv",
            "Getting Started.md",
            "How It Works.html",
            "Workspace Map.excalidraw"
        ]
    );
    assert!(
        create_folder(&initializer, temp.path(), "Notes", "en", &id())
            .unwrap_err()
            .contains("already exists")
    );
}

mod location_tests {
    use super::*;
    use core::prelude::v1::test;
    #[test]
    fn project_destination_fixtures_are_unique_owned_and_removed_on_drop() {
        let a = ProjectLocations::new();
        let b = ProjectLocations::new();
        let first = a.default_location().unwrap();
        let second = b.default_location().unwrap();
        assert_ne!(first, second);
        assert_eq!(a.default_location().unwrap(), first);
        std::fs::write(first.join("owned.txt"), b"fixture").unwrap();
        drop(a);
        assert!(!first.exists());
        assert!(second.is_dir());
        drop(b);
        assert!(!second.exists());
    }
    #[test]
    fn unavailable_default_destinations_do_not_fall_back_to_the_real_home() {
        let mut owner = ProjectLocations::new();
        let file = owner._fixture.path().join("not-a-directory");
        std::fs::write(&file, b"keep").unwrap();
        owner.documents = Some(file.clone());
        assert!(owner.default_location().is_none());
        assert_eq!(std::fs::read(file).unwrap(), b"keep");
        owner.documents = None;
        assert!(owner.default_location().is_none());
    }
}
