//! CSS margin collapsing (`transcript.css`) and block-level GPUI rendering.
use super::{
    Context,
    artifact_card::{is_visual_html_fence, is_visual_svg_fence, render_inline_artifact_card},
    ast::*,
    chips::try_render_chip_row,
    code::code_block,
    inline::*,
    inline_images::{try_render_inline_image, try_render_paragraph_with_images},
    mermaid::mermaid,
    reference::FILE_TARGET_PREFIX,
    table::table,
};
use crate::theme::visuals;
use crate::{theme, theme::Theme, ui::rich_text::RichText};
use gpui::{prelude::*, *};
use std::rc::Rc;

/// Tight list items stay at wrapped-line cadence (0 extra margin); loose list
/// items still separate via their inner paragraphs' collapsed margins.
pub(super) const ITEM_MARGIN: f32 = 0.;
/// Gap coupling a lead-in paragraph ("Here are the 8 steps:") directly to the
/// top-level list below it — clearly tighter than a full paragraph break.
pub(super) const LEAD_IN_LIST_GAP: f32 = 4.;
/// Body line-height ratio (matches Codex's ~1.72–1.75 comfortable reading lead).
const BODY_LINE_RATIO: f32 = 1.72;
/// Left indent of ordered and unordered lists so markers form a clear secondary column.
const LIST_INDENT_EM: f32 = 2.05;

/// Two-tier chat typography: headings stay at body size (1.0em) and separate
/// sections via semibold weight + generous top spacing, avoiding noisy
/// multi-size jumps inside a conversation.
const HEADING_EM: [f32; 6] = [1., 1., 1., 1., 1., 1.];

pub(super) fn em(value: f32) -> f32 {
    value * theme::conversation_size()
}

/// `(top, bottom)` margins of a block before collapsing:
/// clear gradient between tightly grouped items and distinct blocks —
/// paragraphs 14px, headings 24px top / 4px bottom, lists 14px (coupled to a
/// lead-in paragraph at 4px in `block_gap`), structured blocks 16px.
fn margins(block: &Block) -> (f32, f32) {
    match block {
        Block::Paragraph { tight: true, .. } => (0., 0.),
        Block::Paragraph { .. } => (14., 14.),
        Block::Heading(..) => (24., 4.),
        Block::List { depth, .. } if *depth > 1 => (2., 2.),
        Block::List { .. } => (14., 14.),
        Block::Quote(_) => (16., 16.),
        Block::Code { .. } | Block::Table { .. } => (16., 16.),
        Block::Rule => (20., 20.),
        // `[data-footnotes] { margin-top: 20px }`.
        Block::Footnotes(_) => (20., 0.),
        Block::FootnoteDefinition(..) => (0., 0.),
    }
}

/// Margins that collapse through a block's edge (no padding/border there).
pub(super) fn edge_top(block: &Block) -> f32 {
    margins(block).0.max(inner_top(block))
}

pub(super) fn edge_bottom(block: &Block) -> f32 {
    margins(block).1.max(inner_bottom(block))
}

pub(super) fn inner_top(block: &Block) -> f32 {
    match block {
        Block::List { items, .. } => items.first().map_or(0., |i| {
            em(ITEM_MARGIN).max(i.blocks.first().map_or(0., edge_top))
        }),
        Block::Quote(children) => children.first().map_or(0., edge_top),
        _ => 0.,
    }
}

pub(super) fn inner_bottom(block: &Block) -> f32 {
    match block {
        Block::List { items, .. } => items.last().map_or(0., |i| {
            em(ITEM_MARGIN).max(i.blocks.last().map_or(0., edge_bottom))
        }),
        Block::Quote(children) => children.last().map_or(0., edge_bottom),
        _ => 0.,
    }
}

pub(super) fn block_gap(prev: &Block, next: &Block) -> f32 {
    if matches!(prev, Block::Heading(..))
        && matches!(next, Block::Paragraph { .. } | Block::List { .. })
    {
        // Keep a heading visually coupled to the content directly under it.
        edge_bottom(prev)
    } else if matches!(prev, Block::Paragraph { tight: false, .. })
        && matches!(next, Block::List { depth: 1, .. })
    {
        // Keep a top-level list visually attached to its lead-in sentence
        // instead of floating at a full paragraph break.
        LEAD_IN_LIST_GAP
    } else {
        edge_bottom(prev).max(edge_top(next))
    }
}

