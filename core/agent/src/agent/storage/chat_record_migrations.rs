//! Ordered schema migrations for `<user_data>/agent-runtime/chats.sqlite`.
//!
//! Rules (ADR-026 / `chat-records.md` §7):
//! - `PRAGMA user_version` tracks the applied schema version.
//! - Each published migration step is immutable and executes inside its own
//!   immediate transaction so a mid-step failure rolls back cleanly without
//!   advancing `user_version`.
//! - Before upgrading an existing database, `VACUUM INTO` writes a snapshot
//!   backup, retaining only the latest backup file.
//! - A database whose `user_version` is newer than this binary is opened
//!   strictly read-only so an older binary never mutates a newer schema.
use crate::rusqlite::{self, Connection, OpenFlags, Transaction, TransactionBehavior};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Busy timeout for SQLite readers and writers sharing WAL mode.
pub const BUSY_TIMEOUT_MS: u64 = 5_000;

/// Latest schema version supported by this build.
pub const LATEST_SCHEMA_VERSION: u32 = 1;

/// One immutable forward migration step.
#[derive(Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub up: fn(&Transaction<'_>) -> rusqlite::Result<()>,
}

/// Ordered published migrations. Never modify an existing entry; append a new
/// version instead.
pub const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "initial_sessions_and_events",
    up: migrate_v1,
}];

fn migrate_v1(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE sessions (
            id TEXT PRIMARY KEY NOT NULL,
            workspace_root TEXT NOT NULL,
            provider_id TEXT NOT NULL,
            provider_session_id TEXT,
            title TEXT NOT NULL DEFAULT '',
            title_source TEXT NOT NULL DEFAULT 'placeholder',
            model TEXT,
            selection TEXT NOT NULL DEFAULT '{}',
            sandboxed INTEGER NOT NULL DEFAULT 0,
            source_scope_id TEXT,
            last_state TEXT NOT NULL DEFAULT 'idle',
            last_sequence INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            archived_at TEXT,
            deleted_at TEXT
        );

        CREATE INDEX idx_sessions_updated_at
            ON sessions (updated_at DESC);

        CREATE INDEX idx_sessions_provider_session
            ON sessions (provider_id, provider_session_id);

        CREATE TABLE events (
            session_id TEXT NOT NULL,
            sequence INTEGER NOT NULL,
            schema_version INTEGER NOT NULL,
            kind TEXT NOT NULL,
            turn_id TEXT,
            item_id TEXT,
            emitted_at TEXT NOT NULL,
            envelope TEXT NOT NULL,
            PRIMARY KEY (session_id, sequence),
            FOREIGN KEY (session_id) REFERENCES sessions (id) ON DELETE CASCADE
        );",
    )
}

/// Result of opening and migrating `chats.sqlite`.
pub enum OpenOutcome {
    /// Opened read-write at the latest supported schema version.
    ReadWrite {
        conn: Connection,
        migrated_from: Option<u32>,
        backup_created: Option<PathBuf>,
    },
    /// Database was created by a newer PuppyOne version; opened read-only.
    ReadOnlyNewerSchema {
        conn: Connection,
        db_version: u32,
        app_version: u32,
    },
}

/// Error returned while opening, validating, backing up, or migrating `chats.sqlite`.
#[derive(Debug)]
pub struct MigrationError {
    pub message: String,
}

impl std::fmt::Display for MigrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MigrationError {}

impl From<rusqlite::Error> for MigrationError {
    fn from(error: rusqlite::Error) -> Self {
        Self {
            message: error.to_string(),
        }
    }
}

impl From<std::io::Error> for MigrationError {
    fn from(error: std::io::Error) -> Self {
        Self {
            message: error.to_string(),
        }
    }
}

/// Deterministic location of the single retained pre-migration backup for `db_path`.
pub fn backup_path(db_path: &Path) -> PathBuf {
    let mut name = db_path.as_os_str().to_owned();
    name.push(".pre-migration.bak");
    PathBuf::from(name)
}

/// Opens `path`, configures WAL mode and `busy_timeout`, and runs any pending
/// migrations from [`MIGRATIONS`].
pub fn open_and_migrate(path: &Path) -> Result<OpenOutcome, MigrationError> {
    open_and_migrate_with(path, MIGRATIONS)
}

