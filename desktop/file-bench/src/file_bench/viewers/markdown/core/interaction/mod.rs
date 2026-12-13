//! Feature-agnostic Markdown interaction rules (product `core/interaction/`).
//!
//! Whole-block selection state (`WidgetState::selected`) is computed by the
//! generic editor engine (`src/editor/view/widget.rs`). [`outline`] is the
//! document's heading outline and the heading rail's geometry; the rail
//! itself is the `addons::heading_outline` add-on. [`selection_toolbar`]
//! is the selection formatting toolbar's model; the toolbar is the
//! `addons::selection_toolbar` add-on. [`link_completion`] is what to
//! suggest while a link target is typed; the popup is the
//! `addons::link_completion` add-on. [`link_drop`] is where a file dropped
//! into the text links it from and what the link says; the drop caret is
//! the `addons::image_drop` add-on's.
pub mod link_completion;
pub mod link_drop;
pub mod outline;
pub mod selection_toolbar;
