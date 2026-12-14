# gpui-base 0.8.0, patched for PuppyOne

This is the crates.io release of `gpui-base` 0.8.0 with fourteen additions, used
through `[patch.crates-io]` in `puppy-one-rust/Cargo.toml`. Nothing else
differs from the published source.

## The patch: `GutterMetrics`

The code viewer's gutter must match the product's CodeMirror gutter
(`packages/shared-ui/src/styles/editor/code-editor.css`): a 36 px line-number
column (8 / 9 px paddings, the hint size, numbers right-aligned, 34% text, the
active number in the text colour at weight 500), a 16 px fold column, an 8 px
text inset inside the line, an active-line background that starts at the
gutter's edge and never covers it, and no content padding.

`InputBaseState::set_gutter_metrics(Some(GutterMetrics { .. }))` turns that
on; without it (the default) the editor keeps its own gutter. Only the code
viewer (`src/editor/viewers/code/style.rs::gutter`) sets it.

Verified by `tools/capture-workbench.py --suite editor` against the product
pane (`tools/reference-editor.mjs`).

## The patch: `replay_undo`

The HTML viewer's Edit mode (`src/editor/viewers/html_visual.rs`) edits the
document through the code editor while that editor is not rendered; its
undo and redo must run the same history. `InputBaseState::replay_undo(redo,
window, cx)` is the `Undo` / `Redo` action handlers' body made public, so the
history can be replayed without dispatching an action to a focused element.

```diff
--- registry/gpui-base-0.8.0/src/input/base/state.rs
+++ vendor/gpui-base/src/input/base/state.rs
@@ pub(super) fn redo
     pub(super) fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
         self.replay_history(false, window, cx);
     }
+
+    /// PuppyOne patch: replay the undo history directly, for an editor that
+    /// another view of the same document drives while it is not in the
+    /// element tree (actions only reach focused, rendered inputs).
+    pub fn replay_undo(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
+        self.replay_history(!redo, window, cx);
+    }
```

## The patch: history retention

The product bounds every document's undo history with
`DOCUMENT_HISTORY_POLICY` (200 entries, 8 MiB of text counted in UTF-16
bytes, newest kept; an entry larger than the whole budget is not kept). The
upstream undo manager keeps 1000 transactions and no byte budget.
`InputBaseState::set_history_retention(transactions, bytes)` sets such a
retention: `UndoManager` tracks each transaction's weight (removed plus
inserted text, UTF-16 bytes) incrementally and drops the oldest undo entries,
then redo entries, after every push. Without it (the default) nothing
changes. The code viewer sets the product policy
(`src/editor/viewers/code/mod.rs`, tests in `code/tests.rs`).

## The patch: owner hover reveals the scrollbar

The product's scrollbar primitive (`src/styles/scrollbars.css` with
`ScrollbarActivity`) shows its thumb while the pointer is anywhere over the
scroll owner, not only over the scrollbar lane, and for 900 ms after it
scrolls. In `ScrollbarMode::Hover` the scrollbar now also tracks a pointer
over its viewport hitbox (`owner_hovered`), which reveals it like lane hover
but without extending the idle hold, so the thumb leaves with the pointer as
CSS `:hover` does. Other modes are unchanged. The app installs the mode and
the product geometry once (`theme::product_scrollbar`).

