//! Feature-agnostic Markdown interaction rules (product `core/interaction/`).
//!
//! Whole-block selection state (`WidgetState::selected`) is computed by the
//! generic editor engine (`src/editor/view/widget.rs`). [`outline`] is the
//! document's heading outline and the heading rail's geometry; the rail
//! itself is the `addons::heading_outline` add-on. [`selection_toolbar`]
//! is the selection formatting toolbar's model; the toolbar is the
//! `addons::selection_toolbar` add-on.
pub mod outline;
pub mod selection_toolbar;
