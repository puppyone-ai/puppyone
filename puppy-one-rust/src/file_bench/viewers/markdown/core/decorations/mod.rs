//! Live-preview decorations (product `core/decorations/blockDecorations.ts` and
//! `inlineDecorations.ts`):
//! - **Document Layer** (`decorate`, `decorate_with_registry`, `decorate_incremental`, `TA-11`, `TA-32`):
//!   depends only on `(revision, dark, live, features, feature_state)` — never
//!   cursor/selection/focus. Supports `O(|touched|)` splicing across
//!   [`SyntaxSplice`] with `LazyBlockWidget` for off-screen shifted widgets
//!   and [`BlockSplice`] for incremental `HeightMap` updates (`TA-13`).
//! - **Reveal Layer** (`decorate_reveal`, `TA-11`): computes overrides only for
//!   the 0–3 line spans intersecting active reveal/composing/reveal-line ranges.
//! - **Unified `InlineWidget`** (`TA-12`) & **`BlockId` / `eq_widget` reuse** (`TA-14`).
mod block;
mod builder;
mod incremental;
mod inline;
mod lines;
mod marks;
mod reveal;

pub use block::{LazyEnvSlot, LazyWidgetEnv};
pub use builder::{BlockDecoration, ClassSpan, InlineDecoration, LineDecoration};
pub use incremental::{decorate_incremental, decorate_incremental_in_place};
pub use reveal::{decorate_reveal, decorate_reveal_with_fallbacks};

use super::{
    features::Features, plans::Plan, presentation::LineRhythm, state::PreviewState, syntax::Syntax,
};
use crate::file_bench::{
    viewers::markdown::style::MarkdownTheme,
    navigation::ReferenceContext,
    registry::DocumentAssets,
    engines::text::buffer::Buffer,
    engines::view::{
        decoration::{Block, Decorations, Placeholder, Surface},
        widget::{BlockId, BlockIdRegistry, BlockWidget},
    },
};
use block::decorate_window;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub struct DecorateCx<'a> {
    pub doc: &'a Buffer,
    pub syntax: &'a Syntax,
    pub plans: &'a [Plan],
    pub rhythm: &'a [LineRhythm],
    pub theme: &'a MarkdownTheme,
    pub preview: &'a PreviewState,
    pub live: bool,
    pub features: Features,
    /// Where the document's media resolve and load from.
    pub assets: Option<&'a DocumentAssets>,
    /// The workspace's link graph (Obsidian embeds resolve by name).
    pub references: Option<&'a ReferenceContext>,
    /// Isolated fragment preview port injected by `composition::preview` (`MA-07`, `R13`).
    pub inline_preview:
        Option<&'static dyn crate::file_bench::viewers::markdown::shared::preview::InlinePreview>,
}

/// The surface of `.markdown-codemirror-editor` / `.cm-content`.
pub fn surface(theme: &MarkdownTheme) -> Surface {
    let s = &theme.surface;
    Surface {
        content: s.insets(),
        max_text_width: Some(s.text_width),
        background: s.background,
        selection: s.selection,
        selection_inactive: s.selection_inactive,
        caret: s.caret,
        caret_width: 1.,
        link: theme.inline.link_color,
        inline_code: theme.inline.code_color,
        inline_code_background: Some(theme.inline.code_background),
        inline_code_padding: Some(theme.inline.code_padding.left),
        // `.cm-md-syntax-link` has no text decoration.
        link_plain: true,
        language: s.language.clone(),
        placeholder: Some(Placeholder {
            text: crate::localization::t("editor.text.placeholder").into(),
            color: theme.inline.markup_color,
            italic: false,
        }),
    }
}

pub fn decorate(cx: &DecorateCx) -> Decorations {
    let win = decorate_window(cx, 0..cx.doc.line_count(), 0, None, 0, None, None);
    Decorations {
        id: crate::file_bench::engines::view::decoration::next_decorations_id(),
        blocks: win.blocks,
        marks: win.marks,
        hidden: win.hidden,
        atomic: win.atomic,
        inline_widgets: win.inline_widgets,
        underlines: win.underlines,
        surface: surface(cx.theme),
        splice: None,
        ..Default::default()
    }
}

pub fn decorate_with_registry(
    cx: &DecorateCx,
    registry: &mut BlockIdRegistry,
    revision: u64,
    prev_widgets: &HashMap<BlockId, Rc<dyn BlockWidget>>,
) -> Decorations {
    let win = decorate_window(
        cx,
        0..cx.doc.line_count(),
        0,
        Some(registry),
        revision,
        Some(prev_widgets),
        None,
    );
    let live_ids: HashSet<BlockId> = win.blocks.iter().filter_map(Block::block_id).collect();
    registry.retain_live(&live_ids);
    Decorations {
        id: crate::file_bench::engines::view::decoration::next_decorations_id(),
        blocks: win.blocks,
        marks: win.marks,
        hidden: win.hidden,
        atomic: win.atomic,
        inline_widgets: win.inline_widgets,
        underlines: win.underlines,
        surface: surface(cx.theme),
        splice: None,
        ..Default::default()
    }
}