```diff
155a156,158
>     /// PuppyOne patch: the pointer is over the scrolled viewport (the scroll
>     /// owner), which reveals a [`ScrollbarMode::Hover`] scrollbar.
>     owner_hovered: bool,
175a179
>             owner_hovered: false,
585a590,597
>         state
>     }
> 
>     /// PuppyOne patch: owner hover reveals without extending the idle hold,
>     /// so the thumb leaves with the pointer (CSS `:hover`).
>     fn with_owner_hovered(&self, hovered: bool) -> Self {
>         let mut state = *self;
>         state.owner_hovered = hovered;
1333c1345,1347
<         let is_hovered = inner.hovered_axis.is_some() || inner.hovered_on_thumb.is_some();
---
>         let is_hovered = inner.hovered_axis.is_some()
>             || inner.hovered_on_thumb.is_some()
>             || (mode.is_hover() && inner.owner_hovered);
1595a1610,1626
>         // PuppyOne patch: in hover mode the whole viewport reveals the
>         // scrollbar, as the product's `[data-po-scrollbar]:hover` does.
>         if is_hover_to_show {
>             let viewport = prepaint.hitbox.clone();
>             let state = scrollbar_state.clone();
>             window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
>                 if !phase.bubble() {
>                     return;
>                 }
>                 let hovered = viewport.is_hovered(window);
>                 if state.get().owner_hovered != hovered {
>                     state.set(state.get().with_owner_hovered(hovered));
>                     cx.notify(view_id);
>                 }
>             });
>         }
> 
```

## The patch: a text colour mark

The product's Markdown colours some inline spans on their own — a comment
in the markup colour, a link definition's label in the link colour — and
the editor paints every span through `TextMark`, which knew weight, style,
strikethrough, underline, code, a highlight background and a link, but no
colour. `TextMark::color: Option<Hsla>` is that colour: `merge` keeps the
latest, and `mark_highlight` writes it as the run's `HighlightStyle::color`
(a link's own colour still applies over it). GPUI blends a highlight colour
over the text's, so a fully transparent one is written as `fade_out: 1`
instead: the glyphs keep their room but are not painted (a footnote
reference's digits, which the editor paints as a superscript over them).
`None` (the default) changes nothing. The Markdown editor's marks set it
(`src/editor/view/projection.rs`).

```diff
--- registry/gpui-base-0.8.0/src/text/node.rs
+++ vendor/gpui-base/src/text/node.rs
@@ pub struct TextMark
     pub highlight: Option<Hsla>,
+    /// PuppyOne patch: the text's own colour (`None` keeps the paragraph's).
+    pub color: Option<Hsla>,
     pub link: Option<LinkMark>,
@@ pub fn merge
+        if other.color.is_some() {
+            self.color = other.color;
+        }
@@ fn mark_highlight
+    if let Some(color) = mark.color {
+        if color.a == 0. {
+            highlight.fade_out = Some(1.);
+        } else {
+            highlight.color = Some(color);
+        }
+    }
```

## The patch: inline code padding and plain links

The product's Markdown sets inline code in the code font with the theme's
padding (`--po-md-inline-code-padding`, `0` in the built-in themes) and
draws links in the link colour without an underline (`.cm-md-syntax-link`
has no text decoration). Kit pads every inline code run by a fixed 4px on
each side and underlines every link. `TextViewStyle::with_inline_code_padding`
sets the side padding: `InlineHighlight::code_padding` carries it with the
code run, and every place that adds `INLINE_CODE_PADDING` asks
`inline::code_padding(highlights)` instead (the default stays 4px).
`TextViewStyle::with_link_underline(false)` leaves links without the
underline (`link_underline` returns `None`). Unset, nothing changes. The
Markdown editor sets both from its theme (`src/editor/view/editor.rs`).

## The patch: inline code scale and bold weight

The app sets text in the platform's own faces and bundles none, so it can no
longer cancel Kit's inline-code size (0.875 of the text) or its bold mark
(700) with purpose-built families. The product keeps inline code at the
text size (`--po-md-inline-code-font-size` unset) and draws strong text at
`--po-md-strong-weight` (600). `TextViewStyle::with_inline_code_scale` sets
the code run's size fraction (`InlineHighlight::font_size_scale`, default
0.875) and `TextViewStyle::with_bold_weight` the bold mark's weight (default
bold); `mark_highlight` reads both. Unset, nothing changes. The Markdown
editor sets 1 and 600 (`src/editor/view/editor.rs`).

## The patch: inline code keeps its own size range