/// Inline ink palette for assistant Markdown prose. Body text, bold runs, and
/// headings share the single softened primary answer ink so emphasis comes from
/// weight alone without introducing an extra darker gray tier.
pub(super) fn inline_palette(t: &Theme, ink_override: Option<Rgba>) -> Palette {
    let a = super::super::theme::AgentTheme::new(t);
    let primary = ink_override.unwrap_or_else(|| a.prose_ink());
    let link = if t.dark { t.accent } else { t.accent_text };
    Palette {
        text: primary,
        strong: primary,
        link,
    }
}

/// Children with collapsed CSS gaps between them.
pub(super) fn flow(children: &[Block], cx: &mut Context<'_>, path: &str, is_root: bool) -> Div {
    let mut column = div().flex().flex_col().w_full().min_w_0();
    let last_index = children.len().saturating_sub(1);
    for (index, block) in children.iter().enumerate() {
        let gap = if index == 0 {
            0.
        } else {
            block_gap(&children[index - 1], block)
        };
        let is_trailing_root = is_root && index == last_index;
        column = column.child(div().w_full().min_w_0().mt(px(gap)).child(render_block(
            block,
            cx,
            &format!("{path}.{index}"),
            is_trailing_root,
        )));
    }
    column
}

/// Two-zone root block flow joining frozen `stable` blocks (`streaming_ephemeral = false`)
/// and active `tail` blocks (`streaming_ephemeral = true`) with unified root indices
/// (`"{path}.{i}"`) and identical CSS margin collapsing so block promotions have
/// 0.0px shift and continuous ink fade-in.
pub(super) fn flow_split(
    stable: &[Block],
    tail: &[Block],
    cx: &mut Context<'_>,
    path: &str,
) -> Div {
    let mut column = div().flex().flex_col().w_full().min_w_0();
    let total = stable.len() + tail.len();
    let last_total = total.saturating_sub(1);
    let prev_ephemeral = cx.streaming_ephemeral;

    cx.streaming_ephemeral = false;
    for (index, block) in stable.iter().enumerate() {
        let gap = if index == 0 {
            0.
        } else {
            block_gap(&stable[index - 1], block)
        };
        let is_trailing_root = index == last_total;
        column = column.child(div().w_full().min_w_0().mt(px(gap)).child(render_block(
            block,
            cx,
            &format!("{path}.{index}"),
            is_trailing_root,
        )));
    }

    cx.streaming_ephemeral = true;
    for (tail_idx, block) in tail.iter().enumerate() {
        let global_idx = stable.len() + tail_idx;
        let gap = if tail_idx == 0 {
            stable.last().map_or(0., |prev| block_gap(prev, block))
        } else {
            block_gap(&tail[tail_idx - 1], block)
        };
        let is_trailing_root = global_idx == last_total;
        column = column.child(div().w_full().min_w_0().mt(px(gap)).child(render_block(
            block,
            cx,
            &format!("{path}.{global_idx}"),
            is_trailing_root,
        )));
    }

    cx.streaming_ephemeral = prev_ephemeral;
    column
}

/// Splits contiguous GPUI `TextRun`s along active reveal byte ranges and scales
/// each newly revealed slice's text, background, underline, and strikethrough
/// alpha smoothly without altering layout or total byte length.
pub(super) fn apply_alpha_segments_to_runs(
    runs: &[TextRun],
    segments: &[(std::ops::Range<usize>, f32)],
) -> Vec<TextRun> {
    if segments.is_empty() || runs.is_empty() {
        return runs.to_vec();
    }
    let mut out = Vec::with_capacity(runs.len() + segments.len() * 2);
    let mut run_start = 0usize;
    for run in runs {
        let run_end = run_start + run.len;
        if run.len == 0 {
            continue;
        }
        let mut cursor = run_start;
        for (seg_range, alpha) in segments {
            if seg_range.end <= cursor {
                continue;
            }
            if seg_range.start >= run_end {
                break;
            }
            let overlap_start = seg_range.start.max(cursor);
            let overlap_end = seg_range.end.min(run_end);
            if overlap_start > cursor {
                let mut prefix = run.clone();
                prefix.len = overlap_start - cursor;
                out.push(prefix);
            }
            if overlap_end > overlap_start {
                let mut faded = run.clone();
                faded.len = overlap_end - overlap_start;
                faded.color.a *= *alpha;
                if let Some(bg) = &mut faded.background_color {
                    bg.a *= *alpha;
                }
                if let Some(ul) = &mut faded.underline
                    && let Some(c) = &mut ul.color
                {
                    c.a *= *alpha;
                }
                if let Some(st) = &mut faded.strikethrough
                    && let Some(c) = &mut st.color
                {
                    c.a *= *alpha;
                }
                out.push(faded);
                cursor = overlap_end;
            }
        }
        if cursor < run_end {
            let mut suffix = run.clone();
            suffix.len = run_end - cursor;
            out.push(suffix);
        }
        run_start = run_end;
    }
    out
}

