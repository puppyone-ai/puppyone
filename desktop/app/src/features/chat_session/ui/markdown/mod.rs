//! Port of `AgentMarkdownDocument` (`react-markdown` + `remark-gfm`) with the
//! `.desktop-agent-markdown` rules of `styles/transcript.css`:
//! `source -> cache/streaming -> parse (+ autolink) -> ast -> blocks/inline/code/table/mermaid -> RichText`.
//! Parsing, the AST and the reference classifier are core's
//! (`po_client::…::domain::markdown`); this module lays them out.
pub(crate) mod artifact_card;
mod blocks;
mod cache;
mod chips;
mod code;
pub(crate) mod highlight;
mod inline;
mod inline_images;
#[cfg(test)]
#[path = "../../../../../../../tests/regression/chat/integration/po_app/ui/markdown/tests.rs"]
mod integration_tests;
mod math;
pub(crate) mod media;
mod mermaid;
mod table;

pub(crate) use crate::features::chat_session::domain::markdown::{ast, parse, reference};

pub use media::WorkspaceMediaSource;

use crate::features::chat_session::domain::stream_presentation::MessageRevealState;
use crate::ui::components::Icon;
use crate::ui::rich_text::{DocumentSelection, RichText};
use crate::{theme, theme::Theme};
use gpui::{prelude::*, *};
use gpui_kit::component::Sizable as _;
use std::{ops::Range, path::PathBuf, rc::Rc};

use ast::*;
use blocks::*;
use cache::{cached_parse, cached_parse_split};

pub type OpenFileCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type OpenUrlCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type HorizontalScrollCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type CopyFeedbackCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Interactive navigation handlers and workspace media source passed into
/// Markdown rendering so file/web chips and inline images open directly in
/// Right Sidebar and load across Channel 2 (Local, Remote computer, or Cloud).
#[derive(Clone, Default)]
pub struct RenderActions {
    pub workspace_root: Option<PathBuf>,
    pub media_source: Option<WorkspaceMediaSource>,
    pub on_open_file: Option<OpenFileCallback>,
    pub on_open_url: Option<OpenUrlCallback>,
    /// Shared host-level vertical/horizontal scroll-gesture latch from `TranscriptView`.
    pub scroll_latch: Option<crate::ui::scroll_axis::ScrollGestureLatch>,
    /// Notifies the cached transcript list when a nested wide code block or table pans horizontally.
    pub on_horizontal_scroll: Option<HorizontalScrollCallback>,
    /// Key of the code/artifact block currently showing transient `Copied` feedback.
    pub copied_key: Option<String>,
    /// Notifies the host (e.g. `TranscriptView`) that `copy_key` was just copied
    /// so the cached list repaints its checkmark confirmation and auto-resets it.
    pub on_copy: Option<CopyFeedbackCallback>,
}

/// A template's typeface for reading text; `None` is the product sans.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub family: Option<SharedString>,
    pub italic: bool,
}

pub struct Context<'a> {
    pub(super) template: Option<&'a po_ui_templates::surface::Node>,
    /// The typeface of the block being laid out (paragraphs and headings).
    pub(super) face: Face,
    pub t: Theme,
    pub key: String,
    pub order: u64,
    pub row_index: usize,
    pub selection: Option<DocumentSelection>,
    pub join_before: &'static str,
    pub next_join_override: Option<&'static str>,
    pub streaming_open_fence: bool,
    /// True while rendering the active trailing block of an in-flight stream;
    /// routes caches through ephemeral scratch slots to prevent global LRU churn.
    pub streaming_ephemeral: bool,
    /// Optional per-message ink reveal tracker for smooth soft-bloom streaming.
    pub reveal: Option<&'a mut MessageRevealState>,
    pub reveal_now_ms: u64,
    pub window: &'a mut Window,
    pub app: &'a mut App,
    /// Width of the block being laid out (tables need it for auto layout).
    pub width: f32,
    /// The text alignment of the table column being laid out.
    pub align: Option<TextAlign>,
    /// Optional ink override for muted blocks (table headers, blockquotes).
    pub ink_override: Option<Rgba>,
    /// Workspace root for resolving relative inline image previews.
    pub workspace_root: Option<PathBuf>,
    /// Abstract Channel 2 workspace media loader (`Workspace::markdown_asset_bytes`).
    pub media_source: Option<WorkspaceMediaSource>,
    /// Opens a mentioned file in Right Sidebar `Surface::Preview` (or editor).
    pub on_open_file: Option<OpenFileCallback>,
    /// Opens a mentioned web URL in Right Sidebar `Surface::Browser`.
    pub on_open_url: Option<OpenUrlCallback>,
    /// Shared host-level gesture latch preventing vertical scroll from drifting
    /// nested code blocks and tables sideways.
    pub scroll_latch: crate::ui::scroll_axis::ScrollGestureLatch,
    /// Repaints the enclosing cached list when an inline horizontal scrollport moves.
    pub on_horizontal_scroll: Option<HorizontalScrollCallback>,
    /// Key of the code/artifact block currently showing transient `Copied` feedback.
    pub copied_key: Option<String>,
    /// Notifies the host when a code/artifact block was copied.
    pub on_copy: Option<CopyFeedbackCallback>,
}

