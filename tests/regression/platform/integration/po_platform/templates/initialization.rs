use super::*;
use crate::platform::templates::builtin;

const SAMPLES: [&str; 4] = [
    "Formats.csv",
    "Getting Started.md",
    "How It Works.html",
    "Workspace Map.excalidraw",
];

struct Fixture {
    _root: tempfile::TempDir,
    parent: PathBuf,
    journal: PathBuf,
    guide: Plan,
}
fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let parent = crate::platform::paths::canonical_user_path(root.path())
        .unwrap()
        .join("projects");
    std::fs::create_dir(&parent).unwrap();
    Fixture {
        journal: parent.with_file_name("operations"),
        parent,
        _root: root,
        guide: builtin::getting_started("en", builtin::GETTING_STARTED_VERSION).unwrap(),
    }
}
impl Fixture {
    fn request<'a>(&'a self, name: &'a str, operation: &'a str) -> Request<'a> {
        Request {
            parent: &self.parent,
            name,
            operation_id: operation,
            plan: &self.guide,
            template: Some("builtin:puppyone.project.getting-started@2"),
            number_if_taken: false,
        }
    }
    fn restart(&self) -> Initializer {
        Initializer::new(Some(self.journal.clone()))
    }
    fn record(&self, operation: &str) -> serde_json::Value {
        let text = std::fs::read(self.journal.join(format!("{operation}.json"))).unwrap();
        serde_json::from_slice(&text).unwrap()
    }
    fn write_record(&self, operation: &str, record: &serde_json::Value) {
        std::fs::write(
            self.journal.join(format!("{operation}.json")),
            record.to_string(),
        )
        .unwrap();
    }
}
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}
fn operation() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// `coalesces retries and never rewrites an edited or deleted guide,
/// including after restart`.
#[test]
fn a_retry_gets_the_first_receipt_and_never_writes_the_guide_again() {
    let f = fixture();
    let initializer = f.restart();
    let id = operation();
    let (one, two) = std::thread::scope(|scope| {
        let first = scope.spawn(|| initializer.create(f.request("Notes", &id)));
        let second = scope.spawn(|| initializer.create(f.request("Notes", &id)));
        (first.join().unwrap(), second.join().unwrap())
    });
    let one = one.unwrap();
    assert_eq!(two.unwrap(), one);
    assert_eq!(names(&f.parent), ["Notes"]);
    assert_eq!(one.initial_open_path.as_deref(), Some("Getting Started.md"));
    let mut made = one.created_paths.clone();
    made.sort();
    assert_eq!(made, SAMPLES);
    let guide = one.path.join("Getting Started.md");
    std::fs::write(&guide, "my edits").unwrap();
    assert_eq!(initializer.create(f.request("Notes", &id)).unwrap(), one);
    assert_eq!(std::fs::read_to_string(&guide).unwrap(), "my edits");
    std::fs::remove_file(&guide).unwrap();
    assert_eq!(f.restart().create(f.request("Notes", &id)).unwrap(), one);
    assert!(!names(&one.path).contains(&"Getting Started.md".to_owned()));
    assert_eq!(names(&one.path).len(), SAMPLES.len() - 1);
    for refused in [
        initializer.create(f.request("Another", &id)),
        f.restart().create(f.request("Another", &id)),
    ] {
        let refused = refused.unwrap_err();
        assert!(refused.contains("different request"), "{refused}");
    }
    assert!(!f.parent.join("Another").exists());
}

/// `recovers a published directory with a lost acknowledgement by
/// identity`: the record still says publishing, and the folder it
/// staged is the project now.
#[test]
fn a_published_folder_with_a_lost_acknowledgement_is_recovered_by_identity() {
    let f = fixture();
    let id = operation();
    let receipt = f.restart().create(f.request("Notes", &id)).unwrap();
    let mut record = f.record(&id);
    assert_eq!(record["state"], "committed");
    record["state"] = "publishing".into();
    f.write_record(&id, &record);
    assert_eq!(
        f.restart().create(f.request("Notes", &id)).unwrap(),
        receipt
    );
    assert_eq!(names(&f.parent), ["Notes"]);
    assert_eq!(names(&receipt.path), SAMPLES);
    assert_eq!(f.record(&id)["state"], "committed");
}