`text_size_ranges` (`src/text/inline.rs`) splits a line where the font size
changes and merged neighbours of equal scale. With the code scale at 1 (the
patch above) an inline code span merged with the plain text around it, and
the compact code background, painted over the whole range, covered the
line. A highlight with a `font_size_scale` now stays its own range at any
scale, as it always did upstream at 0.875. Neutral's inline code background
is transparent, so only a theme that gives inline code a background showed
it (checked with a theme that does, by dev-capture screenshot; this crate's
own tests do not run in the workspace).

## The patch: observed accessibility range values

`test_support::ElementSnapshot` exposes `numeric_value`, `min_numeric_value`
and `max_numeric_value` from the actual AccessKit node written by the element
in prepaint. They are optional, so an unknown reading cannot look like zero.
The native Plan acceptance tests use these values together with the element's
role and label to verify its one authoritative progress indicator. No semantic
values are injected by the test helper; normal builds without test support do
not collect snapshots. This verifies native element semantics, not an OS
screen-reader session.

## The patch: a modal host takes the pointer

The dialog host covers the window, but upstream it only stops presses on its
backdrop: GPUI hit-tests every hitbox under the pointer, so the content
beneath a modal kept its hover styles, cursor and tooltips, and scrolled under
the wheel. GPUI Component wraps this host in an occluding element of its own;
PuppyOne uses the host directly (`src/ui/components/dialog.rs`, the Settings
host, the Cloud sign-in), so the host occludes itself. Its backdrop and popup
are hit-tested before it and keep their presses, so a backdrop press still
dismisses. A press above `dismiss_below_y` no longer reaches the window beneath
(PuppyOne leaves it at 0).

```diff
--- registry/gpui-base-0.8.0/src/dialog.rs
+++ vendor/gpui-base/src/dialog.rs
@@ fn render
                 div()
                     .id(("dialog-host", self.layer))
                     .test_support()
+                    .occlude()
                     .absolute()
```

## Upgrading

Re-copy the new release into `vendor/gpui-base`, re-apply the diff below, and
re-run the editor pixel suite. Drop the patch once upstream offers gutter
metrics.

