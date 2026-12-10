//! The editor entity (CodeMirror `EditorView`): owns state, history, composed
//! extensions/plugins and grouped view sub-states (`TODO-31`). Every document,
//! selection, undo/redo, external adoption and configuration change flows
//! through [`EditorView::dispatch`] (`P1`, `TA-05`, `TA-06`, `TA-07`, `TA-21`).
use super::{
    decoration::{Decorations, LayeredDecorations, Surface},
    extension::{
        EditorExtension, ExtensionSet, SetAppearance, SetChromeInset, SetReadOnly, StateFieldFacet,
        TransactionFilter, config_transaction,
    },
    layout::DocLayout,
    layout::heights::HeightMap,
    plugins::ViewPlugin,
    render::{MeasureCache, ParagraphCache},
    widget::WidgetStateStore,
};
use crate::file_bench::{
    document_session::models::{ModelHandle, ModelKind, ModelLease},
    engines::text::{
        buffer::Buffer,
        history::History,
        selection::Selection,
        state::{EditorState, UserEvent},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::text::editor_host::RenderContext;
#[cfg(test)]
use std::borrow::Cow;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

mod dispatch;
mod sync;

/// Caret blink half-period (macOS insertion point).
pub const BLINK: Duration = Duration::from_millis(530);

/// Annotation tag identifying companion Source <-> Live Preview synchronization
/// transactions (`TA-70`).
pub const SYNC_COMPANION_ANNOTATION: &str = "sync.companion";

/// Annotation tag identifying transactions that already carry mapped secondary
/// cursor positions (`CE-01`).
pub const MULTICURSOR_ANNOTATION: &str = "input.multicursor";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::file_bench::engines::view) enum Granularity {
    Char,
    Word(usize, usize),
    Line(usize, usize),
}

#[derive(Clone, Copy, Debug)]
pub(in crate::file_bench::engines::view) struct Drag {
    pub anchor: usize,
    pub granularity: Granularity,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EditorEvent {
    /// The document text changed (not emitted for External replacement, nor
    /// for provisional IME text: a composition reports once, when it ends).
    Changed(UserEvent),
    /// An IME composition ended without changing the document (cancelled).
    /// Hosts that deferred work while it was open can proceed.
    CompositionEnded,
    /// Active Find match counts updated after a document edit (`CE-02`, `CE-03`).
    FindResult {
        current: usize,
        total: usize,
    },
    OpenPaths(Vec<String>),
    /// Open a workspace document, then reveal `fragment` (a heading) in it.
    OpenPathsAt {
        paths: Vec<String>,
        fragment: String,
    },
}

/// Cache key of the Document Layer (`TA-11`): depends ONLY on revision, theme,
/// extension document-config key, and chrome inset — NEVER cursor or focus.
#[derive(Clone, Copy, PartialEq, Eq)]
struct DocDecoKey {
    revision: u64,
    dark: bool,
    extension: u64,
    chrome_inset: u32,
}

/// Cache key of the Reveal Layer (`TA-11`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::file_bench::engines::view) struct RevealDecoKey {
    revision: u64,
    selection: (usize, usize),
    focused: bool,
    selecting: bool,
    reveal: u64,
    legacy_dark: bool,
    legacy_ext: u64,
    legacy_inset: u32,
}

/// Grouped layout, shaping, decoration, and widget state caches (`TODO-31`).
#[derive(Default)]
pub(in crate::file_bench::engines::view) struct ViewCaches {
    pub decorations: LayeredDecorations,
    doc_layer: Rc<Decorations>,
    doc_deco_key: Option<DocDecoKey>,
    pub reveal_deco_key: Option<RevealDecoKey>,
    /// Geometry of the last painted frame.
    pub layout: Option<Rc<DocLayout>>,
    pub paragraph_cache: Rc<RefCell<ParagraphCache>>,
    pub measures: Rc<RefCell<MeasureCache>>,
    /// Block heights of the document, laid out or estimated (`heights.rs`).
    pub heights: Rc<RefCell<HeightMap>>,
    /// Transient per-`BlockId` UI state store (`TA-14`).
    pub widget_states: Rc<RefCell<WidgetStateStore>>,
    doc_snapshot: Option<(u64, Rc<Buffer>)>,
    kit: Option<(Surface, Rc<RenderContext>)>,
    pub doc_layer_rebuilds: u64,
}

/// Grouped caret blink state (`TODO-31`).
pub(in crate::file_bench::engines::view) struct BlinkState {
    pub epoch: Instant,
    pub task: Option<Task<()>>,
}

impl Default for BlinkState {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            task: None,
        }
    }
}

