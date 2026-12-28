//! The GPUI component library, the theme and typography, and the bundled
//! assets.
// Kit is the single public UI dependency, GPUI macros included.
extern crate gpui_kit as gpui;
pub mod assets;
pub mod theme;
pub mod typography;
pub mod ui;

// The modules below this crate, under the names the sources use.
pub(crate) use po_contracts::agent::contract::provider_catalog;
pub(crate) use po_contracts::{asset_catalog, file_kind};
pub(crate) use po_platform::{localization, platform};
pub(crate) use po_client::application::workspace;