```diff
diff -ru registry/gpui-base-0.8.0/src/input/base/element.rs vendor/gpui-base/src/input/base/element.rs
--- registry/gpui-base-0.8.0/src/input/base/element.rs	2006-07-24 09:21:28
+++ vendor/gpui-base/src/input/base/element.rs	2026-10-29 18:27:13
@@ -1170,7 +1170,26 @@
         // line count up to seven digits.
         let line_number_len = line_number_len(total_lines);
 
-        let mut line_number_width = if state.mode.line_number() {
+        let metrics = state.gutter_metrics.filter(|_| state.mode.line_number());
+        let mut line_number_width = if let Some(g) = metrics {
+            // PuppyOne patch: CodeMirror sizes the column for the largest
+            // line number (its spacer), at least `number_width` wide.
+            let digits = total_lines.max(1).ilog10() as usize + 1;
+            let spacer = window.text_system().shape_line(
+                "9".repeat(digits).into(),
+                g.number_font_size,
+                &[TextRun {
+                    len: digits,
+                    font: style.font(),
+                    color: gpui::black(),
+                    background_color: None,
+                    underline: None,
+                    strikethrough: None,
+                }],
+                None,
+            );
+            (spacer.width + g.number_padding_left + g.number_padding_right).max(g.number_width)
+        } else if state.mode.line_number() {
             let empty_line_number = window.text_system().shape_line(
                 "+".repeat(line_number_len).into(),
                 font_size,
@@ -1194,8 +1213,11 @@
 
         if state.mode.is_folding() {
             // Add extra space for fold icons
-            line_number_width += FOLD_ICON_HITBOX_WIDTH
+            line_number_width += metrics.map_or(FOLD_ICON_HITBOX_WIDTH, |g| g.fold_width)
         }
+        if let Some(g) = metrics {
+            line_number_width += g.text_inset;
+        }
 
         (line_number_width, line_number_len)
     }
@@ -1406,10 +1428,17 @@
 
         // Second pass: create and prepaint icons
         let line_height = last_layout.line_height;
-        let line_number_width =
-            last_layout.line_number_width - LINE_NUMBER_RIGHT_MARGIN - FOLD_ICON_HITBOX_WIDTH;
+        let metrics = self.state.read(cx).gutter_metrics;
+        let fold_width = metrics.map_or(FOLD_ICON_HITBOX_WIDTH, |g| g.fold_width);
+        let line_number_width = match metrics {
+            // PuppyOne patch: the fold column ends where the text inset begins.
+            Some(g) => last_layout.line_number_width - g.text_inset - g.fold_width,
+            None => {
+                last_layout.line_number_width - LINE_NUMBER_RIGHT_MARGIN - FOLD_ICON_HITBOX_WIDTH
+            }
+        };
         let icon_relative_pos = point(
-            (FOLD_ICON_HITBOX_WIDTH - FOLD_ICON_WIDTH).half(),
+            (fold_width - FOLD_ICON_WIDTH).half(),
             (line_height - FOLD_ICON_WIDTH).half(),
         );
 
@@ -1421,7 +1450,7 @@
                     origin_x + icon_relative_pos.x + line_number_width,
                     bounds.origin.y + icon_relative_pos.y + info.offset_y,
                 ),
-                size(FOLD_ICON_HITBOX_WIDTH, line_height),
+                size(fold_width, line_height),
             );
 
             // Create and prepaint icon
@@ -3008,20 +3037,31 @@
         );
 
         let state = self.state.read(cx);
+        let metrics = state.gutter_metrics;
         let line_numbers = if state.mode.line_number() {
             let mut line_numbers = Vec::with_capacity(last_layout.visible_buffer_lines.len());
+            // PuppyOne patch: the product gutter's colours, size and the
+            // active number's weight (`.cm-activeLineGutter`).
+            let number_size = metrics.map_or(text_size, |g| g.number_font_size);
+            let active_font = {
+                let mut font = style.font();
+                if let Some(g) = metrics {
+                    font.weight = g.active_number_weight;
+                }
+                font
+            };
             let other_line_runs = vec![TextRun {
                 len: line_number_len,
                 font: style.font(),
-                color: state.editor_style.muted_foreground,
+                color: metrics.map_or(state.editor_style.muted_foreground, |g| g.number_color),
                 background_color: None,
                 underline: None,
                 strikethrough: None,
             }];
             let current_line_runs = vec![TextRun {
                 len: line_number_len,
-                font: style.font(),
-                color: state.editor_style.foreground,
+                font: active_font,
+                color: metrics.map_or(state.editor_style.foreground, |g| g.active_number_color),
                 background_color: None,
                 underline: None,
                 strikethrough: None,
@@ -3050,7 +3090,7 @@
                 sub_lines.push(
                     window
                         .text_system()
-                        .shape_line(line_no, text_size, &runs, None),
+                        .shape_line(line_no, number_size, &runs, None),
                 );
                 for _ in 0..line.wrapped_lines.len().saturating_sub(1) {
                     sub_lines.push(ShapedLine::default());
@@ -3149,6 +3189,12 @@
             editor_style.background
         };
 
+        // PuppyOne patch: the product gutter, when the owner set one.
+        let (metrics, fold_column) = {
+            let state = self.state.read(cx);
+            (state.gutter_metrics, state.mode.is_folding())
+        };
+
         // Paint active line
         let mut offset_y = px(0.);
         if let Some(line_numbers) = prepaint.line_numbers.as_ref() {
@@ -3160,13 +3206,17 @@
                 .zip(prepaint.last_layout.visible_buffer_lines.iter())
             {
                 let is_active = prepaint.current_row == Some(buffer_line);
-                let p = point(input_bounds.origin.x, origin.y + offset_y);
+                // PuppyOne patch: the active line starts at the gutter's edge.
+                let gutter = metrics.map_or(px(0.), |g| {
+                    prepaint.last_layout.line_number_width - g.text_inset
+                });
+                let p = point(input_bounds.origin.x + gutter, origin.y + offset_y);
                 let height = line_height * lines.len() as f32;
                 // Paint the current line background
                 if is_active {
                     if let Some(bg_color) = active_line_color {
                         window.paint_quad(fill(
-                            Bounds::new(p, size(bounds.size.width, height)),
+                            Bounds::new(p, size(bounds.size.width - gutter, height)),
                             bg_color,
                         ));
                     }
@@ -3356,12 +3406,16 @@
             let gutter_bg = editor_style
                 .editor_gutter_background
                 .unwrap_or(editor_background);
-            let gutter_bounds = editor_gutter_bounds(
+            let mut gutter_bounds = editor_gutter_bounds(
                 input_bounds,
                 prepaint.last_layout.line_number_width,
                 prepaint.ghost_lines_height,
                 editor_paddings,
             );
+            // PuppyOne patch: the text inset belongs to the line, not the gutter.
+            if let Some(g) = metrics {
+                gutter_bounds.size.width -= g.text_inset;
+            }
             window.paint_quad(fill(gutter_bounds, gutter_bg));
 
             // Each item is the normal lines.
@@ -3374,7 +3428,7 @@
 
                 let height = line_height * lines.len() as f32;
                 // paint active line number background
-                if is_active {
+                if is_active && metrics.is_none() {
                     if let Some(bg_color) = active_line_color {
                         window.paint_quad(fill(
                             Bounds::new(
@@ -3387,7 +3441,22 @@
                 }
 
                 for line in lines {
-                    _ = line.paint(p, line_height, TextAlign::Left, None, window, cx);
+                    // PuppyOne patch: numbers right-aligned in their column.
+                    let at = match metrics {
+                        Some(g) => {
+                            let column = prepaint.last_layout.line_number_width
+                                - g.text_inset
+                                - if fold_column { g.fold_width } else { px(0.) };
+                            point(
+                                gutter_bounds.origin.x + column
+                                    - g.number_padding_right
+                                    - line.width,
+                                p.y,
+                            )
+                        }
+                        None => p,
+                    };
+                    _ = line.paint(at, line_height, TextAlign::Left, None, window, cx);
                     offset_y += line_height;
                 }
 
diff -ru registry/gpui-base-0.8.0/src/input/base/state.rs vendor/gpui-base/src/input/base/state.rs
--- registry/gpui-base-0.8.0/src/input/base/state.rs	2006-07-24 09:21:28
+++ vendor/gpui-base/src/input/base/state.rs	2026-10-29 18:30:03
@@ -11,6 +11,7 @@
     UTF16Selection, WeakFocusHandle, Window, actions, div, point, prelude::FluentBuilder as _, px,
 };
 use gpui::{Autocapitalize, TextInputAction, TextInputConfiguration};
+use gpui::{FontWeight, Hsla};
 use ropey::{Rope, RopeSlice};
 use serde::Deserialize;
 use std::borrow::Cow;
@@ -405,7 +406,30 @@
 /// public: an alias is only as usable as the type behind it, so hiding this
 /// would leave `InputState` unable to do anything. Prefer naming the aliases
 /// — write `InputState`, not `InputBaseState<InputMode>`.
+/// PuppyOne patch: the code editor's gutter as the product draws it
+/// (CodeMirror `.cm-lineNumbers` / `.cm-foldGutter`). Without it the editor
+/// keeps its own gutter.
+#[derive(Clone, Copy, Debug, PartialEq)]
+pub struct GutterMetrics {
+    /// The line-number column (border box), its paddings and font size;
+    /// numbers are right-aligned inside the paddings.
+    pub number_width: Pixels,
+    pub number_padding_left: Pixels,
+    pub number_padding_right: Pixels,
+    pub number_font_size: Pixels,
+    pub number_color: Hsla,
+    pub active_number_color: Hsla,
+    pub active_number_weight: FontWeight,
+    /// The fold column after the numbers.
+    pub fold_width: Pixels,
+    /// Space between the gutter and the text, inside the line (its active
+    /// line background starts at the gutter's edge; the gutter has none).
+    pub text_inset: Pixels,
+}
+
 pub struct InputBaseState<M: InputModeKind> {
+    /// The product gutter (PuppyOne patch); `None` keeps the default one.
+    pub(super) gutter_metrics: Option<GutterMetrics>,
     /// State only this mode needs. See [`InputModeKind::Extras`].
     pub(crate) extras: M::Extras,
     pub(super) focus_handle: FocusHandle,
@@ -918,6 +942,7 @@
             editor_scrollbar_snapshot: Cell::new(None),
             longest_line_width: Cell::new(None),
             editor_paddings: Edges::default(),
+            gutter_metrics: None,
             deferred_scroll_offset: None,
             placeholder: SharedString::default(),
             mask_pattern: MaskPattern::default(),
@@ -1021,8 +1046,22 @@
 
     /// Set presentation padding for multi-line text and its scrollbar layout.
     #[doc(hidden)]
-    pub fn set_editor_paddings(&mut self, paddings: Edges<Pixels>) {
+    pub fn set_editor_paddings(&mut self, mut paddings: Edges<Pixels>) {
+        // The product code editor has no content padding: its gutter starts
+        // at the edge and the first line at the top (`.cm-content`'s padding
+        // resolves to 0).
+        if self.gutter_metrics.is_some() {
+            paddings = Edges::default();
+        }
         self.editor_paddings = paddings;
+    }
+
+    /// PuppyOne patch: draw the product gutter ([`GutterMetrics`]).
+    pub fn set_gutter_metrics(&mut self, metrics: Option<GutterMetrics>) {
+        self.gutter_metrics = metrics;
+        if metrics.is_some() {
+            self.editor_paddings = Edges::default();
+        }
     }
 
     pub fn apply_highlighter_fold_candidates(
diff -ru registry/gpui-base-0.8.0/src/input/mod.rs vendor/gpui-base/src/input/mod.rs
--- registry/gpui-base-0.8.0/src/input/mod.rs	2006-07-24 09:21:28
+++ vendor/gpui-base/src/input/mod.rs	2026-10-29 18:26:27
@@ -91,6 +91,7 @@
     DiagnosticSummary, DiagnosticTag, RelatedInformation,
 };
 pub use display_map::{BufferPoint, DisplayMap, DisplayPoint, FoldRange, WrappingIndent};
+pub use state::GutterMetrics;
 pub use editor::{Editor, EditorState};
 pub use highlighting::{
     DiagnosticColors, FoldIconRenderer, HighlightStyleResolver, InputEditorStyle, InputHighlighter,
```