/// Grouped pointer selection, link activation, and scroll-reveal state (`TODO-31`).
#[derive(Default)]
pub(in crate::file_bench::engines::view) struct PointerState {
    pub drag: Option<Drag>,
    pub link_press: Option<super::interaction::pointer::LinkPress>,
    /// Last pointer position while hovering inside the editor, so pressing or
    /// releasing ⌘/Ctrl updates `over_link` without moving the pointer.
    pub position: Option<Point<Pixels>>,
    /// The pointer is over a link a click would follow (pointing hand).
    pub over_link: bool,
    pub reveal_caret: bool,
    /// Scroll the caret row to the middle (`scrollIntoView(..., { y: "center" })`).
    pub reveal_centered: bool,
    /// Scroll the block holding this offset to the viewport top, this far
    /// below it (`scrollIntoView(pos, { y: "start", yMargin })`), exactly once
    /// it is laid out.
    pub reveal_top: Option<(usize, f32)>,
}

/// Grouped IME marked-text composition state (`TODO-31`).
#[derive(Default)]
pub(in crate::file_bench::engines::view) struct ImeState {
    /// The open IME composition (`composition.rs`).
    pub composition: Option<super::interaction::composition::Composition>,
    /// The input method is applying an edit (the composition continues).
    pub updating: bool,
    /// Times the view asked the input method to discard its composition.
    pub discard_requests: usize,
}

pub struct EditorView {
    pub(in crate::file_bench::engines::view) state: EditorState,
    /// Secondary cursors/selections (`CE-01` multi-cursor editing).
    pub(in crate::file_bench::engines::view) secondary: Vec<Selection>,
    pub(in crate::file_bench::engines::view) committed_rev: u64,
    pub(in crate::file_bench::engines::view) history: History,
    pub(in crate::file_bench::engines::view) extensions: ExtensionSet,
    pub(in crate::file_bench::engines::view) focus: FocusHandle,
    pub(in crate::file_bench::engines::view) caches: ViewCaches,
    pub(in crate::file_bench::engines::view) blink: BlinkState,
    pub(in crate::file_bench::engines::view) pointer: PointerState,
    pub(in crate::file_bench::engines::view) ime: ImeState,
    pub(in crate::file_bench::engines::view) scroll_y: f32,
    /// Host-level scroll-axis session latch (`Capture` phase) shared with all
    /// nested horizontal block widgets (code blocks, math, tables) so vertical
    /// document scrolls and macOS momentum never nudge wide blocks sideways.
    pub(in crate::file_bench::engines::view) scroll_latch:
        crate::ui::scroll_axis::ScrollGestureLatch,
    /// The anchor a frame held at the viewport top, with the scroll and
    /// revision it held it at: kept while neither changes, so a run of
    /// relayouts (a window resize) holds one text still instead of
    /// choosing again from each new row structure.
    pub(in crate::file_bench::engines::view) held_anchor:
        Option<(super::layout::ScrollAnchor, f32, u64)>,
    pub(in crate::file_bench::engines::view) bounds: Option<Bounds<Pixels>>,
    blur: Option<Subscription>,
    pub(in crate::file_bench::engines::view) focused_before: bool,
    /// Single source of truth for read-only (`TA-07`, `TA-21`).
    pub(in crate::file_bench::engines::view) read_only: bool,
    pub dark: bool,
    /// `--po-editor-chrome-inset-block-start`: room for chrome floating over
    /// the top (a file window's title bar), added to the resting start
    /// padding so content only passes under it when scrolled.
    chrome_inset: f32,
    pub(in crate::file_bench::engines::view) has_header_banner: bool,
    /// Set on the document's own view: its history outlives it.
    model: Option<ModelLease>,
}

