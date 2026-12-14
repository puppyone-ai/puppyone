#[path = "database/vfs_tests.rs"]
mod vfs_tests;
use super::*;

fn fixture(dir: &Path) -> PathBuf {
    let path = dir.join("app.db");
    let c = Connection::open(&path).unwrap();
    c.execute_batch(
        "CREATE TABLE people(id INTEGER PRIMARY KEY, name TEXT, photo BLOB);
             INSERT INTO people(name, photo) VALUES ('Ada', x'0102'), ('Lin', NULL);
             CREATE TABLE empty(x);",
    )
    .unwrap();
    for i in 0..150 {
        c.execute("INSERT INTO people(name) VALUES (?1)", [format!("p{i}")])
            .unwrap();
    }
    drop(c);
    path
}

#[test]
fn sqlite_tables_page_read_only_and_expire_on_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture(dir.path());
    Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE VIEW names AS SELECT name FROM people;")
        .unwrap();
    let session = Session::open(&path, 1 << 30).unwrap();
    let objects = session.objects();
    let people = objects.iter().position(|o| o.name == "people").unwrap();
    let view = objects.iter().find(|o| o.name == "names").unwrap();
    assert_eq!(view.unreadable, Some(Unreadable::Kind));
    let first = session.page(people, 0, 0).unwrap();
    assert_eq!(
        first.columns[0],
        Column {
            name: "id".into(),
            native_type: "INTEGER".into(),
            primary_key: true,
        }
    );
    assert_eq!(first.rows.len(), PAGE_ROWS);
    assert!(first.has_more);
    assert_eq!(first.rows[0][1], Cell::text(CellKind::Text, "Ada"));
    assert_eq!(first.rows[0][2].kind, CellKind::Blob);
    assert_eq!(first.rows[0][2].bytes, 2);
    assert_eq!(first.rows[1][2].kind, CellKind::Null);
    let last = session.page(people, 150, 0).unwrap();
    assert_eq!(last.rows.len(), 2);
    assert!(!last.has_more);
    assert!(session.page(people, 0, 3).is_err());
    assert!(
        session
            .page(
                objects.iter().position(|o| o.name == "names").unwrap(),
                0,
                0
            )
            .is_err()
    );
    // Writing through another connection expires the read-only session.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    Connection::open(&path)
        .unwrap()
        .execute("INSERT INTO empty VALUES (1)", [])
        .unwrap();
    assert_eq!(session.page(people, 0, 0).err(), Some(Failure::Expired));
}

#[test]
fn long_values_wide_tables_and_generated_columns_follow_the_budget() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.db");
    let c = Connection::open(&path).unwrap();
    let wide: Vec<String> = (0..130).map(|i| format!("c{i}")).collect();
    c.execute_batch(&format!(
        "CREATE TABLE wide({}); CREATE TABLE gen(a, b AS (a * 2)); CREATE TABLE long(v);",
        wide.join(", ")
    ))
    .unwrap();
    c.execute("INSERT INTO long VALUES (?1)", ["x".repeat(300)])
        .unwrap();
    drop(c);
    let session = Session::open(&path, 1 << 30).unwrap();
    let reason = |name: &str| {
        session
            .objects()
            .iter()
            .find(|o| o.name == name)
            .unwrap()
            .unreadable
    };
    assert_eq!(reason("wide"), Some(Unreadable::TooManyColumns));
    assert_eq!(reason("gen"), Some(Unreadable::GeneratedOrHidden));
    let long = session
        .objects()
        .iter()
        .position(|o| o.name == "long")
        .unwrap();
    let cell = &session.page(long, 0, 0).unwrap().rows[0][0];
    assert_eq!(cell.text.chars().count(), 256);
    assert!(cell.truncated);
}

#[test]
fn signatures_sidecars_and_budgets_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture(dir.path());
    assert_eq!(Session::open(&path, 10).err(), Some(Failure::Budget));
    let mut header = std::fs::read(&path).unwrap();
    header[18] = 2;
    header[19] = 2;
    let wal_mode = dir.path().join("wal.db");
    std::fs::write(&wal_mode, &header).unwrap();
    assert_eq!(
        Session::open(&wal_mode, 1 << 30).err(),
        Some(Failure::Recovery)
    );
    std::fs::write(sidecar(&path, "-shm"), b"").unwrap();
    assert_eq!(Session::open(&path, 1 << 30).err(), Some(Failure::Recovery));
    let text = dir.path().join("notes.db");
    std::fs::write(&text, b"plain text").unwrap();
    assert_eq!(
        Session::open(&text, 1 << 30).err(),
        Some(Failure::Unsupported)
    );
    let mut duck = vec![0u8; 20];
    duck[8..12].copy_from_slice(b"DUCK");
    assert_eq!(detect(&duck), None);
    // Only a full 100-byte SQLite header is a signature.
    for head in [&b""[..], &[0; 8], b"SQLite format 3\0", b"secret data"] {
        assert_eq!(detect(head), None);
    }
    // Failures are payload-free kinds with fixed messages: no native
    // path or SQL text can reach the viewer.
    for failure in [
        Failure::Recovery,
        Failure::Unsupported,
        Failure::Expired,
        Failure::SessionExpired,
        Failure::Permission,
        Failure::Budget,
        Failure::Unavailable,
    ] {
        assert!(failure.message_key().starts_with("editor.database."));
    }
}
