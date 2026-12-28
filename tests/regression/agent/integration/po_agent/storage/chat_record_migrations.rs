use super::*;
use core::prelude::v1::test;

/// Historical published schema fixtures. Every time a new schema version is
/// shipped, add its SQL text fixture here so upgrade tests validate every
/// historical database up to `LATEST_SCHEMA_VERSION`.
struct SchemaFixture {
    version: u32,
    sql: &'static str,
    expected_session_id: &'static str,
    expected_event_count: i64,
}

const PUBLISHED_FIXTURES: &[SchemaFixture] = &[
    SchemaFixture {
        version: 1,
        sql: include_str!(
            "../../../../../../agent/engine/src/agent/storage/fixtures/chat_records_v1.sql"
        ),
        expected_session_id: "fixture-v1-session-1",
        expected_event_count: 7,
    },
    SchemaFixture {
        version: 2,
        sql: include_str!(
            "../../../../../../agent/engine/src/agent/storage/fixtures/chat_records_v2.sql"
        ),
        expected_session_id: "fixture-v1-session-1",
        expected_event_count: 7,
    },
    SchemaFixture {
        version: 3,
        sql: concat!(
            include_str!(
                "../../../../../../agent/engine/src/agent/storage/fixtures/chat_records_v2.sql"
            ),
            "\n",
            include_str!(
                "../../../../../../agent/engine/src/agent/storage/fixtures/chat_records_v3.sql"
            ),
        ),
        expected_session_id: "fixture-v1-session-1",
        expected_event_count: 7,
    },
];

#[test]
fn creates_fresh_database_at_latest_with_wal_and_indexes() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("agent-runtime/chats.sqlite");

    let outcome = open_and_migrate(&db_path).unwrap();
    let OpenOutcome::ReadWrite {
        conn,
        migrated_from,
        backup_created,
    } = outcome
    else {
        panic!("expected ReadWrite on fresh db");
    };
    assert_eq!(migrated_from, Some(0));
    assert!(backup_created.is_none());

    let version: u32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, LATEST_SCHEMA_VERSION);

    let journal_mode: String = conn
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(journal_mode.to_lowercase(), "wal");

    let indexes: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'index' AND name LIKE 'idx_sessions_%' ORDER BY name",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
    assert_eq!(
        indexes,
        vec!["idx_sessions_provider_session", "idx_sessions_updated_at"]
    );
}

#[test]
fn reopening_same_version_is_a_no_op() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("chats.sqlite");

    let first = open_and_migrate(&db_path).unwrap();
    drop(first);

    let second = open_and_migrate(&db_path).unwrap();
    let OpenOutcome::ReadWrite {
        conn,
        migrated_from,
        backup_created,
    } = second
    else {
        panic!("expected ReadWrite on reopen");
    };
    assert_eq!(migrated_from, None);
    assert!(backup_created.is_none());
    let version: u32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, LATEST_SCHEMA_VERSION);
}

#[test]
fn newer_schema_version_opens_strictly_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("chats.sqlite");

    {
        let OpenOutcome::ReadWrite { conn, .. } = open_and_migrate(&db_path).unwrap() else {
            panic!("expected ReadWrite");
        };
        conn.execute(
                "INSERT INTO sessions (id, workspace_root, provider_id, title, last_state, last_sequence, created_at, updated_at)
                 VALUES ('s1', '/workspace', 'codex', 'Future chat', 'idle', 0, '2026-12-08T00:00:00Z', '2026-12-08T00:00:00Z')",
                [],
            )
            .unwrap();
        conn.pragma_update(None, "user_version", LATEST_SCHEMA_VERSION + 5)
            .unwrap();
    }

    let outcome = open_and_migrate(&db_path).unwrap();
    let OpenOutcome::ReadOnlyNewerSchema {
        conn,
        db_version,
        app_version,
    } = outcome
    else {
        panic!("expected ReadOnlyNewerSchema");
    };
    assert_eq!(db_version, LATEST_SCHEMA_VERSION + 5);
    assert_eq!(app_version, LATEST_SCHEMA_VERSION);

    // Reading still succeeds.
    let title: String = conn
        .query_row("SELECT title FROM sessions WHERE id = 's1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(title, "Future chat");

    // Writing is rejected by SQLite.
    let write_err = conn.execute("UPDATE sessions SET title = 'mutated'", []);
    assert!(
        write_err.is_err(),
        "read-only connection must reject writes"
    );
}