pub(super) fn alpha_for_range(
    range: &std::ops::Range<usize>,
    segments: &[(std::ops::Range<usize>, f32)],
) -> f32 {
    if segments.is_empty() || range.is_empty() {
        return 1.;
    }
    let mid = range.start + (range.end - range.start) / 2;
    for (seg, alpha) in segments {
        if seg.start <= mid && mid < seg.end {
            return *alpha;
        }
    }
    for (seg, alpha) in segments {
        if seg.start < range.end && seg.end > range.start {
            return *alpha;
        }
    }
    1.
}

fn scale_rgba_alpha(mut color: Rgba, alpha: f32) -> Rgba {
    color.a *= alpha;
    color
}

fn text_style(size: f32, line_height: f32, color: Rgba, face: &super::Face) -> TextStyleRefinement {
    TextStyleRefinement {
        font_family: Some(
            face.family
                .clone()
                .unwrap_or_else(|| crate::theme::sans().into()),
        ),
        font_style: face.italic.then_some(FontStyle::Italic),
        font_fallbacks: Some(crate::ui::fonts::fallbacks(
            crate::typography::fonts::Category::Sans,
        )),
        font_size: Some(px(size).into()),
        line_height: Some(px(line_height).into()),
        color: Some(color.into()),
        ..Default::default()
    }
}

