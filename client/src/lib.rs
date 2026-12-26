//! Shared PuppyOne Client. The application owns user decisions and state.
//! Cloud Access handles account and project services. Server Access opens
//! capabilities on one selected computer through local IPC or a relay.
//! UI and execution engines stay outside the client library.
pub mod application;
pub mod cloud_access;
pub mod server_access;

pub(crate) use po_contracts::{
    agent, clock, file_kind, formats, model, text, ui_preferences, wake,
};
pub(crate) use po_platform::{localization, platform};
