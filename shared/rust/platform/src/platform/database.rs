//! Database preview host (`electron/main/database-preview` with
//! `shared/database-preview/contract.mjs`): read-only SQLite preview, detected
//! by file signature, never repaired or written.
//!
//! SQLite base tables open through an owned provider reader and read-only VFS on a
//! worker thread; DuckDB files (`.duckdb`, `.ddb`) route to the binary
//! placeholder card (`binary-placeholder`), and non-SQLite signatures return
//! `Failure::Unsupported`. A SQLite WAL-mode header or any `-journal` / `-wal` / `-shm` sidecar needs
//! recovery by the database's own application. Objects are listed like
//! `pragma_table_list` (views and virtual tables stay listed but unreadable),
//! pages are bounded by the product budget, and a changed file expires the
//! session. Each open is a new snapshot epoch: a cursor never continues
//! across reopenings.
mod source;
mod vfs;
use rusqlite::{Connection, types::ValueRef};
use source::Guard;
pub use source::{Input, OPEN_TIMEOUT, QUERY_TIMEOUT, ReadSeek};
#[cfg(test)]
use std::path::{Path, PathBuf};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
/// Monotonic time belongs to the session owner. Injection lets lifecycle
/// acceptance advance absolute deadlines without sleeping for five minutes.
pub type Clock = Arc<dyn Fn() -> std::time::Instant + Send + Sync>;

