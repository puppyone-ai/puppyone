use super::*;
use core::prelude::v1::test;

#[test]
fn exclusive_publication_has_one_winner_even_for_two_empty_directories() {
    let parent = tempfile::tempdir().unwrap();
    let target = parent.path().join("target");
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(3));
    let mut attempts = Vec::new();
    for name in ["first", "second"] {
        let staging = parent.path().join(name);
        std::fs::create_dir(&staging).unwrap();
        let target = target.clone();
        let ready = barrier.clone();
        attempts.push(std::thread::spawn(move || {
            ready.wait();
            let result = publish(&staging, &target);
            (staging, result)
        }));
    }
    barrier.wait();
    let results: Vec<_> = attempts.into_iter().map(|a| a.join().unwrap()).collect();
    assert_eq!(
        results.iter().filter(|(_, result)| result.is_ok()).count(),
        1
    );
    for (staging, result) in results {
        match result {
            Ok(()) => assert!(!staging.exists()),
            Err(error) => {
                assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
                assert!(staging.is_dir(), "the losing caller retains its staging");
            }
        }
    }
    assert!(target.is_dir());
    assert_eq!(std::fs::read_dir(parent.path()).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn publication_rejects_linked_staging_and_preserves_files_and_dangling_targets() {
    let parent = tempfile::tempdir().unwrap();
    let staging = parent.path().join("staging");
    std::fs::create_dir(&staging).unwrap();
    let target = parent.path().join("target");
    std::fs::write(&target, "keep").unwrap();
    assert!(publish(&staging, &target).is_err());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
    std::fs::remove_file(&target).unwrap();
    let absent = parent.path().join("absent");
    std::os::unix::fs::symlink(&absent, &target).unwrap();
    assert!(publish(&staging, &target).is_err());
    assert_eq!(std::fs::read_link(&target).unwrap(), absent);
    let linked = parent.path().join("linked");
    std::os::unix::fs::symlink(&staging, &linked).unwrap();
    assert_eq!(
        publish(&linked, &absent).unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
    assert!(staging.is_dir());
    assert!(!absent.exists());
    let other = tempfile::tempdir().unwrap();
    assert_eq!(
        publish(&staging, &other.path().join("target"))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::InvalidInput
    );
}

fn plan(files: &[(&str, &str)], open: Option<&str>) -> Plan {
    Plan {
        files: files
            .iter()
            .map(|(p, c)| (p.to_string(), c.as_bytes().to_vec()))
            .collect(),
        initial_open: open.map(str::to_owned),
    }
}

#[test]
fn a_plan_holds_portable_paths_without_conflicts() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path();
    assert!(validate(&plan(&[("a.md", "x"), ("docs/b.md", "y")], Some("a.md"))).is_ok());
    for bad in [
        "../x.md",
        "/x.md",
        "a//b",
        "a\\b",
        "con.md",
        "a/trailing.",
        "x:y",
        // `project-initialization`'s unsafe outputs.
        "../outside",
        "a/../b",
        "a:",
        "NUL.txt",
        "a. ",
        "a/CON",
        "a\0b",
    ] {
        let error = materialize(parent, "Notes", &plan(&[(bad, "no")], None)).unwrap_err();
        assert!(error.to_lowercase().contains("invalid"), "{bad}: {error}");
    }
    assert_eq!(
        std::fs::read_dir(parent).unwrap().count(),
        0,
        "nothing written"
    );
    let refused = |files: &[(&str, &str)], open: Option<&str>, reason: &str| {
        let error = validate(&plan(files, open)).unwrap_err();
        assert!(error.to_lowercase().contains(reason), "{files:?}: {error}");
    };
    // Case-folded and canonically equivalent names, a file where a
    // folder must be, folders differing in case.
    for files in [
        [("A.md", "a"), ("a.md", "b")],
        [("a", "a"), ("a/b", "b")],
        [("docs", ""), ("docs/b.md", "")],
        [("\u{e9}.md", "a"), ("e\u{301}.md", "b")],
        [("A/b", "a"), ("a/c", "b")],
        [("Docs/a.md", ""), ("docs/b.md", "")],
    ] {
        refused(&files, None, "conflict");
    }
    // The file to open must be one it writes.
    refused(&[("a.md", "")], Some("b.md"), "opening document");
    refused(
        &[("a.md", "")],
        Some("https://example.com"),
        "opening document",
    );
    // Counts and bytes are bounded.
    let many: Vec<(String, &str)> = (0..=MAX_FILES).map(|n| (format!("{n}.md"), "")).collect();
    let many: Vec<(&str, &str)> = many.iter().map(|(p, c)| (p.as_str(), *c)).collect();
    refused(&many, None, "count");
    let big = "x".repeat(MAX_BYTES + 1);
    refused(&[("big", big.as_str())], None, "budget");
    let (folders, _) = validate(&plan(&[("x/y/z.md", ""), ("x/a.md", "")], None)).unwrap();
    assert_eq!(folders, vec!["x", "x/y"]);
}

#[test]
fn a_project_appears_whole_and_never_merges() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path();
    let made = materialize(
        parent,
        "Notes",
        &plan(&[("Getting Started.md", "# Hi"), ("a/b.md", "b")], None),
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(made.join("a/b.md")).unwrap(), "b");
    // An existing folder is never written into, and nothing is left behind.
    let error = materialize(parent, "Notes", &plan(&[("x.md", "")], None)).unwrap_err();
    assert!(error.contains("already exists"), "{error}");
    assert!(!made.join("x.md").exists());
    let leftovers = std::fs::read_dir(parent)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".puppyone-template-")
        })
        .count();
    assert_eq!(leftovers, 0);
    // An empty folder is not replaced either.
    std::fs::create_dir(parent.join("Empty")).unwrap();
    assert!(materialize(parent, "Empty", &plan(&[], None)).is_err());
    // Numbering picks a name no folder has yet.
    assert_eq!(free_name(parent, "Notes").unwrap(), "Notes 2");
    assert_eq!(free_name(parent, "Fresh").unwrap(), "Fresh");
}

