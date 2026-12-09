//! Native Markdown editor (product `src/shared-ui/editor/markdown`):
//! the Markdown source is the only document truth; syntax → plans and block
//! rhythm → two-layer decorations (`TA-11`) → the generic GPUI view (`file_bench::engines::view`).
//!
//! - `extension.rs`: `MarkdownExtension` assembling `core`, `composition`,
//!   `platform`, and optional `addons` into `EditorExtension`
//! - `pipeline.rs`: cached incremental parse → plan → decoration pipeline
//! - `config.rs`: typed configuration `StateEffect`s and formatting command helpers
//! - `composition/`: the built-in features per dialect
//! - `core/`: the format pipeline (incremental syntax, incremental plans,
//!   two-layer decorations, state, commands) and the feature contract
//! - `features/`: one vertical slice per capability
//! - `platform/`: capability brokers and policies
//! - `shared/`: dependency-floor helpers
//! - `addons/`: optional view add-ons (`block_drag`, `TA-60`, `R8`)
//! - `style/`: one typed style per element type, the line cascade and the
//!   inline mark mapping; every value is a product token
mod addons;
pub mod composition;
mod config;
pub mod core;
mod extension;
pub mod features;
mod pipeline;
pub mod platform;
pub mod shared;
pub mod style;
#[cfg(test)]
mod tests;
mod viewer;

pub use self::{
    config::{
        FORMAT_FEATURE_ID, Heading0, Heading1, Heading2, Heading3, Heading4, Heading5, Heading6,
        InsertLink, KEY_CONTEXT, SetAssets, SetDialect, SetLivePreview, SetReferences, ToggleBold,
        ToggleBulletList, ToggleCode, ToggleItalic, ToggleLivePreview, ToggleOrderedList,
        ToggleQuote, ToggleStrike, ToggleTaskList, ToggleUnderline, format_command,
    },
    core::{
        commands::{FormatCommand, block_move::set_enabled as set_block_drag_enabled},
        interaction::outline::set_enabled as set_heading_outline_enabled,
        links::{find_links, find_wiki_links},
        presentation::{
            content_language::resolve as resolve_content_language,
            source_highlight::source_highlights,
        },
    },
    extension::MarkdownExtension,
    viewer::{DOCUMENT_EDITING_TOGGLE_ID, DOCUMENT_SOURCE_PANEL_TOGGLE_ID, open_markdown},
};

#[cfg(test)]
use crate::file_bench::engines::view::EditorView;

#[cfg(test)]
pub(crate) fn begin_block_drag_for_tests(
    view: &mut EditorView,
    offset: usize,
    boundary: usize,
) -> bool {
    let state = view.state().clone();
    let Some(addon) = view.plugin_mut::<addons::block_drag::BlockDragAddon>() else {
        return false;
    };
    addon.begin_drag_for_tests(&state.doc, state.revision, offset, boundary)
}

#[cfg(test)]
pub(crate) fn finish_block_drag_for_tests(
    view: &mut EditorView,
    cx: &mut gpui::Context<EditorView>,
) {
    let state = view.state().clone();
    let read_only = view.read_only();
    let tx = view
        .plugin_mut::<addons::block_drag::BlockDragAddon>()
        .and_then(|addon| addon.finish_drag_for_tests(&state, read_only));
    if let Some(tr) = tx {
        view.dispatch(tr, cx);
    }
}