/// `recovers a staged directory with a lost acknowledgement by
/// identity`: the staging folder was never renamed, so it is published.
#[test]
fn a_staged_folder_with_a_lost_acknowledgement_is_published() {
    let f = fixture();
    let id = operation();
    let receipt = f.restart().create(f.request("Notes", &id)).unwrap();
    let mut record = f.record(&id);
    record["state"] = "publishing".into();
    let staging = PathBuf::from(record["stagingPath"].as_str().unwrap());
    std::fs::rename(&receipt.path, &staging).unwrap();
    f.write_record(&id, &record);
    assert_eq!(
        f.restart().create(f.request("Notes", &id)).unwrap(),
        receipt
    );
    assert_eq!(names(&f.parent), ["Notes"]);
    assert_eq!(names(&receipt.path), SAMPLES);
}

/// `fails safely on ambiguous recovery without modifying the replacement
/// directory`: another folder took the name, and the staged one is gone.
#[test]
fn an_ambiguous_recovery_is_refused_and_touches_nothing() {
    let f = fixture();
    let id = operation();
    let receipt = f.restart().create(f.request("Notes", &id)).unwrap();
    let mut record = f.record(&id);
    record["state"] = "publishing".into();
    std::fs::rename(&receipt.path, f.parent.join("Moved")).unwrap();
    std::fs::create_dir(&receipt.path).unwrap();
    std::fs::write(receipt.path.join("keep"), "user data").unwrap();
    f.write_record(&id, &record);
    let refused = f.restart().create(f.request("Notes", &id)).unwrap_err();
    assert!(refused.contains("safely recovered"), "{refused}");
    assert_eq!(
        std::fs::read_to_string(receipt.path.join("keep")).unwrap(),
        "user data"
    );
    assert_eq!(names(&receipt.path), ["keep"]);
    assert_eq!(names(&f.parent), ["Moved", "Notes"]);
    // A journal that is not one is refused before anything is written.
    f.write_record(&id, &serde_json::json!("not a record"));
    let refused = f.restart().create(f.request("Notes", &id)).unwrap_err();
    assert!(
        refused.contains("Invalid initialization journal"),
        "{refused}"
    );
    let refused = f
        .restart()
        .create(f.request("Fresh", "not-an-id"))
        .unwrap_err();
    assert!(refused.contains("operation ID"), "{refused}");
    assert!(!f.parent.join("Fresh").exists());
}

/// `project-entry-service`: `gives a retry the name its first attempt
/// chose` — its own folder now makes "CRM" look taken, yet the retry
/// lands on "CRM", not "CRM 2".
#[test]
fn a_numbered_retry_lands_on_the_name_its_first_attempt_chose() {
    let f = fixture();
    let initializer = Initializer::new(None);
    let blank = Plan::default();
    let id = operation();
    let request = || Request {
        parent: &f.parent,
        name: "CRM",
        operation_id: &id,
        plan: &blank,
        template: None,
        number_if_taken: true,
    };
    let first = initializer.create(request()).unwrap();
    assert_eq!(
        (first.name.as_str(), first.template.as_ref()),
        ("CRM", None)
    );
    let retry = initializer.create(request()).unwrap();
    assert_eq!((retry.name, retry.path), (first.name, first.path));
    assert_eq!(names(&f.parent), ["CRM"]);
    // Another operation is numbered past it.
    let other = operation();
    let next = initializer
        .create(Request {
            operation_id: &other,
            ..request()
        })
        .unwrap();
    assert_eq!(next.name, "CRM 2");
}