pub(super) fn rich(
    inlines: &[Inline],
    preserve: bool,
    weight: FontWeight,
    size: f32,
    line_height: f32,
    cx: &mut Context<'_>,
    path: &str,
) -> AnyElement {
    // A display equation can be surrounded by prose without blank lines.
    // Keep the neighboring text in normal, selectable Markdown paragraphs.
    let display = |i: &Inline| matches!(i, Inline::Math { display: true, .. });
    if inlines.len() > 1 && inlines.iter().any(display) {
        let mut column = div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(px(visuals::spacing().inline));
        let chunks = inlines.chunk_by(|a, b| !display(a) && !display(b));
        for (index, mut chunk) in chunks.enumerate() {
            if matches!(chunk.first(), Some(Inline::SoftBreak | Inline::HardBreak)) {
                chunk = &chunk[1..];
            }
            if matches!(chunk.last(), Some(Inline::SoftBreak | Inline::HardBreak)) {
                chunk = &chunk[..chunk.len() - 1];
            }
            if !chunk.is_empty() {
                column = column.child(rich(
                    chunk,
                    preserve,
                    weight,
                    size,
                    line_height,
                    cx,
                    &format!("{path}:math:{index}"),
                ));
            }
        }
        return column.into_any_element();
    }
    let a = super::super::theme::AgentTheme::new(&cx.t);
    let palette = inline_palette(&cx.t, cx.ink_override);
    let base_ink = palette.text;
    let link_ink = palette.link;
    let prepared = super::cache::cached_prepared_inline(
        inlines,
        preserve,
        palette,
        weight,
        &cx.face,
        cx.streaming_ephemeral,
    );
    if prepared.text.is_empty() {
        return div().h(px(line_height)).into_any_element();
    }
    let mut line_height = line_height;
    let replacements = super::math::resolve(&prepared, size, &mut line_height, base_ink, cx, path);
    let fade_segments = match cx.reveal.as_deref_mut() {
        Some(reveal) => reveal.sync_block(path, prepared.text.as_ref(), cx.reveal_now_ms, true),
        None => Vec::new(),
    };
    let animating_fade = !fade_segments.is_empty();
    let runs = if animating_fade {
        std::sync::Arc::new(apply_alpha_segments_to_runs(&prepared.runs, &fade_segments))
    } else {
        prepared.runs.clone()
    };
    cx.order += 1;
    let join_before = cx.next_join_override.take().unwrap_or(cx.join_before);
    let open_file = cx.on_open_file.clone();
    let open_url = cx.on_open_url.clone();
    let has_links = !prepared.links.is_empty();
    let chip_hover_bg = theme::alpha(cx.t.accent, if cx.t.dark { 0.16 } else { 0.10 });
    let chip_hover_underline = theme::alpha(link_ink, 0.72);
    let transparent = Rgba::default();
    let chips: Vec<crate::ui::rich_text::RichTextChip> = prepared
        .chips
        .iter()
        .enumerate()
        .map(|(idx, meta)| {
            let tip = super::chips::format_chip_tooltip(&meta.tooltip, meta.is_web);
            let anchor = div()
                .id(SharedString::from(format!("{}:{path}:ctip:{idx}", cx.key)))
                .size_full()
                .tooltip(crate::ui::components::tooltip(tip))
                .into_any_element();
            // One decoration only: the link ink of its text. No resting fill
            // or icon; the pointer still brings a wash and an underline.
            crate::ui::rich_text::RichTextChip {
                range: meta.range.clone(),
                bg: transparent,
                hover_bg: chip_hover_bg,
                border: transparent,
                hover_border: transparent,
                hover_underline: chip_hover_underline,
                icon_slot_width: 0.,
                icon: None,
                tooltip_anchor: Some(anchor),
            }
        })
        .collect();
    let pills: Vec<crate::ui::rich_text::RichTextPill> = prepared
        .code_pills
        .iter()
        .map(|range| {
            let pill_alpha = alpha_for_range(range, &fade_segments);
            crate::ui::rich_text::RichTextPill {
                range: range.clone(),
                bg: scale_rgba_alpha(a.inline_code_surface, pill_alpha),
                radius: 5.,
            }
        })
        .collect();
    let face_key = cx.face.family.as_deref().unwrap_or_default().to_owned()
        + if cx.face.italic { "/i" } else { "" };
    let mut rich = RichText::with_shared_runs(
        SharedString::from(format!("{}:{path}{face_key}", cx.key)),
        prepared.text.clone(),
        runs,
        prepared.fingerprint,
        TextStyleRefinement {
            text_align: cx.align,
            ..text_style(size, line_height, a.text, &cx.face)
        },
    )
    .cache_width(cx.width)
    .skip_layout_cache(cx.streaming_ephemeral || animating_fade)
    .document_order(cx.order)
    .join_before(join_before)
    .links(prepared.links.clone())
    .chips(chips)
    .pills(pills)
    .inline_replacements(replacements)
    .selection_color(cx.t.selection.into());
    if has_links {
        rich = rich.on_link_click(Rc::new(move |target, window, app| {
            if let Some(file_path) = target.strip_prefix(FILE_TARGET_PREFIX) {
                if let Some(open) = &open_file {
                    open(file_path.to_owned(), window, app);
                }
            } else if target.starts_with("http://") || target.starts_with("https://") {
                if let Some(open) = &open_url {
                    open(target.to_owned(), window, app);
                } else {
                    app.open_url(target);
                }
            } else {
                app.open_url(target);
            }
        }));
    }
    if let Some(selection) = cx.selection.clone() {
        rich = rich.with_host(selection, cx.row_index);
    }
    if inlines.len() == 1 && display(&inlines[0]) {
        return div()
            .debug_selector(|| "agent-math-display".into())
            .w_full()
            .min_w_0()
            .flex()
            .justify_center()
            .child(div().min_w_0().child(rich))
            .into_any_element();
    }
    if !prepared.math.is_empty() {
        return div()
            .debug_selector(|| "agent-math-inline".into())
            .min_w_0()
            .child(rich)
            .into_any_element();
    }
    rich.into_any_element()
}

fn render_block(
    block: &Block,
    cx: &mut Context<'_>,
    path: &str,
    is_trailing_root: bool,
) -> AnyElement {
    use po_ui_templates::surface::Slot;
    let slot = match block {
        Block::Heading(..) => Slot::Heading,
        Block::Paragraph { .. } => Slot::Paragraph,
        Block::Quote(..) => Slot::Quote,
        Block::Table { .. } => Slot::Table,
        Block::Code { .. } => Slot::CodeBlock,
        _ => return native_block(block, cx, path, is_trailing_root),
    };
    let Some(style) = cx
        .template
        .and_then(|n| n.find(slot))
        .map(|n| &n.paint)
        .filter(|p| **p != Default::default())
    else {
        return native_block(block, cx, path, is_trailing_root);
    };
    let outer = cx.width;
    let ink = cx.ink_override;
    let face = cx.face.clone();
    cx.width = (outer - f32::from(style.horizontal_inset())).max(1.);
    cx.ink_override = style.ink().map(gpui::rgba).or(ink);
    if style.family().is_some() || style.italic() {
        cx.face = super::Face {
            family: style
                .family()
                .map(|f| SharedString::from(f.to_owned()))
                .or(face.family.clone()),
            italic: style.italic() || face.italic,
        };
    }
    let body = native_block(block, cx, path, is_trailing_root);
    cx.width = outer;
    cx.ink_override = ink;
    cx.face = face;
    style
        .apply(div().w_full().min_w_0(), false)
        .when(slot == Slot::CodeBlock, |d| d.overflow_hidden())
        .child(body)
        .into_any_element()
}