/// Another process makes the project's folder after the files are
/// staged: even an empty one is not replaced, and the staging goes.
#[test]
fn a_folder_made_just_before_publication_is_never_replaced() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path();
    let target = parent.join("Notes");
    let error = materialize_while(
        parent,
        "Notes",
        &plan(
            &[("Getting Started.md", "hello")],
            Some("Getting Started.md"),
        ),
        || {
            assert!(!target.exists());
            std::fs::create_dir(&target).unwrap();
            Ok(())
        },
    )
    .unwrap_err();
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
    let names: Vec<_> = std::fs::read_dir(parent)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["Notes"]);
}

/// A failure after staging, or a publisher that cannot refuse to
/// replace, removes only the staging and publishes nothing.
#[test]
fn a_failure_cleans_only_its_staging_and_never_publishes_part_of_a_project() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path();
    std::fs::write(parent.join("keep.txt"), "keep").unwrap();
    let files = plan(&[("a", "a"), ("b", "b")], None);
    let error = materialize_while(parent, "Notes", &files, || Err("disk full".into()));
    assert_eq!(error, Err("disk full".into()));
    let error = materialize_with(
        parent,
        "Notes",
        &files,
        |_| Ok(()),
        |_, _| Err(std::io::Error::other("unsupported filesystem")),
    );
    assert_eq!(error, Err("unsupported filesystem".into()));
    let names: Vec<_> = std::fs::read_dir(parent)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["keep.txt"]);
    assert_eq!(
        std::fs::read_to_string(parent.join("keep.txt")).unwrap(),
        "keep"
    );
}

/// `cancels publication when the user changes account during
/// materialization`: the check runs once every file is written, and a
/// refusal publishes nothing and leaves nothing behind.
#[test]
fn a_refused_publication_leaves_nothing_behind() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path();
    let files = plan(&[("README.md", "# Hi"), ("a/b.md", "b")], None);
    let error = materialize_while(parent, "CRM", &files, || {
        let staged: Vec<_> = std::fs::read_dir(parent)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(staged.len(), 1);
        assert_eq!(
            std::fs::read_to_string(staged[0].join("a/b.md")).unwrap(),
            "b"
        );
        Err("Sign in again.".into())
    })
    .unwrap_err();
    assert_eq!(error, "Sign in again.");
    assert_eq!(std::fs::read_dir(parent).unwrap().count(), 0);
    let made = materialize_while(parent, "CRM", &files, || Ok(())).unwrap();
    assert_eq!(made, parent.join("CRM"));
    assert!(made.join("README.md").is_file());
}

/// `createProject`: one empty folder under a trimmed name; a taken name
/// is numbered only when asked (`numberIfTaken`, as the Agent start
/// does), past folders and files alike, within the name limit.
#[test]
fn a_blank_project_is_one_empty_folder_numbered_past_taken_names() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path();
    let blank = Plan::default();
    let name = require_project_name("  Notes  ").unwrap();
    let made = materialize(parent, name, &blank).unwrap();
    assert_eq!(made, parent.join("Notes"));
    assert_eq!(std::fs::read_dir(&made).unwrap().count(), 0);
    let error = materialize(parent, "Notes", &blank).unwrap_err();
    assert!(error.contains("already exists"), "{error}");
    let numbered = |name: &str| {
        let free = free_name(parent, name).unwrap();
        materialize(parent, &free, &blank).unwrap();
        free
    };
    assert_eq!(numbered("CRM"), "CRM");
    std::fs::write(parent.join("CRM/mine.md"), "my notes").unwrap();
    assert_eq!(numbered("CRM"), "CRM 2");
    std::fs::write(parent.join("CRM 3"), "a file, not a folder").unwrap();
    assert_eq!(numbered("CRM"), "CRM 4");
    assert_eq!(
        std::fs::read_to_string(parent.join("CRM/mine.md")).unwrap(),
        "my notes"
    );
    let long = "n".repeat(NAME_MAX);
    assert_eq!(numbered(&long), long);
    assert_eq!(numbered(&long), format!("{} 2", "n".repeat(NAME_MAX - 2)));
}

#[test]
fn a_template_name_becomes_a_folder_name() {
    assert_eq!(
        project_name_from("  Weekly: plan / notes.. "),
        "Weekly plan notes"
    );
    assert_eq!(project_name_from("a\u{0}b"), "a b");
    assert_eq!(
        project_name_from(&"x".repeat(200)).chars().count(),
        NAME_MAX
    );
    assert!(require_project_name("COM1").is_err());
    assert!(require_project_name("Notes").is_ok());
}
