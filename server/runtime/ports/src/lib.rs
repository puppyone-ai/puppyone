//! Server-only contracts. The executable selects modules at build time.
//! A missing factory cannot be selected by a remote request.
pub mod apps;
pub mod files;
pub mod git;
pub mod screen;
