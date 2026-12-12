//! Data-only desktop templates. Source modules are linked into the author tool only.
mod author;
pub mod package;
mod paint;
pub mod sidebar;

#[cfg(test)]
extern crate self as po_ui_templates;
#[cfg(test)]
mod unit_tests;
