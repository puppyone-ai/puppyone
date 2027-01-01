# Chinese line breaking (kinsoku)

Upstream: `gpui-pre` 0.3.9 (Zed snapshot `93d745668805029476e6d7fbb19652116fed51de`).
The source and Apache-2.0 license are vendored unchanged except for
`src/text_system/line_wrapper.rs`, `src/text_system/line_layout.rs`,
`src/elements/text.rs`, `src/window.rs` and `src/platform.rs` below.
The crate's examples are left out
(with their `[[example]]` tables in `Cargo.toml`), except the one image a
platform unit test reads.

## Native window buttons

The shared title bar calls `Window::set_traffic_light_position` when a window
uses leading controls. Expose the method on every target so this call compiles
on Linux and Windows too. Their `PlatformWindow` implementations inherit the
existing empty default. AppKit continues to handle the native buttons on macOS.

## Line wrapping

`LineWrapper::wrap_line` and `LineLayout::compute_wrap_boundaries` (the multi-run
shaping path used by `StyledText` / `RichText`) treat every non-word character as
a break opportunity, so CJK text could wrap before a full stop, comma, or question
mark (`…还是别的页面` / `？有设计稿…`, `…发给朋友` / `。`) and after an opening
bracket or quote. Agent answers in Chinese showed `。` alone on a line and `，` /
`？` at a line start.

The patch adds `is_no_line_start` (full-width closing and middle punctuation:
UAX #14 CL, CP, EX, IS and NS forms) and `is_no_line_end` (full-width opening
brackets and opening double quote `“`), skips a break opportunity before the
former or after the latter in both `line_wrapper.rs` and `line_layout.rs`, and
keeps trailing thin-space (`\u{2009}`) padding attached to inline code pills and
chips so following punctuation never starts a line. ASCII and word-character
wrapping is unchanged; a run with no other opportunity still breaks where it must.

`chinese_punctuation_stays_off_line_edges` (in
`src/features/desktop_agent/ui/agent_rich_text.rs`, since the published crate's
own tests do not build outside Zed) wraps a Chinese sentence at many widths
and checks no line starts with closing punctuation or ends with an opening
bracket; it fails on the unpatched crate. Remove this patch once upstream wrapping follows the CJK
line-start rules.

# Stale line cache ranges

A font generation can survive a changed view or a truncated prepaint. A retained
view may then refer to more line keys than the last frame used. Validate the four
slices before transferring any cached layouts. An unavailable range is a cache
miss, and the next text layout can be shaped normally. Covered by
`stale_line_ranges_miss_instead_of_indexing_a_shorter_frame`.

# Cached `TextLayout` reuse (`StyledText::with_cached_layout`)

In virtualized chat transcripts (`list()`), scrolling rebuilds visible `RichText`
elements on every frame. `TextLayout::layout` already short-circuits when its
`TextLayoutInner` holds a cached size for the same `wrap_width`, but
`StyledText::new` always started with an empty `TextLayout::default()`. Adding
`StyledText::with_cached_layout` in `src/elements/text.rs` lets
`desktop/ui/src/ui/rich_text` reuse the previously shaped
`TextLayout` across scroll frames when text, runs, style, scale factor, and
container width are unchanged, avoiding repeated `shape_text` and `resolve_font`
work on every 120Hz scroll tick.

The column width used for cache lookup is a hint. A parent can measure the
same paragraph at a different width during resize. Each hit supplies the
original shared text runs alongside the layout so remeasurement preserves
weight, italics, colors and decorations. Unchanged widths still skip shaping
without copying the run vector. Covered by `cached_reflow_preserves_inline_fonts`.

# Tail append motion for existing chats

`ListState::animate_tail_append` opts a single send into a short transition.
The list measures the displacement of the previous last row during its usual
bottom-up layout. It fills the extra visible area above that row as the new
rows enter. The previous item keeps its identity through the receipt, and
streaming growth follows normally. A reset or manual scroll cancels motion.
Other lists keep the default behavior.

The native chat integration tests in `send_stability.rs` use the test clock
and `Window::simulate_next_frame` to exercise the transition.

# Kept frames

Switching workspace lets the old workspace give way under a passing light. No
platform outside `test-support` can read a frame back as an image, so
`Window::keep_frame` keeps the paint operations of the frame on screen and
`Window::paint_kept_frame` replays them over the new content, down to an edge
that runs across the window (`FadingEdge` in `scene.rs`). A primitive crossing
the edge is cut by its content mask into pieces of one opacity each. The pieces
share one draw order, so nothing inside the kept frame changes places. Paths fade as a whole, and video, which has no opacity,
disappears halfway.

An image dropped while a frame is kept stays in the atlas until the last kept
frame is gone. Otherwise its tile could already show another image.
`Window::with_element_opacity` is public for the light that is painted on top.
Covered by
`tests/regression/workbench/component/po_app/app/organization_transition.rs`.