#[test]
fn failed_migration_rolls_back_atomically_and_leaves_pre_migration_backup() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("chats.sqlite");

    {
        let OpenOutcome::ReadWrite { conn, .. } =
            open_and_migrate_with(&db_path, &MIGRATIONS[..1]).unwrap()
        else {
            panic!("expected ReadWrite");
        };
        conn.execute(
                "INSERT INTO sessions (id, workspace_root, provider_id, title, last_state, last_sequence, created_at, updated_at)
                 VALUES ('keep-me', '/workspace', 'codex', 'Before v2', 'completed', 0, '2026-12-08T00:00:00Z', '2026-12-08T00:00:00Z')",
                [],
            )
            .unwrap();
    }

    fn failing_v2(tx: &Transaction<'_>) -> rusqlite::Result<()> {
        tx.execute("ALTER TABLE sessions ADD COLUMN extra_col TEXT", [])?;
        tx.execute("INSERT INTO nonexistent_table VALUES (1)", [])?;
        Ok(())
    }

    let broken_chain = [
        MIGRATIONS[0],
        Migration {
            version: 2,
            name: "failing_step",
            up: failing_v2,
        },
    ];

    let err = open_and_migrate_with(&db_path, &broken_chain)
        .err()
        .expect("v2 migration must fail");
    assert!(err.message.contains("v2"), "{err}");

    // Database remains at v1 with original data and no partial DDL.
    let check = Connection::open(&db_path).unwrap();
    let version: u32 = check
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1);
    let title: String = check
        .query_row("SELECT title FROM sessions WHERE id = 'keep-me'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(title, "Before v2");
    let has_extra: bool = check
        .prepare("SELECT name FROM pragma_table_info('sessions') WHERE name = 'extra_col'")
        .unwrap()
        .exists([])
        .unwrap();
    assert!(!has_extra, "rolled-back DDL must not remain");

    // Pre-migration VACUUM INTO backup exists and is a valid SQLite copy.
    let bak = backup_path(&db_path);
    assert!(bak.is_file(), "backup file must exist at {}", bak.display());
    let bak_conn = Connection::open(&bak).unwrap();
    let bak_title: String = bak_conn
        .query_row("SELECT title FROM sessions WHERE id = 'keep-me'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(bak_title, "Before v2");
}

#[test]
fn sequential_upgrades_keep_only_the_most_recent_backup() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("chats.sqlite");

    open_and_migrate_with(&db_path, &MIGRATIONS[..1]).unwrap();

    fn v2(tx: &Transaction<'_>) -> rusqlite::Result<()> {
        tx.execute("ALTER TABLE sessions ADD COLUMN v2_note TEXT", [])?;
        Ok(())
    }
    fn v3(tx: &Transaction<'_>) -> rusqlite::Result<()> {
        tx.execute("ALTER TABLE sessions ADD COLUMN v3_note TEXT", [])?;
        Ok(())
    }

    let chain_v2 = [
        MIGRATIONS[0],
        Migration {
            version: 2,
            name: "add_v2_note",
            up: v2,
        },
    ];
    let OpenOutcome::ReadWrite { backup_created, .. } =
        open_and_migrate_with(&db_path, &chain_v2).unwrap()
    else {
        panic!("expected v2 upgrade");
    };
    assert_eq!(backup_created, Some(backup_path(&db_path)));

    let chain_v3 = [
        MIGRATIONS[0],
        Migration {
            version: 2,
            name: "add_v2_note",
            up: v2,
        },
        Migration {
            version: 3,
            name: "add_v3_note",
            up: v3,
        },
    ];
    open_and_migrate_with(&db_path, &chain_v3).unwrap();

    let bak_files: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".bak"))
        .collect();
    assert_eq!(bak_files, vec!["chats.sqlite.pre-migration.bak"]);

    // Latest backup reflects v2 (the version right before v3 ran).
    let bak_conn = Connection::open(backup_path(&db_path)).unwrap();
    let bak_version: u32 = bak_conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(bak_version, 2);
}

