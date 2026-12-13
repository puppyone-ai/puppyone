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
mod boundaries;
pub mod composition;
mod config;
pub mod core;
mod drop_target;
mod extension;
pub mod features;
mod pipeline;
mod workspace_scan;
pub mod platform;
pub mod shared;
mod shortcuts;
pub mod style;
#[cfg(test)]
mod tests;
mod viewer;
mod widget_source;

pub use self::{
    config::{
        FORMAT_FEATURE_ID, KEY_CONTEXT, SetAssets, SetCompletion, SetDialect, SetLivePreview,
        SetReferences, ToggleLivePreview, format_command,
    },
    core::{
        commands::{FormatCommand, block_move::set_enabled as set_block_drag_enabled},
        interaction::outline::set_enabled as set_heading_outline_enabled,
        links::{
            OutgoingLink, OutlineHeading, find_links, find_wiki_links,
            interaction::workspace_destination,
        },
        presentation::{
            content_language::resolve as resolve_content_language,
            source_highlight::source_highlights,
        },
    },
    extension::MarkdownExtension,
    workspace_scan::{MarkdownScan, scan},
    shortcuts::{MarkdownShortcut, SHORTCUTS as MARKDOWN_SHORTCUTS},
    features::image::drop::is_drop_image_name,
    viewer::{DOCUMENT_EDITING_TOGGLE_ID, DOCUMENT_SOURCE_PANEL_TOGGLE_ID, open_markdown},
};

#[cfg(test)]
use crate::file_bench::engines::view::EditorView;

#[cfg(test)]
impl MarkdownExtension {
    pub(crate) fn config_epoch_for_tests(&self) -> u64 {
        self.cache.borrow().config_epoch
    }
}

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

/// The file drop add-on's hooks for the Markdown surface (product
/// `DocumentDropTargetRegistration`): preview, clear, capture and insert,
/// for an image ([`Insert::Block`]) or a link to a file ([`Insert::Inline`]).
pub(crate) mod image_drop {
    pub use super::addons::image_drop::Insert;
    use super::addons::image_drop::ImageDropAddon;
    use crate::file_bench::engines::view::EditorView;
    use gpui::{Context, Pixels, Point};

    pub fn preview(
        view: &mut EditorView,
        at: Point<Pixels>,
        insert: Insert,
        cx: &mut Context<EditorView>,
    ) -> bool {
        ImageDropAddon::preview(view, at, insert, cx)
    }
    pub fn clear(view: &mut EditorView, cx: &mut Context<EditorView>) {
        ImageDropAddon::clear(view, cx);
    }
    pub fn capture(
        view: &mut EditorView,
        at: Point<Pixels>,
        insert: Insert,
        cx: &mut Context<EditorView>,
    ) -> Option<usize> {
        ImageDropAddon::capture(view, at, insert, cx)
    }
    pub fn insert(
        view: &mut EditorView,
        position: usize,
        snippet: &str,
        cx: &mut Context<EditorView>,
    ) -> bool {
        ImageDropAddon::insert(view, position, snippet, cx)
    }
    pub fn insert_link(
        view: &mut EditorView,
        position: usize,
        document: &str,
        path: &str,
        cx: &mut Context<EditorView>,
    ) -> bool {
        ImageDropAddon::insert_link(view, position, document, path, cx)
    }
}