## The patch: dialog accessible name

`Dialog::accessibility_label` names the existing native modal node without
creating a second dialog or focus scope. The application wrapper uses the title
by default, and custom headings explicitly supply the same label. Rendered
Homepage import-dialog tests inspect the native Dialog role and label.

## The patch: aligned editor geometry

Whole-leaf editor geometry records the text alignment used during prepaint.
Caret positions and inverse hit testing apply each wrapped row's horizontal
offset, so centered and right-aligned table content has the same painted and
interactive coordinates. Piece-based inline flows keep their already positioned
fragment geometry. `EditorSink::report_aligned` defaults to the previous report
hook for custom sinks. Native table acceptance covers ready image placement,
aligned link clicks, and caret/hit round trips across wrapped rows.

## The patch: `Positioner::tracked_corner_position` visibility

Deferred `SubmenuRow` overlays render outside the parent `AnchoredMenu` or
`PopoverMenu` hitbox, so the parent's capture-phase `on_mouse_down_out` handler
would otherwise dismiss the menu on `MouseDown` before a submenu item's
`on_click` could run. Exposing `Positioner::tracked_corner_position` as `pub`
lets `src/ui/components/menu.rs` capture each active deferred submenu's live
corner position (surviving `.cached()` view replays) so `menu::submenu_contains`
can skip parent dismissal in `src/ui/components/menu.rs` and
`src/ui/components/popover.rs` when the click lands inside an open submenu.

