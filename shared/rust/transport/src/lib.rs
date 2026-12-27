//! Native protocols used by PuppyOne Client and PuppyOne Server.
//!
//! This crate knows how to authenticate a request, carry a message and
//! decode its reply. A caller supplies the session handler or connection.
//! It owns no UI, application directory, server process or execution engine.
pub use po_contracts::server::{access, protocol};
pub mod agent_session;
pub mod auth;
pub mod control;
pub mod identity;
pub mod lines;
pub mod model_connections;
pub mod profile;
pub mod relay;
pub mod screen;
pub mod ssh;

use po_contracts::{agent, text};
use po_platform::{localization, platform};
