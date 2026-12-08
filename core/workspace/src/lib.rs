//! The Workspace facade, its ports and its local and Cloud providers, and
//! the Cloud client (sign-in broker, first publication).
pub mod cloud;
pub mod workspace;

// The modules below this crate, under the names the sources use.
pub(crate) use po_contracts::{agent, formats, model, text};
pub(crate) use po_platform::{localization, platform};