```diff
--- registry/gpui-base-0.8.0/src/positioner.rs
+++ vendor/gpui-base/src/positioner.rs
@@ -152,7 +152,7 @@ impl Positioner {
     }
 
     // Read after trigger prepaint so an open popup follows a moving trigger.
-    pub(crate) fn tracked_corner_position(mut self, position: Rc<Cell<Point<Pixels>>>) -> Self {
+    pub fn tracked_corner_position(mut self, position: Rc<Cell<Point<Pixels>>>) -> Self {
         self.corner_position = Some(position);
         self
     }
```

## The patch: `TextSelectionHandle::set_hit_test_runs` visibility

Rich text containers that project selection ranges themselves (such as the
Agent transcript in `src/features/desktop_agent/ui/agent_rich_text.rs`) still
need double- and triple-click word/line hit testing in `WindowSelectionState`.
Exposing `TextSelectionHandle::set_hit_test_runs` as `pub` lets those
containers supply laid-out `TextSelectionRun`s directly without invoking
`update_runs`'s per-character projection walk.

```diff
--- registry/gpui-base-0.8.0/src/text_selection.rs
+++ vendor/gpui-base/src/text_selection.rs
@@ -859,7 +859,7 @@
     // Rich text renders its own selection; retain geometry only for word hit testing.
-    pub(crate) fn set_hit_test_runs(&self, runs: &[TextSelectionRun], cx: &mut App) {
+    pub fn set_hit_test_runs(&self, runs: &[TextSelectionRun], cx: &mut App) {
         *self.0.read(cx).runs.borrow_mut() = runs.to_vec();
     }
```

