//! PuppyOne Host: the one program per computer that owns the Agent engine
//! and the Agent products (the user's Mac or Windows PC, another computer
//! of theirs, a cloud computer).
//!
//! It composes, and holds no logic of its own beyond that: the engine with
//! the installed products (`po-providers`), the local Host socket this
//! computer's clients speak the Host protocol on (`po-agent`'s
//! `HostServer`), and the Cloud's device connection with Channel 1 driving
//! the same engine (`po-workspace`'s Host service). The desktop app runs it
//! from its `--puppyone-host` branch; `bin/puppyone-host.rs` runs it
//! headless. The CLI steward ([`host::steward`]) turns the Cloud's pinned
//! CLI versions into an install plan for this computer.
//!
//! It never links a client: clients reach it only through the Host
//! protocol (`tools/check-core-dependencies.py`).
pub mod host;

// The modules below this crate, under the names the sources use.
pub(crate) use po_platform::platform;
pub(crate) use po_providers::agent;
pub(crate) use po_workspace::workspace;

pub use host::config::{HostConfig, KeyStorage, Records};
pub use host::serve::run;