pub const MAX_OBJECTS: usize = 512;
pub const MAX_COLUMNS: usize = 128;
pub const PAGE_ROWS: usize = 50;
pub const PAGE_COLUMNS: usize = 24;
const CELL_CHARACTERS: usize = 256;
/// A session sleeps after a minute without reads and ends after five.
pub const IDLE: Duration = Duration::from_secs(60);
pub const SESSION: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// `recovery-required`
    Recovery,
    /// `unrecognized-format`, `unsupported-version`, `unsupported-object`
    Unsupported,
    /// `stale-input`: the file changed since it was opened.
    Expired,
    /// `session-expired`: an unchanged input may be reopened once.
    SessionExpired,
    /// `permission-denied`
    Permission,
    /// `budget-exceeded` / `timeout`
    Budget,
    /// Every other host failure.
    Unavailable,
}
impl Failure {
    /// `DatabaseViewer`'s `failureDetail`.
    pub fn message_key(self) -> &'static str {
        match self {
            Self::Recovery => "editor.database.recovery",
            Self::Unsupported => "editor.database.unsupported",
            Self::Expired => "editor.database.expired",
            Self::Permission => "editor.database.permission",
            Self::Budget => "editor.database.budget",
            Self::SessionExpired | Self::Unavailable => "editor.database.unavailable",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Sqlite { wal: bool },
}
/// `detectDatabase(bytes)`: the bounded 100-byte header.
pub fn detect(head: &[u8]) -> Option<Engine> {
    if head.len() >= 100 && head.starts_with(b"SQLite format 3\0") {
        Some(Engine::Sqlite {
            wal: head[18] == 2 || head[19] == 2,
        })
    } else {
        None
    }
}
/// `DatabaseObjectUnavailableReason`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    Kind,
    TooManyColumns,
    GeneratedOrHidden,
}
impl Unreadable {
    /// `databaseObjectUnavailableMessage(reason)`.
    pub fn message_key(self) -> &'static str {
        match self {
            Self::TooManyColumns => "editor.database.objectUnavailableColumns",
            Self::GeneratedOrHidden => "editor.database.objectUnavailableGenerated",
            Self::Kind => "editor.database.objectUnavailableKind",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub name: String,
    pub unreadable: Option<Unreadable>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The declared type, `ANY` when there is none.
    pub native_type: String,
    pub primary_key: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    Null,
    Integer,
    Real,
    Text,
    Blob,
    /// A nested or non-scalar value, shown by kind.
    Complex,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub kind: CellKind,
    /// At most 256 characters; empty for NULL and BLOB.
    pub text: String,
    pub truncated: bool,
    /// A BLOB's size.
    pub bytes: u64,
}
#[cfg(test)]
impl Cell {
    pub fn text(kind: CellKind, text: &str) -> Self {
        Self {
            kind,
            text: text.into(),
            truncated: false,
            bytes: 0,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// The session that read it.
    pub epoch: u64,
    /// The first row's position.
    pub offset: usize,
    pub column_offset: usize,
    /// Every column of the object, and the ones this page shows.
    pub columns: Vec<Column>,
    pub visible: Vec<Column>,
    pub rows: Vec<Vec<Cell>>,
    pub has_more: bool,
}

static EPOCH: AtomicU64 = AtomicU64::new(1);

/// Blocking provider and engine work owns a separate thread, so a slow file
/// read cannot occupy the UI executor. Dropping the receiver discards and
/// releases its result; the view also cancels the source guard on retirement.
pub fn run<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> impl std::future::Future<Output = Result<T, Failure>> {
    let (send, receive) = async_channel::bounded(1);
    let _ = std::thread::Builder::new()
        .name("database-preview".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or(Err(Failure::Unavailable));
            let _ = send.try_send(result);
        });
    async move { receive.recv().await.unwrap_or(Err(Failure::Unavailable)) }
}

pub struct Session {
    // Declaration order matters: close SQLite before retiring its VFS source.
    connection: Connection,
    _registration: vfs::Registration,
    guard: Arc<Guard>,
    objects: Vec<Object>,
    pub epoch: u64,
}
fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
#[cfg(test)]
fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}
impl Session {
    #[cfg(test)]
    pub fn open(path: &Path, max_bytes: u64) -> Result<Self, Failure> {
        Self::open_reader(
            source::file(path)?,
            max_bytes,
            Arc::new(AtomicBool::new(false)),
        )
    }
    pub fn open_reader(
        input: Input,
        max_bytes: u64,
        cancel: Arc<AtomicBool>,
    ) -> Result<Self, Failure> {
        Self::open_reader_with_clock(
            input,
            max_bytes,
            cancel,
            Arc::new(std::time::Instant::now),
            std::time::Instant::now(),
        )
    }
    pub fn open_reader_with_clock(
        input: Input,
        max_bytes: u64,
        cancel: Arc<AtomicBool>,
        clock: Clock,
        started: std::time::Instant,
    ) -> Result<Self, Failure> {
        let guard = Guard::with_clock(&input, cancel, clock, started);
        Self::open_guarded(input, max_bytes, guard)
    }
    fn open_guarded(mut input: Input, max_bytes: u64, guard: Arc<Guard>) -> Result<Self, Failure> {
        source::admit(&mut input, max_bytes, &guard)?;
        let (connection, registration) = vfs::open(input, guard.clone())?;
        let progress = guard.clone();
        connection.progress_handler(1000, Some(move || progress.check().is_err()));
        connection
            .execute_batch(
                "PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA mmap_size=0; \
                 PRAGMA cache_size=-8192; PRAGMA temp_store=MEMORY; PRAGMA hard_heap_limit=134217728;",
            )
            .map_err(|_| guard.error(Failure::Unavailable))?;
        let mut session = Self {
            connection,
            _registration: registration,
            guard,
            objects: vec![],
            epoch: EPOCH.fetch_add(1, Ordering::Relaxed),
        };
        session.objects = session.list()?;
        session.check()?;
        Ok(session)
    }
    fn check(&self) -> Result<(), Failure> {
        self.guard.check()
    }
    /// Past the session's five minutes: reopen before reading.
    pub fn ended(&self) -> bool {
        self.remaining().is_zero()
    }
    pub fn remaining(&self) -> Duration {
        self.guard.remaining()
    }
    pub fn objects(&self) -> &[Object] {
        &self.objects
    }
    /// `pragma_table_list` of `main`: only plain base tables are readable.
    fn list(&self) -> Result<Vec<Object>, Failure> {
        self.check()?;
        let connection = &self.connection;
        let mut statement = connection
            .prepare("SELECT name, type, ncol FROM pragma_table_list WHERE schema='main' AND name NOT LIKE 'sqlite_%' LIMIT ?1")
            .map_err(|_| self.guard.error(Failure::Unsupported))?;
        let entries: Vec<(String, String, i64)> = statement
            .query_map([MAX_OBJECTS as i64 + 1], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|_| self.guard.error(Failure::Unsupported))?
            .collect::<Result<_, _>>()
            .map_err(|_| self.guard.error(Failure::Unavailable))?;
        if entries.len() > MAX_OBJECTS {
            return Err(Failure::Budget);
        }
        let mut objects = vec![];
        for (name, kind, columns) in entries {
            let table = kind == "table";
            let hidden = table
                && connection
                    .prepare("SELECT hidden FROM pragma_table_xinfo(?1) WHERE hidden<>0 LIMIT 1")
                    .and_then(|mut s| s.exists([&name]))
                    .map_err(|_| self.guard.error(Failure::Unsupported))?;
            let unreadable = if !table {
                Some(Unreadable::Kind)
            } else if columns as usize > MAX_COLUMNS {
                Some(Unreadable::TooManyColumns)
            } else if hidden {
                Some(Unreadable::GeneratedOrHidden)
            } else {
                None
            };
            objects.push(Object { name, unreadable });
        }
        self.check()?;
        Ok(objects)
    }
    /// The object's columns (`pragma_table_xinfo`).
    fn columns(&self, object: &str) -> Result<Vec<Column>, Failure> {
        let mut info = self
            .connection
            .prepare("SELECT name, type, pk, hidden FROM pragma_table_xinfo(?1) LIMIT ?2")
            .map_err(|_| self.guard.error(Failure::Unsupported))?;
        let fields: Vec<(String, String, i64, i64)> = info
            .query_map(rusqlite::params![object, MAX_COLUMNS as i64 + 1], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(|_| self.guard.error(Failure::Unsupported))?
            .collect::<Result<_, _>>()
            .map_err(|_| self.guard.error(Failure::Unavailable))?;
        if fields.len() > MAX_COLUMNS || fields.iter().any(|f| f.3 != 0) {
            return Err(Failure::Unsupported);
        }
        self.check()?;
        Ok(fields
            .into_iter()
            .map(|(name, native_type, pk, _)| Column {
                name,
                native_type: if native_type.is_empty() {
                    "ANY".into()
                } else {
                    native_type
                },
                primary_key: pk > 0,
            })
            .collect())
    }
    /// Up to 50 rows from `offset` over 24 columns from `column_offset`.
    pub fn page(
        &self,
        object: usize,
        offset: usize,
        column_offset: usize,
    ) -> Result<Page, Failure> {
        self.guard.begin(QUERY_TIMEOUT)?;
        self.check()?;
        let object = self
            .objects
            .get(object)
            .filter(|o| o.unreadable.is_none())
            .ok_or(Failure::Unsupported)?;
        let columns = self.columns(&object.name)?;
        let visible: Vec<Column> = columns
            .iter()
            .skip(column_offset)
            .take(PAGE_COLUMNS)
            .cloned()
            .collect();
        if visible.is_empty() {
            if columns.is_empty() {
                return Ok(Page {
                    epoch: self.epoch,
                    offset,
                    column_offset,
                    columns,
                    visible,
                    rows: vec![],
                    has_more: false,
                });
            }
            return Err(Failure::Unavailable);
        }
        // Even substr(blob) can materialise the whole value: a BLOB's page
        // needs its size only, which length() reads from record metadata.
        let projections: Vec<String> = visible
            .iter()
            .map(|column| {
                let col = quote(&column.name);
                format!(
                    "typeof({col}), CASE WHEN typeof({col})='blob' THEN NULL WHEN typeof({col}) IN ('integer','real') THEN {col} ELSE substr(CAST({col} AS TEXT),1,{CELL_CHARACTERS}) END, CASE WHEN typeof({col}) IN ('text','blob') THEN length({col}) ELSE 0 END"
                )
            })
            .collect();
        let sql = format!(
            "SELECT {} FROM {} LIMIT {} OFFSET {}",
            projections.join(", "),
            quote(&object.name),
            PAGE_ROWS + 1,
            offset
        );
        let mut statement = self
            .connection
            .prepare(&sql)
            .map_err(|_| self.guard.error(Failure::Unsupported))?;
        let width = visible.len();
        let mut rows: Vec<Vec<Cell>> = statement
            .query_map([], |row| {
                (0..width)
                    .map(|i| {
                        let kind = match row.get_ref(i * 3)?.as_str().unwrap_or("null") {
                            "integer" => CellKind::Integer,
                            "real" => CellKind::Real,
                            "text" => CellKind::Text,
                            "blob" => CellKind::Blob,
                            _ => CellKind::Null,
                        };
                        let length = row.get::<_, i64>(i * 3 + 2)?.max(0) as u64;
                        let text = match row.get_ref(i * 3 + 1)? {
                            ValueRef::Integer(v) => v.to_string(),
                            ValueRef::Real(v) => v.to_string(),
                            ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                            ValueRef::Null | ValueRef::Blob(_) => String::new(),
                        };
                        Ok(Cell {
                            kind,
                            text,
                            truncated: kind != CellKind::Blob && length > CELL_CHARACTERS as u64,
                            bytes: if kind == CellKind::Blob { length } else { 0 },
                        })
                    })
                    .collect()
            })
            .map_err(|_| self.guard.error(Failure::Unsupported))?
            .collect::<Result<_, _>>()
            .map_err(|_| self.guard.error(Failure::Unavailable))?;
        let has_more = rows.len() > PAGE_ROWS;
        rows.truncate(PAGE_ROWS);
        self.check()?;
        Ok(Page {
            epoch: self.epoch,
            offset,
            column_offset,
            columns,
            visible,
            rows,
            has_more,
        })
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/platform/integration/po_platform/database.rs"]
mod integration_tests;