/// Renders an Agent answer `width` wide. `key` identifies the message.
#[cfg(test)]
pub fn render(
    text: &str,
    t: Theme,
    key: &str,
    order: u64,
    width: f32,
    window: &mut Window,
    app: &mut App,
) -> Div {
    render_impl(
        None,
        text,
        t,
        key,
        order,
        0,
        width,
        false,
        None,
        None,
        None,
        0,
        RenderActions::default(),
        window,
        app,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn render_with_actions(
    text: &str,
    t: Theme,
    key: &str,
    order: u64,
    width: f32,
    actions: RenderActions,
    window: &mut Window,
    app: &mut App,
) -> Div {
    render_impl(
        None,
        text,
        text_theme(t),
        key,
        order,
        0,
        width,
        false,
        None,
        None,
        None,
        0,
        actions,
        window,
        app,
    )
}

#[cfg(test)]
fn text_theme(t: Theme) -> Theme {
    t
}

/// Renders an Agent answer inside a `TranscriptView`, sharing its single
/// [`DocumentSelection`] handle and keeping streaming Markdown pixel-stable
/// with two-zone caching and optional soft ink reveal fade-in.
#[allow(clippy::too_many_arguments)]
pub fn render_in_transcript(
    template: &po_ui_templates::surface::Node,
    text: &str,
    t: Theme,
    key: &str,
    row_index: usize,
    width: f32,
    streaming: bool,
    language_hint: Option<&str>,
    selection: DocumentSelection,
    reveal: Option<&mut MessageRevealState>,
    reveal_now_ms: u64,
    actions: RenderActions,
    window: &mut Window,
    app: &mut App,
) -> Div {
    render_impl(
        Some(template),
        text,
        t,
        key,
        0,
        row_index,
        width,
        streaming,
        language_hint,
        Some(selection),
        reveal,
        reveal_now_ms,
        actions,
        window,
        app,
    )
}

/// Extracts clean rendered plain text for an Agent Markdown message (reusing
/// the parsed AST cache), used for `SelectAll` and offscreen virtualized copy.
pub fn plain_text(text: &str) -> String {
    let cached = cached_parse(text, false);
    plain_blocks(&cached.blocks)
}

/// `resolveMarkdownContentLanguage(text, locale)`: the message's language,
/// from its own script before the interface's.
pub fn language(text: &str) -> SharedString {
    crate::file_bench::viewers::markdown::resolve_content_language(
        text,
        &crate::localization::current().code,
        None,
    )
    .language
    .into()
}

#[allow(clippy::too_many_arguments)]
fn render_impl(
    template: Option<&po_ui_templates::surface::Node>,
    text: &str,
    t: Theme,
    key: &str,
    order: u64,
    row_index: usize,
    width: f32,
    streaming: bool,
    language_hint: Option<&str>,
    selection: Option<DocumentSelection>,
    reveal: Option<&mut MessageRevealState>,
    reveal_now_ms: u64,
    actions: RenderActions,
    window: &mut Window,
    app: &mut App,
) -> Div {
    let a = super::theme::AgentTheme::new(&t);
    let split = cached_parse_split(text, streaming);
    let language: SharedString = match language_hint {
        Some(lang) if !lang.is_empty() => SharedString::from(lang.to_owned()),
        _ => language(text),
    };
    let selector = format!("agent-markdown-lang:{language}");
    let mut cx = Context {
        template,
        t,
        key: key.to_owned(),
        order,
        row_index,
        selection,
        join_before: "\n",
        next_join_override: None,
        streaming_open_fence: split.open_fence,
        streaming_ephemeral: false,
        reveal,
        reveal_now_ms,
        window,
        app,
        width,
        align: None,
        ink_override: None,
        face: Face::default(),
        workspace_root: actions.workspace_root,
        media_source: actions.media_source,
        on_open_file: actions.on_open_file,
        on_open_url: actions.on_open_url,
        scroll_latch: actions.scroll_latch.unwrap_or_default(),
        on_horizontal_scroll: actions.on_horizontal_scroll,
        copied_key: actions.copied_key,
        on_copy: actions.on_copy,
    };
    let first_block = split.stable.first().or_else(|| split.tail.first());
    let last_block = split.tail.last().or_else(|| split.stable.last());
    let top = first_block.map_or(0., inner_top);
    let bottom = last_block.map_or(0., inner_bottom);
    let content = crate::ui::fonts::with_content_language(Some(&language), || {
        flow_split(&split.stable, &split.tail, &mut cx, "root")
    });
    div()
        .debug_selector(move || selector)
        .w_full()
        .min_w_0()
        .pt(px(top))
        .pb(px(bottom))
        .text_color(a.text)
        .child(content)
}