fn native_block(
    block: &Block,
    cx: &mut Context<'_>,
    path: &str,
    is_trailing_root: bool,
) -> AnyElement {
    let t = cx.t;
    let a = super::super::theme::AgentTheme::new(&t);
    let size = theme::conversation_size();
    let line = size * BODY_LINE_RATIO;
    use po_ui_templates::surface::Slot;
    let type_style = |slot, default: f32, ratio: f32, weight: FontWeight| {
        let style = cx.template.and_then(|t| t.find(slot)).map(|n| &n.paint);
        let size = style
            .and_then(|s| s.font_px())
            .map(f32::from)
            .unwrap_or(default);
        let line = style
            .and_then(|s| s.line_px())
            .map(f32::from)
            .unwrap_or(size * ratio)
            .max(size);
        let weight = style
            .and_then(|s| s.weight())
            .map(|w| FontWeight(f32::from(w)))
            .unwrap_or(weight);
        (size, line, weight)
    };
    match block {
        Block::Paragraph { inlines, tight } => {
            let (size, line, weight) = type_style(
                Slot::Paragraph,
                size,
                BODY_LINE_RATIO,
                theme::reply_weight(),
            );
            if let Some(image) = try_render_inline_image(inlines, cx, path) {
                image
            } else if let Some(mixed) =
                try_render_paragraph_with_images(inlines, *tight, size, line, cx, path)
            {
                mixed
            } else if let Some(chips) = try_render_chip_row(inlines, size, cx, path) {
                chips
            } else {
                rich(inlines, !tight, weight, size, line, cx, path)
            }
        }
        Block::Heading(level, inlines) => {
            let heading = em(HEADING_EM[(*level).clamp(1, 6) - 1]);
            let (heading, line, weight) =
                type_style(Slot::Heading, heading, 1.45, FontWeight::SEMIBOLD);
            rich(inlines, false, weight, heading, line, cx, path)
        }
        Block::Rule => div()
            .w_full()
            .h(px(1.))
            .bg(a.border_subtle)
            .into_any_element(),
        Block::Quote(children) => {
            let outer = cx.width;
            let prev_ink = cx.ink_override;
            cx.width = (outer - 14.).max(1.);
            cx.ink_override = cx
                .template
                .and_then(|n| n.find(po_ui_templates::surface::Slot::Quote))
                .and_then(|n| n.paint.ink())
                .map(gpui::rgba)
                .or(Some(a.text_muted));
            let content = flow(children, cx, path, false);
            cx.width = outer;
            cx.ink_override = prev_ink;
            div()
                .pl(px(visuals::spacing().section))
                .border_l_2()
                .border_color(a.border_subtle)
                .child(content)
                .into_any_element()
        }
        Block::List {
            start,
            items,
            depth,
        } => render_list(*start, items, *depth, size, line, cx, path),
        Block::Code { language, text }
            if language == "math" && !(is_trailing_root && cx.streaming_open_fence) =>
        {
            let formula = Inline::Math {
                raw: text.clone(),
                display: true,
            };
            rich(&[formula], true, FontWeight::NORMAL, size, line, cx, path)
        }
        // `agentMarkdownBlockRegistry`: `mermaid` fences are diagrams once closed.
        // While streaming an unclosed mermaid fence, render as a code block so we
        // do not invoke the render service on incomplete syntax.
        Block::Code { language, text }
            if language == "mermaid" && !(is_trailing_root && cx.streaming_open_fence) =>
        {
            mermaid(text, cx, path)
        }
        Block::Code { language, text }
            if (is_visual_html_fence(language, text) || is_visual_svg_fence(language, text))
                && !(is_trailing_root && cx.streaming_open_fence) =>
        {
            render_inline_artifact_card(language, text, cx, path)
        }
        Block::Code { language, text } => code_block(language, text, cx, path),
        Block::Table { head, rows, align } => table(head, rows, align, cx, path),
        // `section[data-footnotes]`: a rule, then the footnotes in order.
        Block::Footnotes(notes) => {
            let list = Block::List {
                start: Some(1),
                items: notes
                    .iter()
                    .map(|blocks| Item {
                        task: None,
                        blocks: blocks.clone(),
                    })
                    .collect(),
                depth: 1,
            };
            div()
                .debug_selector(|| "agent-markdown-footnotes".into())
                .w_full()
                .min_w_0()
                .pt(px(visuals::spacing().normal))
                .border_t_1()
                .border_color(a.border_subtle)
                .child(render_block(&list, cx, path, false))
                .into_any_element()
        }
        Block::FootnoteDefinition(..) => div().into_any_element(),
    }
}

