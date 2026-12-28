//! OS adapters (processes, files, Git, storage, telemetry, PDF, Office,
//! themes, Agent CLI activity) and localization; no product layer above them.
pub mod localization;
pub mod platform;

// The modules below this crate, under the names the sources use.
pub(crate) use po_contracts::wake;

/// Re-exported bundled SQLite binding so downstream crates (`po-agent`) share
/// the single workspace `rusqlite` dependency without touching `Cargo.lock`.
pub use rusqlite;
