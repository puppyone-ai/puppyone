//! CSS margin collapsing (`transcript.css`) and block-level GPUI rendering.
use super::{Context, ast::*, code::code_block, inline::*, mermaid::mermaid, table::table};
use crate::{theme, theme::Theme, ui::rich_text::RichText};
use gpui::{prelude::*, *};

pub(super) const ITEM_MARGIN: f32 = 0.18;

/// h1–h6 in answer ems, in T3 Code's chat proportions (20, 18 and 16px
/// over its 14px body), then the body size.
const HEADING_EM: [f32; 6] = [20. / 14., 18. / 14., 16. / 14., 1., 1., 1.];

pub(super) fn em(value: f32) -> f32 {
    value * theme::ty().left.content
}

/// `(top, bottom)` margins of a block before collapsing (`transcript.css`).
/// Paragraphs sit half a line apart and a heading stands clear of what came
/// before it, so an answer reads as separate blocks rather than one wall.
fn margins(block: &Block) -> (f32, f32) {
    match block {
        Block::Paragraph { tight: true, .. } => (0., 0.),
        Block::Paragraph { .. } => (em(0.75), em(0.75)),
        Block::Heading(..) => (em(20. / 14.), em(8. / 14.)),
        Block::List { depth, .. } if *depth > 1 => (em(0.24), em(0.24)),
        Block::List { .. } => (em(0.5), em(0.5)),
        Block::Quote(_) => (em(0.8), em(0.8)),
        Block::Code { .. } | Block::Table { .. } => (10., 10.),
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
    let palette = Palette {
        text: theme::alpha(a.text, 0.94),
        strong: a.text,
    };
    let mut out = (String::new(), vec![], vec![]);
    flatten(
        inlines,
        preserve,
        palette,
        &mut out,
        (weight, false, false, None),
    );
    if out.0.is_empty() {
        return div().h(px(line_height)).into_any_element();
    }
    cx.order += 1;
    let join_before = cx.next_join_override.take().unwrap_or(cx.join_before);
    let mut rich = RichText::new(
        SharedString::from(format!("{}:{path}", cx.key)),
        out.0.into(),
        out.1,
        TextStyleRefinement {
            text_align: cx.align,
            ..text_style(size, line_height, a.text)
        },
    )
    .document_order(cx.order)
    .join_before(join_before)
    .links(out.2)
    .selection_color(cx.t.selection.into());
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
    let line = size * 1.6;
    match block {
        Block::Paragraph { inlines, tight } => {
            rich(inlines, !tight, FontWeight::NORMAL, size, line, cx, path)
        }
        Block::Heading(level, inlines) => {
            let heading = em(HEADING_EM[(*level).clamp(1, 6) - 1]);
            rich(
                inlines,
                false,
                FontWeight::SEMIBOLD,
                heading,
                heading * 1.3,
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
            cx.width = outer - 14.;
            let content = flow(children, cx, path, false);
            cx.width = outer;
            div()
                .pl(px(12.))
                .border_l_2()
                .border_color(t.border_strong)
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
                        1 => shape.rounded_full().bg(a.text_muted),
                        2 => shape.rounded_full().border_1().border_color(a.text_muted),
                        _ => shape.bg(a.text_muted),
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
