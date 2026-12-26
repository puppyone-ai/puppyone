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
pub const LATEST_SCHEMA_VERSION: u32 = 4;

/// One immutable forward migration step.
#[derive(Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub up: fn(&Transaction<'_>) -> rusqlite::Result<()>,
}

/// Ordered published migrations. Never modify an existing entry; append a new
/// version instead.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_sessions_and_events",
        up: migrate_v1,
    },
    Migration {
        version: 2,
        name: "host_chat_directory",
        up: super::chat_directory::migrate,
    },
    Migration {
        version: 3,
        name: "host_chat_projects",
        up: super::chat_projects::migrate,
    },
    Migration {
        version: 4,
        name: "private_chat_computers",
        up: |tx| {
            tx.execute_batch(
                "CREATE TABLE chat_computers (
                scope TEXT NOT NULL,
                session_id TEXT NOT NULL,
                selection TEXT NOT NULL,
                PRIMARY KEY(scope, session_id)
            ) WITHOUT ROWID;
            CREATE TRIGGER detach_computer_after_delete AFTER DELETE ON sessions
              BEGIN DELETE FROM chat_computers WHERE session_id = OLD.id; END;
            CREATE TRIGGER detach_computer_after_soft_delete AFTER UPDATE OF deleted_at ON sessions
              WHEN NEW.deleted_at IS NOT NULL
              BEGIN DELETE FROM chat_computers WHERE session_id = NEW.id; END;",
            )
        },
    },
];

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
        // Another Server process may have upgraded the same profile while
        // we were waiting for its write lock.
        if tx.pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0))? >= migration.version
        {
            continue;
        }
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
#[path = "../../../../../tests/regression/agent/integration/po_agent/storage/chat_record_migrations.rs"]
mod integration_tests;
