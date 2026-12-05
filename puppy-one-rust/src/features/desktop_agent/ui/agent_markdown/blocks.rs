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
use crate::{theme, theme::Theme, ui::rich_text::RichText};
use gpui::{prelude::*, *};
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

pub(super) const ITEM_MARGIN: f32 = 0.22;

/// Two-tier chat typography: headings stay at body size (1.0em) and separate
/// sections via semibold weight + generous top spacing, avoiding noisy
/// multi-size jumps inside a conversation.
const HEADING_EM: [f32; 6] = [1., 1., 1., 1., 1., 1.];

pub(super) fn em(value: f32) -> f32 {
    value * theme::ty().left.content
}

/// `(top, bottom)` margins of a block before collapsing:
/// calm rhythmic cadence — paragraphs 10px, headings 20px top / 4px bottom,
/// structured blocks (code / table / quote) 12px.
fn margins(block: &Block) -> (f32, f32) {
    match block {
        Block::Paragraph { tight: true, .. } => (0., 0.),
        Block::Paragraph { .. } => (10., 10.),
        Block::Heading(..) => (20., 4.),
        Block::List { depth, .. } if *depth > 1 => (3., 3.),
        Block::List { .. } => (8., 8.),
        Block::Quote(_) => (12., 12.),
        Block::Code { .. } | Block::Table { .. } => (12., 12.),
        Block::Rule => (16., 16.),
        // `[data-footnotes] { margin-top: 16px }`.
        Block::Footnotes(_) => (16., 0.),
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

/// Children with collapsed CSS gaps between them.
pub(super) fn flow(children: &[Block], cx: &mut Context<'_>, path: &str, is_root: bool) -> Div {
    let mut column = div().flex().flex_col().w_full().min_w_0();
    let last_index = children.len().saturating_sub(1);
    for (index, block) in children.iter().enumerate() {
        let gap = if index == 0 {
            0.
        } else if matches!(children[index - 1], Block::Heading(..))
            && matches!(block, Block::Paragraph { .. } | Block::List { .. })
        {
            // Keep a heading visually coupled to the content directly under it.
            edge_bottom(&children[index - 1])
        } else {
            edge_bottom(&children[index - 1]).max(edge_top(block))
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

fn text_style(size: f32, line_height: f32, color: Rgba) -> TextStyleRefinement {
    TextStyleRefinement {
        font_family: Some(crate::theme::sans().into()),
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
    let a = super::super::agent_theme::AgentTheme::new(&cx.t);
    // An answer is the conversation's main text: the primary ink a step
    // softer, as T3 Code's chat does (`text-foreground/90`, #2f2f31 on
    // white; our lighter ink needs 94% to land there); headings and strong
    // runs take the full ink, so they stand out by colour as well as weight.
    let base_ink = cx.ink_override.unwrap_or(theme::alpha(a.text, 0.94));
    let strong_ink = cx.ink_override.unwrap_or(a.text);
    let link_ink = if cx.t.dark {
        cx.t.accent
    } else {
        cx.t.accent_text
    };
    let palette = Palette {
        text: base_ink,
        strong: strong_ink,
        link: link_ink,
    };
    let prepared = super::cache::cached_prepared_inline(inlines, preserve, palette, weight);
    if prepared.text.is_empty() {
        return div().h(px(line_height)).into_any_element();
    }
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
            let icon = crate::ui::components::Icon::new(meta.icon_name)
                .with_size(px(12.5))
                .stroke(1.8)
                .color(link_ink)
                .into_any_element();
            let tip = super::chips::format_chip_tooltip(&meta.tooltip, meta.is_web);
            let anchor = div()
                .id(SharedString::from(format!("{}:{path}:ctip:{idx}", cx.key)))
                .size_full()
                .tooltip(crate::ui::components::tooltip(tip))
                .into_any_element();
            crate::ui::rich_text::RichTextChip {
                range: meta.range.clone(),
                bg: a.code_surface,
                hover_bg: chip_hover_bg,
                border: transparent,
                hover_border: transparent,
                hover_underline: chip_hover_underline,
                icon_slot_width: size * 1.55,
                icon: Some(icon),
                tooltip_anchor: Some(anchor),
            }
        })
        .collect();
    let pills: Vec<crate::ui::rich_text::RichTextPill> = prepared
        .code_pills
        .iter()
        .map(|range| crate::ui::rich_text::RichTextPill {
            range: range.clone(),
            bg: a.inline_code_surface,
            radius: 5.,
        })
        .collect();
    let mut rich = RichText::with_shared_runs(
        SharedString::from(format!("{}:{path}", cx.key)),
        prepared.text.clone(),
        prepared.runs.clone(),
        prepared.fingerprint,
        TextStyleRefinement {
            text_align: cx.align,
            ..text_style(size, line_height, a.text)
        },
    )
    .cache_width(cx.width)
    .document_order(cx.order)
    .join_before(join_before)
    .links(prepared.links.clone())
    .chips(chips)
    .pills(pills)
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
    rich.into_any_element()
}

fn render_block(
    block: &Block,
    cx: &mut Context<'_>,
    path: &str,
    is_trailing_root: bool,
) -> AnyElement {
    let t = cx.t;
    let a = super::super::agent_theme::AgentTheme::new(&t);
    let size = theme::ty().left.content;
    let line = size * 1.7;
    match block {
        Block::Paragraph { inlines, tight } => {
            if let Some(image) = try_render_inline_image(inlines, cx, path) {
                image
            } else if let Some(mixed) =
                try_render_paragraph_with_images(inlines, *tight, size, line, cx, path)
            {
                mixed
            } else if let Some(chips) = try_render_chip_row(inlines, size, cx, path) {
                chips
            } else {
                rich(inlines, !tight, FontWeight::NORMAL, size, line, cx, path)
            }
        }
        Block::Heading(level, inlines) => {
            let heading = em(HEADING_EM[(*level).clamp(1, 6) - 1]);
            rich(
                inlines,
                false,
                FontWeight::SEMIBOLD,
                heading,
                heading * 1.45,
                cx,
                path,
            )
        }
        Block::Rule => div()
            .w_full()
            .h(px(1.))
            .bg(a.border_subtle)
            .into_any_element(),
        Block::Quote(children) => {
            let outer = cx.width;
            let prev_ink = cx.ink_override;
            cx.width = outer - 14.;
            cx.ink_override = Some(a.text_muted);
            let content = flow(children, cx, path, false);
            cx.width = outer;
            cx.ink_override = prev_ink;
            div()
                .pl(px(12.))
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
                .pt(px(8.))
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
    let a = super::super::agent_theme::AgentTheme::new(&t);
    let task_list = items.iter().any(|i| i.task.is_some());
    let indent = if task_list { em(0.25) } else { em(1.55) };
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
                .gap(px(7.))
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
                            FontWeight::NORMAL,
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
                        .left(px(-0.75 * size - diameter / 2.))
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
        .rounded(px(3.))
        .border_1()
        .border_color(t.border_strong)
        .when(checked, |d| d.bg(t.accent).border_color(t.accent))
        .opacity(0.7)
}
