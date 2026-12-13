//! Data-only desktop templates. Source modules are linked into the author tool only.
mod author;
pub mod bundle;
pub mod package;
pub mod paint;
pub mod sidebar;
pub mod surface;

#[cfg(test)]
extern crate self as po_ui_templates;
#[cfg(test)]
mod unit_tests;