/// Opens `path` and applies `migrations` (exposed for deterministic migration
/// failure/upgrade tests).
pub fn open_and_migrate_with(
    path: &Path,
    migrations: &[Migration],
) -> Result<OpenOutcome, MigrationError> {
    validate_migration_chain(migrations)?;
    let latest_version = migrations.last().map_or(0, |m| m.version);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        crate::platform::fs::create_private_dir_all(parent)?;
    }

    let existed_non_empty = std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0);
    let mut conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;

    // Reading `user_version` and `sqlite_master` immediately fails on corrupted
    // or non-SQLite files before any write is attempted.
    let db_version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let existing_objects: i64 =
        conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |row| row.get(0))?;

    if db_version > latest_version {
        drop(conn);
        let ro_conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        ro_conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        ro_conn.execute_batch("PRAGMA query_only = ON;")?;
        return Ok(OpenOutcome::ReadOnlyNewerSchema {
            conn: ro_conn,
            db_version,
            app_version: latest_version,
        });
    }

    configure_read_write_pragmas(&conn)?;

    let pending: Vec<&Migration> = migrations
        .iter()
        .filter(|migration| migration.version > db_version)
        .collect();
    if pending.is_empty() {
        return Ok(OpenOutcome::ReadWrite {
            conn,
            migrated_from: None,
            backup_created: None,
        });
    }

    let backup_created = if db_version > 0 || (existed_non_empty && existing_objects > 0) {
        Some(create_pre_migration_backup(&conn, path)?)
    } else {
        None
    };

    for migration in pending {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        (migration.up)(&tx).map_err(|error| MigrationError {
            message: format!(
                "chat records migration v{} ({}) failed: {error}",
                migration.version, migration.name
            ),
        })?;
        tx.pragma_update(None, "user_version", migration.version)?;
        tx.commit()?;
    }

    Ok(OpenOutcome::ReadWrite {
        conn,
        migrated_from: Some(db_version),
        backup_created,
    })
}

fn validate_migration_chain(migrations: &[Migration]) -> Result<(), MigrationError> {
    let mut previous = 0u32;
    for migration in migrations {
        if migration.version != previous + 1 {
            return Err(MigrationError {
                message: format!(
                    "chat records migrations must be strictly contiguous starting at 1; expected {}, got {}",
                    previous + 1,
                    migration.version
                ),
            });
        }
        previous = migration.version;
    }
    Ok(())
}

fn configure_read_write_pragmas(conn: &Connection) -> Result<(), MigrationError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;",
    )?;
    Ok(())
}

/// Runs `VACUUM INTO` into a sibling temporary file and atomically replaces
/// the single retained backup file (`<db>.pre-migration.bak`).
fn create_pre_migration_backup(
    conn: &Connection,
    db_path: &Path,
) -> Result<PathBuf, MigrationError> {
    let target = backup_path(db_path);
    let temp = db_path.with_file_name(format!(
        ".{}.{}.bak.tmp",
        db_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("chats.sqlite"),
        uuid::Uuid::new_v4()
    ));
    let temp_str = temp.to_string_lossy().into_owned();
    let vacuum = conn.execute("VACUUM INTO ?1", [&temp_str]);
    if let Err(error) = vacuum {
        let _ = std::fs::remove_file(&temp);
        return Err(MigrationError {
            message: format!("pre-migration VACUUM INTO backup failed: {error}"),
        });
    }
    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(MigrationError {
            message: format!("pre-migration backup rename failed: {error}"),
        });
    }
    Ok(target)
}

#[cfg(test)]
mod integration_tests {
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

    const PUBLISHED_FIXTURES: &[SchemaFixture] = &[SchemaFixture {
        version: 1,
        sql: include_str!("fixtures/chat_records_v1.sql"),
        expected_session_id: "fixture-v1-session-1",
        expected_event_count: 7,
    }];

    #[test]
    fn creates_fresh_database_at_v1_with_wal_and_indexes() {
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
            let OpenOutcome::ReadWrite { conn, .. } = open_and_migrate(&db_path).unwrap() else {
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

        open_and_migrate(&db_path).unwrap();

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
                let loaded =
                    crate::agent::application::ports::ChatRecords::load_session_with_events(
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
}
