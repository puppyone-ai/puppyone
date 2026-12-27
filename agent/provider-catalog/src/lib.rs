//! Pure-data Agent product catalog (`ProviderSpec` definitions).
//!
//! Clients (`po-mobile`, `po-client`, desktop UI) use this crate for offline
//! display metadata (names, icons, aliases, billing mode, sign-in args) without
//! linking `po-agent` or `po-providers` (engines and adapters live exclusively
//! in `po-providers` / `puppyone-server`).

pub mod provider_catalog;

pub use provider_catalog::{
    acp_specs, builtin_specs, claude, codex, copilot, cursor, external_brands, hermes, install,
    lab_installations, lookup_mark, mark_specs, opencode_native, pi, puppyone_agent, workbuddy,
};
