//! The block widget contract (CodeMirror `WidgetType` for
//! `Decoration.replace({ block: true })`): a widget replaces whole source
//! lines with its own boxes and text leaves; the document text inside stays
//! the one canonical source. Each frame the view tells a widget its state
//! (block-selected, focused, read-only) and gives it handlers back into the
//! editor: format commands and selecting the whole block.
//!
//! Block identity (`TA-14`) is backed by [`Anchor`]-tracked [`BlockId`]s:
//! element IDs and transient UI state in [`WidgetStateStore`] follow the
//! semantic block across edits above it and are evicted automatically when a
//! block unmounts.
use super::{command::Command, render::RenderCx};
mod identity;
mod state_store;

pub use self::{
    identity::{BlockId, BlockIdRegistry},
    state_store::WidgetStateStore,
};
use gpui::*;
use std::{any::Any, collections::HashSet, ops::Range, rc::Rc};

/// Runs a format command through the editor, for handlers that only know
/// their command when they fire (a drop target, a menu choice).
pub type CommandSender = Rc<dyn Fn(Command, &mut Window, &mut App)>;

/// Returns keyboard focus to the editor.
pub type Focuser = Rc<dyn Fn(&mut Window, &mut App)>;

/// Stable identity of a block widget (`TA-03`, `TA-14`), carrying a monotonic
/// What the view knows about a widget this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WidgetState {
    /// The document selection covers the widget's whole source (the
    /// product's `is-doc-selected`).
    pub selected: bool,
    /// The caret or selection touches the widget's source.
    pub caret_inside: bool,
    /// The editor has keyboard focus.
    pub editor_focused: bool,
    pub read_only: bool,
    /// The document selection (`from`, `to`).
    pub selection: (usize, usize),
}

impl WidgetState {
    /// The state of a widget over `source` for a selection `from..to`.
    pub fn of(
        source: &Range<usize>,
        from: usize,
        to: usize,
        editor_focused: bool,
        read_only: bool,
    ) -> Self {
        let selected = from < to && from <= source.start && to >= source.end;
        let caret_inside = from <= source.end && to >= source.start;
        Self {
            selected,
            caret_inside,
            editor_focused,
            read_only,
            selection: (from, to),
        }
    }

    /// `:focus-within`: the editor is focused with the caret inside.
    pub fn focus_within(&self) -> bool {
        self.editor_focused && self.caret_inside
    }
}

/// One widget's frame: its stable identity, document geometry, state, and the
/// render context.
pub struct WidgetCx<'r, 'a> {
    pub block_id: BlockId,
    pub source: Range<usize>,
    /// Document top, column left and width of the block.
    pub top: f32,
    pub left: f32,
    pub width: f32,
    pub state: WidgetState,
    pub render: &'r mut RenderCx<'a>,
}

impl WidgetCx<'_, '_> {
    /// The block's positioned box of `height`.
    pub fn block_box(&self, height: f32) -> Div {
        self.render
            .block_box(self.top, self.left, self.width, height)
    }

    /// A stable element id for a part of this widget, keyed by [`BlockId`]
    /// rather than raw `source.start` (`TA-14`).
    pub fn id(&self, part: &'static str) -> ElementId {
        ElementId::NamedInteger(part.into(), self.block_id.raw())
    }

    /// Access or initialise transient UI state scoped to this widget's
    /// [`BlockId`] (`TA-14`).
    pub fn with_widget_state<T: Default + 'static, R>(&mut self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut store = self.render.widget_states.borrow_mut();
        f(store.get_or_default::<T>(self.block_id))
    }

    pub fn sender(&self) -> CommandSender {
        let view = self.render.view.clone();
        Rc::new(move |command, window, cx| {
            let _ = view.update(cx, |v, cx| v.run_command(&command, window, cx));
        })
    }

    /// A handler returning keyboard focus to the editor.
    pub fn focuser(&self) -> Focuser {
        let view = self.render.view.clone();
        Rc::new(move |window, cx| {
            let _ = view.update(cx, |v, cx| v.focus(window, cx));
        })
    }
}

/// Layout result produced by a [`BlockWidget`] or [`LineEmbed`].
///
/// Widgets whose height is computed deterministically from text shaping or
/// media dimensions return [`BlockLayout::Fixed`]. Arbitrary GPUI flex/wrap
/// subtrees (sanitized HTML blocks, inline HTML runs, MDX tabs) return
/// [`BlockLayout::Auto`] so the layout host measures their exact height
/// synchronously via GPUI's `AnyElement::layout_as_root(Definite(w), MinContent)`
/// in the same pass — no post-prepaint height caches or `window.refresh()`
/// loops.
pub enum BlockLayout {
    /// Deterministic height computed synchronously by the widget.
    Fixed { element: AnyElement, height: f32 },
    /// Local `(0, 0)` content subtree measured synchronously by the layout host
    /// at `(AvailableSpace::Definite(width), AvailableSpace::MinContent)`.
    Auto {
        element: AnyElement,
        min_height: f32,
    },
}

impl BlockLayout {
    pub fn fixed(element: AnyElement, height: f32) -> Self {
        Self::Fixed { element, height }
    }

    pub fn auto(element: AnyElement) -> Self {
        Self::Auto {
            element,
            min_height: 0.,
        }
    }

    pub fn auto_min(element: AnyElement, min_height: f32) -> Self {
        Self::Auto {
            element,
            min_height,
        }
    }
}

/// A line's content in place of its text (`LineStyle::embed`). `cx.top`
/// is the content box's document top, `cx.left` 0 and `cx.width` its
/// width; the element is placed at the content box's origin.
pub trait LineEmbed {
    fn render(&self, cx: &mut WidgetCx) -> BlockLayout;
}