/// The text and history a destroyed view leaves to the document's next view.
struct RetainedText {
    doc: Buffer,
    history: History,
}

impl Drop for EditorView {
    fn drop(&mut self) {
        let Some(lease) = self.model.take() else {
            return;
        };
        let doc = self.committed_doc().clone();
        let mut history = std::mem::take(&mut self.history);
        history.seal();
        if history.can_undo() || history.can_redo() {
            lease.detach(RetainedText { doc, history });
        }
    }
}

impl EventEmitter<EditorEvent> for EditorView {}

impl Focusable for EditorView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EditorView {
    /// Returns the view-scoped [`WidgetStateStore`] shared with `RenderCx` (`TA-14`).
    pub fn widget_states(&self) -> Rc<RefCell<WidgetStateStore>> {
        Rc::clone(&self.caches.widget_states)
    }

    pub fn new(text: &str, extension: Box<dyn EditorExtension>, cx: &mut Context<Self>) -> Self {
        Self::with_extensions(text, ExtensionSet::single(extension), cx)
    }

    pub fn with_extensions(text: &str, extensions: ExtensionSet, cx: &mut Context<Self>) -> Self {
        let mut state = EditorState::new(text);
        let mut scroll_y = 0.;
        // Dev captures (smoke builds, tests, or screenshot mode): gated behind
        // `test` or `dev-capture` (`TODO-90`).
        if cfg!(any(test, feature = "dev-capture")) {
            let capture =
                cfg!(feature = "dev-capture") || std::env::var_os("PUPPYONE_SCREENSHOT").is_some();
            if capture {
                if let Ok(value) = std::env::var("PUPPYONE_EDITOR_SELECTION")
                    && let Some((a, b)) = value.split_once(',')
                    && let (Ok(a), Ok(b)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>())
                {
                    state.selection = Selection::range(state.doc.clamp(a), state.doc.clamp(b));
                }
                scroll_y = std::env::var("PUPPYONE_EDITOR_SCROLL")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.);
            }
        }
        extensions.ensure_keymaps_registered(cx);
        let mut view = Self {
            state,
            secondary: Vec::new(),
            committed_rev: 0,
            history: History::default(),
            extensions,
            focus: cx.focus_handle(),
            caches: ViewCaches::default(),
            blink: BlinkState::default(),
            pointer: PointerState::default(),
            ime: ImeState::default(),
            scroll_y,
            scroll_latch: crate::ui::scroll_axis::ScrollGestureLatch::new(),
            held_anchor: None,
            bounds: None,
            blur: None,
            focused_before: false,
            read_only: false,
            dark: true,
            chrome_inset: 0.,
            has_header_banner: false,
            model: None,
        };
        // Settle the initial document surface (background, content language,
        // chrome insets) before Frame 1 renders, without mutating state in
        // `EditorView::render`.
        view.sync_decorations(false);
        view
    }

    /// Make this the document's own view (`DocumentModels`): it continues
    /// the history a destroyed view left for the same text, and leaves its
    /// own history behind when it is dropped. Followers never attach.
    pub fn attach_model(&mut self, models: &ModelHandle) {
        let doc = &self.state.doc;
        let Some((lease, retained)) =
            models.attach::<RetainedText>(ModelKind::Text, |retained| retained.doc == *doc)
        else {
            return;
        };
        if let Some(retained) = retained {
            self.history = retained.history;
        }
        self.model = Some(lease);
    }

    pub fn text(&self) -> &str {
        self.state.doc.as_str()
    }

    /// Committed document rope snapshot (`O(1)` borrow; excludes uncommitted
    /// IME preedit text while composing, `CE-02`, `CE-03`).
    pub fn committed_doc(&self) -> &Buffer {
        self.history.composing_doc().unwrap_or(&self.state.doc)
    }

    /// Revision of the committed document (does not advance during IME preedit,
    /// `CE-03`).
    pub fn committed_revision(&self) -> u64 {
        self.committed_rev
    }

    pub fn state(&self) -> &EditorState {
        &self.state
    }

    pub fn secondary_selections(&self) -> &[Selection] {
        &self.secondary
    }

    pub fn add_selection(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.commit_composition(cx);
        let clamped = Selection::range(
            self.state.doc.clamp(selection.anchor),
            self.state.doc.clamp(selection.head),
        );
        if clamped.as_range() != self.state.selection.as_range()
            && !self
                .secondary
                .iter()
                .any(|s| s.as_range() == clamped.as_range())
        {
            self.secondary.push(clamped);
            cx.notify();
        }
    }

    pub fn clear_secondary_selections(&mut self, cx: &mut Context<Self>) {
        if !self.secondary.is_empty() {
            self.secondary.clear();
            cx.notify();
        }
    }

    /// Document top and bottom of the block holding `offset`, as the last
    /// frame's height plan has them (laid out or estimated).
    /// The text at the viewport top, from the last frame's layout, while
    /// that layout is of the current document.
    pub(in crate::file_bench::engines::view) fn scroll_anchor(
        &self,
    ) -> Option<super::layout::ScrollAnchor> {
        if let Some((anchor, scroll, revision)) = self.held_anchor
            && scroll == self.scroll_y
            && revision == self.state.revision
        {
            return Some(anchor);
        }
        let layout = self.caches.layout.as_ref()?;
        (layout.revision == self.state.revision)
            .then(|| layout.anchor(self.scroll_y))
            .flatten()
    }

    #[cfg(test)]
    pub(crate) fn active_held_anchor_for_tests(&self) -> Option<super::layout::ScrollAnchor> {
        self.held_anchor.and_then(|(anchor, scroll, revision)| {
            (scroll == self.scroll_y && revision == self.state.revision).then_some(anchor)
        })
    }

    pub(in crate::file_bench::engines::view) fn estimated_block_of(
        &self,
        offset: usize,
    ) -> Option<(f32, f32)> {
        let layered = &self.caches.decorations;
        let line = self.state.doc.line_index(offset);
        let i = layered.block_index_for_line(line);
        let heights = self.caches.heights.borrow();
        if i >= layered.block_len() || !heights.planned() || heights.len() != layered.block_len() {
            return None;
        }
        let top = heights.top(i);
        Some((top, top + heights.height(i)))
    }

    pub fn extension<T: 'static>(&self) -> Option<&T> {
        self.extensions.extension::<T>()
    }

    #[cfg(test)]
    pub fn extension_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.extensions.extension_mut::<T>()
    }

    pub fn add_extension(&mut self, extension: Box<dyn EditorExtension>, cx: &mut Context<Self>) {
        self.extensions.add_extension(extension, cx);
        self.caches.doc_deco_key = None;
        self.caches.reveal_deco_key = None;
        cx.notify();
    }

    pub fn add_plugin(&mut self, plugin: Box<dyn ViewPlugin>, cx: &mut Context<Self>) {
        self.extensions.add_plugin(plugin, cx);
        cx.notify();
    }

    pub fn add_state_field(&mut self, field: Box<dyn StateFieldFacet>, cx: &mut Context<Self>) {
        self.extensions.add_state_field(field);
        self.caches.doc_deco_key = None;
        cx.notify();
    }

    pub fn add_transaction_filter(&mut self, filter: TransactionFilter) {
        self.extensions.add_transaction_filter(filter);
    }

    pub fn plugin<P: 'static>(&self) -> Option<&P> {
        self.extensions.plugin::<P>()
    }

    pub fn plugin_mut<P: 'static>(&mut self) -> Option<&mut P> {
        self.extensions.plugin_mut::<P>()
    }

    pub fn state_field<F: 'static>(&self) -> Option<&F> {
        self.extensions.state_field::<F>()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }

    #[cfg(test)]
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    #[cfg(test)]
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// Block or allow editing via a typed configuration transaction (`TA-21`).
    /// Becoming read-only commits an open IME composition first.
    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if read_only == self.read_only {
            return;
        }
        self.dispatch(config_transaction(SetReadOnly(read_only)), cx);
    }

    /// Update theme appearance (`dark`, `scale`) via a typed configuration
    /// transaction (`TA-21`).
    pub fn set_appearance(
        &mut self,
        dark: bool,
        scale: crate::typography::Scale,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(config_transaction(SetAppearance { dark, scale }), cx);
    }

    /// Commit an open composition and notify plugins when keyboard focus leaves
    /// the editor.
    pub(in crate::file_bench::engines::view) fn watch_focus(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blur.is_none() {
            self.blur = Some(cx.on_blur(&self.focus, window, |this, _, cx| {
                this.pointer.link_press = None;
                let mut notify = false;
                if this.pointer.drag.take().is_some() {
                    this.focused_before = false;
                    this.extensions.selection_changed(&this.state, false, false);
                    notify = true;
                }
                this.commit_composition(cx);
                for plugin in &mut this.extensions.plugins {
                    notify |= plugin.on_blur(&this.state);
                }
                if notify {
                    cx.notify();
                }
            }));
        }
    }

    pub fn set_chrome_inset(&mut self, top: f32, cx: &mut Context<Self>) {
        if self.chrome_inset != top {
            self.dispatch(config_transaction(SetChromeInset(top)), cx);
        }
    }

    pub fn chrome_inset(&self) -> f32 {
        self.chrome_inset
    }

    fn effective_chrome_inset(&self) -> f32 {
        if self.has_header_banner {
            0.
        } else {
            self.chrome_inset
        }
    }

    /// How far the document is scrolled from its top.
    pub fn scroll_top(&self) -> f32 {
        self.scroll_y
    }

    /// Restore vertical scroll offset (`WB-10`).
    pub fn set_scroll_top(&mut self, y: f32, cx: &mut Context<Self>) {
        let clamped = y.max(0.);
        self.pointer.reveal_caret = false;
        self.pointer.reveal_top = None;
        self.held_anchor = None;
        if self.scroll_y != clamped {
            self.scroll_y = clamped;
            cx.notify();
        }
    }

    /// Scroll so the block holding `offset` starts `margin` below the
    /// viewport top, without moving the selection or focus. The jump uses
    /// the height plan at once and settles on the laid-out block.
    pub fn scroll_to_top_of(&mut self, offset: usize, margin: f32, cx: &mut Context<Self>) {
        let offset = self.state.doc.clamp(offset);
        self.pointer.reveal_caret = false;
        self.held_anchor = None;
        self.pointer.reveal_top = Some((offset, margin));
        if let Some((top, _)) = self.estimated_block_of(offset) {
            self.scroll_y = (top - margin).clamp(0., self.max_scroll().max(0.));
        }
        cx.notify();
    }

    /// The document top of the block holding `offset`, as the last frame's
    /// height plan has it (laid out or estimated); `None` before a frame.
    /// `O(log n)` in the number of blocks.
    pub fn block_top_of(&self, offset: usize) -> Option<f32> {
        self.estimated_block_of(self.state.doc.clamp(offset))
            .map(|(top, _)| top)
    }

    pub fn dark(&self) -> bool {
        self.dark
    }

    pub fn surface(&self) -> &super::decoration::Surface {
        self.caches.decorations.surface()
    }

    pub fn layout(&self) -> Option<&Rc<DocLayout>> {
        self.caches.layout.as_ref()
    }

    #[cfg(test)]
    pub fn replace_extension_for_tests(
        &mut self,
        extension: Box<dyn EditorExtension>,
        cx: &mut Context<Self>,
    ) {
        self.extensions = ExtensionSet::single(extension);
        self.extensions.ensure_keymaps_registered(cx);
        self.caches.doc_deco_key = None;
        self.caches.reveal_deco_key = None;
        cx.notify();
    }

    #[cfg(test)]
    pub fn decorations(&self) -> Cow<'_, Decorations> {
        self.caches.decorations.as_decorations()
    }

    #[cfg(test)]
    pub fn doc_layer_rebuilds(&self) -> u64 {
        self.caches.doc_layer_rebuilds
    }

    #[cfg(test)]
    pub fn height_map_stats(&self) -> (u64, u64) {
        self.caches.heights.borrow().stats()
    }

    #[cfg(test)]
    pub fn paragraph_cache_stats(&self) -> (u64, u64) {
        let c = self.caches.paragraph_cache.borrow();
        (c.hits, c.misses)
    }

    #[cfg(test)]
    pub fn last_undo_weight(&self) -> Option<usize> {
        self.history.last_undo_weight()
    }
}