#[test]
fn upgrades_every_published_fixture_to_latest_and_reads_all_records() {
    for fixture in PUBLISHED_FIXTURES {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir
            .path()
            .join(format!("fixture_v{}.sqlite", fixture.version));
        {
            let seed = Connection::open(&db_path).unwrap();
            seed.execute_batch(fixture.sql).unwrap();
        }

        let outcome = open_and_migrate(&db_path).unwrap();
        let OpenOutcome::ReadWrite { conn, .. } = outcome else {
            panic!("fixture v{} must open ReadWrite", fixture.version);
        };
        let version: u32 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, LATEST_SCHEMA_VERSION);

        let (title, last_seq): (String, i64) = conn
            .query_row(
                "SELECT title, last_sequence FROM sessions WHERE id = ?1",
                [fixture.expected_session_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(!title.is_empty());
        assert_eq!(last_seq, fixture.expected_event_count);

        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM events WHERE session_id = ?1",
                [fixture.expected_session_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, fixture.expected_event_count);
        drop(conn);

        // The current reader decodes every column of every published version.
        let loaded = crate::agent::application::tests_support::run_local(async {
            let store = super::super::chat_record_store::ChatRecordStore::open(db_path.clone());
            let loaded = crate::agent::application::ports::ChatRecords::load_session_with_events(
                &store,
                fixture.expected_session_id.into(),
                None,
            )
            .await
            .unwrap()
            .expect("fixture session readable");
            crate::agent::application::ports::ChatRecords::close(&store)
                .await
                .unwrap();
            loaded
        });
        assert_eq!(loaded.events.len() as i64, fixture.expected_event_count);
        assert!(loaded.session.sandboxed);
        assert_eq!(loaded.session.title_source, "custom");
        assert_eq!(
            loaded.session.source_scope_id.as_deref(),
            Some("codex-home-fixture")
        );
        assert_eq!(loaded.session.selection["selectedEffort"], "high");
    }
}

/// A published fixture is the schema that shipped: it must equal what the
/// migration chain builds at that version, so a later edit to a shipped
/// step (instead of a new step) fails here.
#[test]
fn published_fixtures_match_the_schema_the_migrations_build() {
    fn schema(conn: &Connection) -> Vec<(String, String)> {
        let mut stmt = conn
            .prepare(
                "SELECT name, sql FROM sqlite_master
                     WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%'
                     ORDER BY name",
            )
            .unwrap();
        stmt.query_map([], |row| {
            let sql: String = row.get(1)?;
            Ok((
                row.get(0)?,
                sql.split_whitespace().collect::<Vec<_>>().join(" "),
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    }
    for fixture in PUBLISHED_FIXTURES {
        let dir = tempfile::tempdir().unwrap();
        let built_path = dir.path().join("built.sqlite");
        let steps: Vec<Migration> = MIGRATIONS
            .iter()
            .copied()
            .filter(|m| m.version <= fixture.version)
            .collect();
        let OpenOutcome::ReadWrite { conn: built, .. } =
            open_and_migrate_with(&built_path, &steps).unwrap()
        else {
            panic!("expected ReadWrite");
        };
        let seeded = Connection::open(dir.path().join("fixture.sqlite")).unwrap();
        seeded.execute_batch(fixture.sql).unwrap();
        assert_eq!(
            schema(&seeded),
            schema(&built),
            "fixture v{} no longer matches migrations up to v{}",
            fixture.version,
            fixture.version
        );
    }
}

#[test]
fn directory_migrates_split_cards_once_and_preserves_the_full_history() {
    use super::super::chat_directory::sync;
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("agent-runtime");
    let path = runtime.join("chats.sqlite");
    let home = crate::platform::paths::home_dir()
        .to_string_lossy()
        .into_owned();
    let project = format!("{home}/project");
    let OpenOutcome::ReadWrite { conn, .. } =
        open_and_migrate_with(&path, &MIGRATIONS[..1]).unwrap()
    else {
        panic!()
    };
    let insert = |conn: &Connection, id: usize, root: &str| {
        conn.execute(
            "INSERT INTO sessions(id,workspace_root,provider_id,created_at,updated_at)
            VALUES (?1,?2,'codex','2026-01-01','2026-01-02')",
            rusqlite::params![format!("thread-{id}"), root],
        )
        .unwrap();
    };
    for i in 0..10 {
        insert(&conn, i, &home);
    }
    for i in 25..28 {
        insert(&conn, i, &project);
    }
    drop(conn);
    let records:Vec<_> = (10..25).map(|i| json!({"workspaceRoot":home,"sessionId":format!("thread-{i}"),"availability":"available"})).collect();
    std::fs::write(
        runtime.join("conversations.json"),
        json!({"records":records}).to_string(),
    )
    .unwrap();
    let pane = |id: usize| json!({"folder":(id>=25).then_some(&project),"saved":{"Chat":{"thread":format!("thread-{id}")}}});
    let mut cards: Vec<_> = (0..18)
        .chain(25..27)
        .map(|i| json!({"machine":"local","chats":[pane(i)]}))
        .collect();
    cards.push(json!({"machine":"local","chats":[pane(18),pane(19)]}));
    cards.push(json!({"machine":"local","chats":[{"saved":{"Terminal":{}}}, {"saved":null}]}));
    cards.push(json!({"machine":"remote:x","chats":[pane(20)]}));
    let hash = blake3::hash(b"__puppytwo_sidebar_library__").to_hex();
    let workbench = dir.path().join("workbench");
    std::fs::create_dir(&workbench).unwrap();
    let layout = workbench.join(format!("{hash}.json"));
    cards[0]["space"] = json!("group-a");
    cards[0]["chats"][0]["sent_order"] = json!(42);
    let spaces = json!([{"id":"group-a","name":"Work","machine":"local","folded":true},
                       {"id":"ignore","name":"Other","machine":"remote:x"}]);
    std::fs::write(
        &layout,
        json!({"version":3,"cards":cards,"spaces":spaces}).to_string(),
    )
    .unwrap();
    let OpenOutcome::ReadWrite {
        mut conn,
        backup_created,
        ..
    } = open_and_migrate(&path).unwrap()
    else {
        panic!()
    };
    assert!(backup_created.unwrap().is_file());
    let projects = super::super::chat_projects::sync(&mut conn, None, &[])
        .unwrap()
        .unwrap();
    assert_eq!(projects.groups, vec![("group-a".into(), "Work".into())]);
    assert_eq!(projects.rows[0].key.1, "thread-0");
    assert_eq!(projects.rows[0].group.as_deref(), Some("group-a"));
    assert!(
        super::super::chat_projects::sync(
            &mut conn,
            Some(projects.revision - 1),
            &[
                crate::agent::contract::chat_directory::ProjectEdit::Remove {
                    id: "group-a".into()
                }
            ]
        )
        .unwrap()
        .is_none()
    );
    let snapshot = sync(&mut conn, &[], 0, Some(&home)).unwrap();
    assert_eq!(snapshot.entries.len(), 25);
    assert_eq!(snapshot.entries.iter().filter(|e| e.listed).count(), 20);
    assert!(snapshot.entries.iter().all(|e| e.key.0 == home));
    let all = sync(&mut conn, &[], 0, None).unwrap();
    assert_eq!(all.entries.len(), 28);
    assert_eq!(all.entries.iter().filter(|e| e.listed).count(), 22);
    let key = (home.clone(), "thread-0".to_owned());
    let edit = [(key.clone(), false)];
    let delta = sync(&mut conn, &edit, all.revision, None).unwrap();
    assert_eq!(delta.entries.len(), 1);
    assert!(!delta.entries[0].listed);
    assert!(
        sync(&mut conn, &edit, delta.revision, None)
            .unwrap()
            .entries
            .is_empty()
    );
    std::fs::remove_file(&layout).unwrap();
    drop(conn);
    let OpenOutcome::ReadWrite { mut conn, .. } = open_and_migrate(&path).unwrap() else {
        panic!()
    };
    assert!(
        !sync(&mut conn, &[], 0, None)
            .unwrap()
            .entries
            .iter()
            .find(|e| e.key == key)
            .unwrap()
            .listed
    );
    conn.execute(
        "INSERT INTO events(session_id,sequence,schema_version,kind,emitted_at,envelope)
        VALUES ('thread-0',1,1,'user.message','now','{}')",
        [],
    )
    .unwrap();
    let restored = sync(&mut conn, &[], delta.revision, None).unwrap();
    assert!(restored.entries[0].listed);
    insert(&conn, 28, &project);
    assert!(
        sync(&mut conn, &[], restored.revision, Some(&home))
            .unwrap()
            .entries
            .is_empty()
    );
    let added = sync(&mut conn, &[], restored.revision, None).unwrap();
    assert_eq!(added.entries.len(), 1);
    assert!(added.entries[0].listed);
    conn.execute(
        "UPDATE sessions SET archived_at='today' WHERE id='thread-28'",
        [],
    )
    .unwrap();
    assert!(!sync(&mut conn, &[], added.revision, None).unwrap().entries[0].listed);
    drop(conn);
    let OpenOutcome::ReadOnlyNewerSchema { conn, .. } =
        open_and_migrate_with(&path, &MIGRATIONS[..1]).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        14
    );
    assert!(conn.execute("DELETE FROM sessions", []).is_err());
}