pub trait BlockWidget: Any {
    /// Renders the widget for a column of `cx.width` (with text leaves
    /// registered through `cx.render`). Fixed-height widgets position their
    /// root via `cx.block_box(height)` and return [`BlockLayout::Fixed`];
    /// flow-sized GPUI subtrees return [`BlockLayout::Auto`] in local
    /// `(0, 0)` coordinates and are positioned and measured by `EditorElement`.
    fn render(&self, cx: &mut WidgetCx) -> BlockLayout;

    /// Semantic equality check (`TA-14`): when `true`, the view/decorator can
    /// reuse the existing `Rc<dyn BlockWidget>` instance across rebuilds.
    fn eq_widget(&self, _other: &dyn BlockWidget) -> bool {
        false
    }

    /// Optional in-place update (`TA-14`) when the block keeps its [`BlockId`].
    fn update(&mut self, _next: &dyn BlockWidget) -> bool {
        false
    }

    /// How far below its block's top the widget's visible surface starts:
    /// a block gap it carries as padding (`.cm-md-code-block` padding-top).
    /// Block-level chrome beside it (the drag handle) aligns to that surface.
    fn surface_inset(&self) -> f32 {
        0.
    }

    /// Initial height estimate before the widget has been laid out.
    fn estimate_height(&self, lines: Range<usize>, _width: f32) -> f32 {
        lines.len() as f32 * 24. + 24.
    }

    fn as_widget_any(&self) -> Option<&dyn Any> {
        None
    }
}

const WIDGET_PANIC_EVENT: &str = "[editor-view] widget render panicked";

fn log_widget_panic_once(stage: &'static str, payload: Box<dyn Any + Send>) {
    use std::sync::{Mutex, OnceLock};
    static REPORTED: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let first = REPORTED
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(stage);
    if first {
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "widget render panicked".to_owned());
        crate::platform::diagnostics::warn(
            WIDGET_PANIC_EVENT,
            serde_json::json!({
                "stage": stage,
                "message": message,
            }),
        );
    }
}

/// Render a [`BlockWidget`] with panic isolation (`TA-33`). On panic, rolls
/// back any partial leaves registered during the failed call and returns `None`
/// so the caller renders visible fallback source lines instead.
pub fn render_block_widget_safely(
    widget: &dyn BlockWidget,
    cx: &mut WidgetCx,
) -> Option<BlockLayout> {
    let leaves_before = cx.render.leaves.len();
    let keys_before = cx.render.keys.clone();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| widget.render(cx))) {
        Ok(out) => Some(out),
        Err(payload) => {
            cx.render.leaves.truncate(leaves_before);
            cx.render.keys = keys_before;
            cx.render.rooms.clear();
            log_widget_panic_once("BlockWidget::render", payload);
            None
        }
    }
}

/// Render a [`LineEmbed`] with panic isolation (`TA-33`). On panic, rolls back
/// partial leaves and returns `None` so the line renders its plain source text.
pub fn render_line_embed_safely(embed: &dyn LineEmbed, cx: &mut WidgetCx) -> Option<BlockLayout> {
    let leaves_before = cx.render.leaves.len();
    let keys_before = cx.render.keys.clone();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| embed.render(cx))) {
        Ok(out) => Some(out),
        Err(payload) => {
            cx.render.leaves.truncate(leaves_before);
            cx.render.keys = keys_before;
            cx.render.rooms.clear();
            log_widget_panic_once("LineEmbed::render", payload);
            None
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::{BlockId, BlockIdRegistry, WidgetState, WidgetStateStore};
    use crate::file_bench::engines::text::{buffer::Buffer, change::ChangeSet};
    use std::collections::HashSet;

    #[test]
    fn a_widget_is_block_selected_only_when_the_selection_covers_it() {
        let source = 10..20;
        assert!(WidgetState::of(&source, 5, 25, true, false).selected);
        assert!(WidgetState::of(&source, 10, 20, true, false).selected);
        assert!(!WidgetState::of(&source, 12, 25, true, false).selected);
        // A caret inside (or at an edge) is focus-within only when focused.
        let caret = WidgetState::of(&source, 15, 15, false, false);
        assert!(caret.caret_inside && !caret.selected && !caret.focus_within());
        assert!(WidgetState::of(&source, 20, 20, true, false).focus_within());
        assert!(!WidgetState::of(&source, 30, 30, true, false).caret_inside);
    }

    #[test]
    fn block_id_preserves_identity_and_widget_state_across_edits_and_evicts_on_unmount() {
        let mut doc = Buffer::new("intro\n```rust\nfn main() {}\n```\n");
        let mut registry = BlockIdRegistry::default();
        let fence_start = 6;
        let id_before = registry.resolve_or_insert(fence_start, "code_block", 0);

        let mut store = WidgetStateStore::default();
        *store.get_or_default::<usize>(id_before) = 42;

        // Edit above the fenced block shifts its byte offset by +10 bytes.
        let cs = ChangeSet::replace(0..5, "longer heading!");
        cs.apply(&mut doc);
        registry.map(&cs, 1);

        let id_after = registry.resolve_or_insert(fence_start + 10, "code_block", 1);
        assert_eq!(id_before, id_after);
        assert_eq!(id_before.raw(), id_after.raw());
        assert_eq!(id_after.resolve(&doc), fence_start + 10);
        assert_eq!(store.get::<usize>(id_after), Some(&42));

        // Unmounting the block evicts its transient state from the store.
        let empty_live: HashSet<BlockId> = HashSet::new();
        registry.retain_live(&empty_live);
        store.retain_live(&empty_live);
        assert!(store.is_empty());
    }
}
