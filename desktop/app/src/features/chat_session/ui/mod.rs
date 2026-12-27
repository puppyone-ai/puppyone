//! Reusable GPUI chat UI primitives shared across every execution host
//! (Local, Remote computer, Cloud Hosted, a cloud computer's own CLIs).
//!
//! Boundary invariant: views here see `po-contracts` (`agent::contract`) and
//! `chat_session::domain` only — never `features::cloud` and never untyped JSON
//! outside tests.
#[cfg(test)]
pub(crate) use crate::features::chat_session::CHAT_COLUMN_MAX;

pub mod activity;
pub mod composer;
pub mod docks;
pub mod elements;
pub mod empty_state;
pub mod history;
pub mod markdown;
pub mod pickers;
pub mod provider_notices;
#[cfg(test)]
pub mod tests;
pub mod theme;
pub mod tool_group_presentation;
pub mod transcript;