fn render_list(
    start: Option<u64>,
    items: &[Item],
    depth: usize,
    size: f32,
    line: f32,
    cx: &mut Context<'_>,
    path: &str,
) -> AnyElement {
    let t = cx.t;
    let a = super::super::theme::AgentTheme::new(&t);
    let task_list = items.iter().any(|i| i.task.is_some());
    let indent = if task_list {
        em(0.25)
    } else {
        em(LIST_INDENT_EM)
    };
    let mut list = div().flex().flex_col().pl(px(indent)).w_full().min_w_0();
    for (index, item) in items.iter().enumerate() {
        let gap = if index == 0 {
            0.
        } else {
            em(ITEM_MARGIN)
                .max(items[index - 1].blocks.last().map_or(0., edge_bottom))
                .max(em(ITEM_MARGIN).max(item.blocks.first().map_or(0., edge_top)))
        };
        let item_path = format!("{path}.{index}");
        let top = item.blocks.first().map_or(0., inner_top);
        let element = if let Some(checked) = item.task {
            let outer = cx.width;
            cx.width = outer - indent - 21.;
            let content = flow(&item.blocks, cx, &item_path, false);
            cx.width = outer;
            // `.task-list-item`: a 14px disabled checkbox, 7px gap.
            div()
                .flex()
                .items_start()
                .gap(px(visuals::spacing().control))
                .child(checkbox(checked, &t).mt(px(em(0.28) + top)))
                .child(div().flex_1().min_w_0().child(content))
        } else {
            // Chromium draws disc/circle/square markers as shapes ≈ 0.32em wide,
            // centred 0.3em above the baseline and 0.75em before the content;
            // ordered markers are the text "N. " ending at the content edge.
            let baseline = (line - 1.3 * size) / 2. + 1.005 * size;
            let marker: AnyElement = match start {
                Some(first) => {
                    let m = div()
                        .absolute()
                        .top(px(top))
                        .left(px(-indent))
                        .w(px(indent))
                        .flex()
                        .justify_end()
                        .child(rich(
                            &[Inline::Text(format!("{}. ", first + index as u64))],
                            true,
                            theme::reply_weight(),
                            size,
                            line,
                            cx,
                            &format!("{item_path}.marker"),
                        ))
                        .into_any_element();
                    cx.next_join_override = Some("");
                    m
                }
                None => {
                    let diameter = 0.32 * size;
                    let shape = div()
                        .absolute()
                        .top(px(top + baseline - 0.3 * size - diameter / 2.))
                        .left(px(-0.85 * size - diameter / 2.))
                        .size(px(diameter));
                    match depth {
                        1 => shape.rounded_full().bg(a.text_subtle),
                        2 => shape.rounded_full().border_1().border_color(a.text_subtle),
                        _ => shape.bg(a.text_subtle),
                    }
                    .into_any_element()
                }
            };
            let outer = cx.width;
            cx.width = outer - indent;
            let content = flow(&item.blocks, cx, &item_path, false);
            cx.width = outer;
            cx.next_join_override = None;
            div().relative().child(marker).child(content)
        };
        list = list.child(div().w_full().min_w_0().mt(px(gap)).child(element));
    }
    list.into_any_element()
}

fn checkbox(checked: bool, t: &Theme) -> Div {
    div()
        .size(px(14.))
        .flex_shrink_0()
        .rounded(px(visuals::corners().small))
        .border_1()
        .border_color(t.border_strong)
        .when(checked, |d| d.bg(t.accent).border_color(t.accent))
        .opacity(0.7)
}