## The patch: selection starts in selectable text only

The window-level selection began on every left press, wherever it landed: a
press outside every participant anchored at the nearest text (as a web page
lets a drag from the margin select), and the move that followed selected
whatever it crossed. In an app that press belongs to the chrome under it —
Puppy Two's title bars, pane dividers, a pane's grip, the sidebar — so
dragging a divider across a chat selected the chat. `begin_impl` now starts
no selection when the press is inside no participant (and no anchor is being
extended with shift); a participant that wants its margins selectable
registers them, as the Agent transcript registers its whole viewport.

```diff
--- registry/gpui-base-0.8.0/src/text_selection.rs
+++ vendor/gpui-base/src/text_selection.rs
@@ fn begin_impl
         let endpoint = self.endpoint(position, window.as_deref(), cx);
+        if !endpoint.inside && previous_anchor.is_none() {
+            self.anchor = None;
+            self.cursor = None;
+            self.is_selecting = false;
+            self.publish_snapshots(cx);
+            return;
+        }
```

Verified by `a_drag_from_outside_the_text_selects_nothing` in
`src/features/desktop_agent/ui/transcript/tests/selection.rs` (it fails on
the unpatched crate).

## The patch: `TextSelectionRun::with_visual_offset` for `gpui-fast` scroll layers

When a `gpui-fast` virtual list composites held rows (`Decision::Composite` +
`Mode::Extend`), those rows are translated on the GPU without re-running
`prepaint`, so each retained `TextLayout` still stores the window origin from
the frame it was painted. `TextSelectionRun::with_visual_offset(Point<Pixels>)`
records the accumulated window-space translation (defaulting to `(0, 0)`) so
`points_for_multi_click` and `select_all_anchor_cursor` map pointer positions
into the layout's painted coordinates and translate the resulting selection
endpoints back into current window coordinates.
