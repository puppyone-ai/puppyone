//! `pulldown-cmark` GFM parser producing [`super::ast::Block`] trees.
use super::ast::{Align, Block, Inline, Item, plain};
use super::autolink::autolink;
use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};

mod math;

pub fn parse(text: &str) -> Vec<Block> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH;
    let parser = Parser::new_ext(text, options);
    let mut blocks = if text.contains(r"\(") || text.contains(r"\[") {
        let events = math::with_brackets(text, parser);
        blocks(&mut events.into_iter().peekable(), None, 0)
    } else {
        blocks(&mut parser.map(math::delimited).peekable(), None, 0)
    };
    // Footnote definitions leave the flow; the referenced ones follow it,
    // numbered by their first reference (`remark-gfm`).
    let mut definitions = vec![];
    blocks.retain(|block| match block {
        Block::FootnoteDefinition(label, content) => {
            definitions.push((label.clone(), content.clone()));
            false
        }
        _ => true,
    });
    let mut order: Vec<String> = vec![];
    for block in &mut blocks {
        finish_block(block, &mut order);
    }
    let mut notes = vec![];
    for label in &order {
        if let Some((_, content)) = definitions.iter_mut().find(|(l, _)| l == label) {
            let mut content = std::mem::take(content);
            for block in &mut content {
                finish_block(block, &mut order.clone());
            }
            notes.push(content);
        }
    }
    if !notes.is_empty() {
        blocks.push(Block::Footnotes(notes));
    }
    blocks
}

/// Number `block`'s footnote references by first use and link its bare URLs.
fn finish_block(block: &mut Block, order: &mut Vec<String>) {
    match block {
        Block::Paragraph { inlines, .. } | Block::Heading(_, inlines) => {
            *inlines = finish_inlines(std::mem::take(inlines), order, true)
        }
        Block::List { items, .. } => items
            .iter_mut()
            .flat_map(|i| i.blocks.iter_mut())
            .for_each(|b| finish_block(b, order)),
        Block::Quote(children) | Block::FootnoteDefinition(_, children) => {
            children.iter_mut().for_each(|b| finish_block(b, order))
        }
        Block::Table { head, rows, .. } => {
            for cell in head.iter_mut().chain(rows.iter_mut().flatten()) {
                *cell = finish_inlines(std::mem::take(cell), order, true);
            }
        }
        Block::Footnotes(notes) => notes
            .iter_mut()
            .flatten()
            .for_each(|b| finish_block(b, order)),
        Block::Code { .. } | Block::Rule => {}
    }
}

fn finish_inlines(inlines: Vec<Inline>, order: &mut Vec<String>, link: bool) -> Vec<Inline> {
    let mut out = vec![];
    for inline in inlines {
        match inline {
            Inline::Text(text) if link => out.extend(autolink(&text)),
            Inline::FootnoteRef(label) => {
                let number = match order.iter().position(|l| *l == label) {
                    Some(index) => index + 1,
                    None => {
                        order.push(label);
                        order.len()
                    }
                };
                out.push(Inline::FootnoteRef(number.to_string()));
            }
            Inline::Strong(c) => out.push(Inline::Strong(finish_inlines(c, order, link))),
            Inline::Emphasis(c) => out.push(Inline::Emphasis(finish_inlines(c, order, link))),
            Inline::Strike(c) => out.push(Inline::Strike(finish_inlines(c, order, link))),
            // A link's own text is never linked again.
            Inline::Link(href, c) => out.push(Inline::Link(href, finish_inlines(c, order, false))),
            other => out.push(other),
        }
    }
    out
}

fn blocks<'a>(
    events: &mut std::iter::Peekable<impl Iterator<Item = Event<'a>>>,
    until: Option<TagEnd>,
    depth: usize,
) -> Vec<Block> {
    let mut out = vec![];
    let mut loose: Vec<Inline> = vec![];
    let flush = |out: &mut Vec<Block>, loose: &mut Vec<Inline>| {
        if !loose.is_empty() {
            out.push(Block::Paragraph {
                inlines: std::mem::take(loose),
                tight: true,
            });
        }
    };
    while let Some(event) = events.next() {
        match event {
            Event::End(end) if Some(end) == until => break,
            Event::Start(Tag::Paragraph) => {
                flush(&mut out, &mut loose);
                out.push(Block::Paragraph {
                    inlines: inlines(events, TagEnd::Paragraph),
                    tight: false,
                });
            }
            Event::Start(Tag::Heading { level, .. }) => {
                flush(&mut out, &mut loose);
                out.push(Block::Heading(
                    level as usize,
                    inlines(events, TagEnd::Heading(level)),
                ));
            }
            Event::Start(Tag::List(start)) => {
                flush(&mut out, &mut loose);
                let mut items = vec![];
                while let Some(event) = events.next() {
                    match event {
                        Event::Start(Tag::Item) => {
                            let mut task = None;
                            if let Some(Event::TaskListMarker(checked)) = events.peek() {
                                task = Some(*checked);
                                events.next();
                            }
                            items.push(Item {
                                task,
                                blocks: blocks(events, Some(TagEnd::Item), depth + 1),
                            });
                        }
                        Event::End(TagEnd::List(_)) => break,
                        _ => {}
                    }
                }
                out.push(Block::List {
                    start,
                    items,
                    depth: depth + 1,
                });
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush(&mut out, &mut loose);
                out.push(Block::Quote(blocks(
                    events,
                    Some(TagEnd::BlockQuote(None)),
                    depth,
                )));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush(&mut out, &mut loose);
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_lowercase()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                let mut text = String::new();
                for event in events.by_ref() {
                    match event {
                        Event::Text(t) => text.push_str(&t),
                        Event::End(TagEnd::CodeBlock) => break,
                        _ => {}
                    }
                }
                out.push(Block::Code {
                    language,
                    text: text.trim_end_matches('\n').to_owned(),
                });
            }
            Event::Start(Tag::Table(alignments)) => {
                flush(&mut out, &mut loose);
                let align = alignments
                    .iter()
                    .map(|a| match a {
                        pulldown_cmark::Alignment::None => Align::None,
                        pulldown_cmark::Alignment::Left => Align::Left,
                        pulldown_cmark::Alignment::Center => Align::Center,
                        pulldown_cmark::Alignment::Right => Align::Right,
                    })
                    .collect();
                let (mut head, mut rows, mut row) = (vec![], vec![], vec![]);
                let mut in_head = false;
                while let Some(event) = events.next() {
                    match event {
                        Event::Start(Tag::TableHead) => in_head = true,
                        Event::End(TagEnd::TableHead) => {
                            in_head = false;
                            head = std::mem::take(&mut row);
                        }
                        Event::Start(Tag::TableCell) => {
                            row.push(inlines(events, TagEnd::TableCell))
                        }
                        Event::End(TagEnd::TableRow) if !in_head => {
                            rows.push(std::mem::take(&mut row))
                        }
                        Event::End(TagEnd::Table) => break,
                        _ => {}
                    }
                }
                out.push(Block::Table { head, rows, align });
            }
            Event::Rule => {
                flush(&mut out, &mut loose);
                out.push(Block::Rule);
            }
            Event::Start(Tag::FootnoteDefinition(label)) => {
                flush(&mut out, &mut loose);
                out.push(Block::FootnoteDefinition(
                    label.to_string(),
                    blocks(events, Some(TagEnd::FootnoteDefinition), depth),
                ));
            }
            Event::FootnoteReference(label) => loose.push(Inline::FootnoteRef(label.to_string())),
            // Raw HTML is shown as text (react-markdown does not render it).
            Event::Html(html) | Event::InlineHtml(html) => {
                loose.push(Inline::Text(html.to_string()))
            }
            Event::Text(t) => loose.push(Inline::Text(t.to_string())),
            Event::Code(c) => loose.push(Inline::Code(c.to_string())),
            Event::InlineMath(t) => push_math(&mut loose, t, false, events.peek()),
            Event::DisplayMath(t) => push_math(&mut loose, t, true, events.peek()),
            Event::SoftBreak => loose.push(Inline::SoftBreak),
            Event::HardBreak => loose.push(Inline::HardBreak),
            Event::Start(
                tag @ (Tag::Strong
                | Tag::Emphasis
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. }),
            ) => {
                loose.push(inline_container(events, tag));
            }
            _ => {}
        }
    }
    flush(&mut out, &mut loose);
    out
}

/// The CommonMark math extension handles escapes, braces and code spans.
/// Its single-dollar rules also pair the two prices in `$5-$10`, or the
/// last two dollars in a streaming `$$x$`. Neither is a complete formula.
fn push_math(out: &mut Vec<Inline>, raw: CowStr<'_>, display: bool, next: Option<&Event<'_>>) {
    let raw = raw.into_string();
    let single_dollar = !display && raw.starts_with('$');
    let tex = super::ast::math_body(&raw, display);
    let price = tex.starts_with(|c: char| c.is_ascii_digit())
        && matches!(next, Some(Event::Text(t)) if t.starts_with(|c: char| c.is_ascii_digit()));
    let partial = matches!(out.last(), Some(Inline::Text(t)) if t.ends_with('$'));
    if tex.trim().is_empty() || (single_dollar && (price || partial || tex.contains('\n'))) {
        out.push(Inline::Text(raw));
    } else {
        out.push(Inline::Math { raw, display });
    }
}

fn inline_container<'a>(
    events: &mut std::iter::Peekable<impl Iterator<Item = Event<'a>>>,
    tag: Tag<'a>,
) -> Inline {
    match tag {
        Tag::Strong => Inline::Strong(inlines(events, TagEnd::Strong)),
        Tag::Emphasis => Inline::Emphasis(inlines(events, TagEnd::Emphasis)),
        Tag::Strikethrough => Inline::Strike(inlines(events, TagEnd::Strikethrough)),
        Tag::Link { dest_url, .. } => {
            Inline::Link(dest_url.to_string(), inlines(events, TagEnd::Link))
        }
        Tag::Image { dest_url, .. } => {
            let alt = inlines(events, TagEnd::Image);
            Inline::Image {
                src: dest_url.to_string(),
                alt: plain(&alt),
            }
        }
        _ => Inline::Text(String::new()),
    }
}

fn inlines<'a>(
    events: &mut std::iter::Peekable<impl Iterator<Item = Event<'a>>>,
    end: TagEnd,
) -> Vec<Inline> {
    let mut out = vec![];
    while let Some(event) = events.next() {
        match event {
            Event::End(e) if e == end => break,
            Event::Text(t) => out.push(Inline::Text(t.to_string())),
            Event::Code(c) => out.push(Inline::Code(c.to_string())),
            Event::InlineMath(t) => push_math(&mut out, t, false, events.peek()),
            Event::DisplayMath(t) => push_math(&mut out, t, true, events.peek()),
            Event::Html(h) | Event::InlineHtml(h) => out.push(Inline::Text(h.to_string())),
            Event::SoftBreak => out.push(Inline::SoftBreak),
            Event::HardBreak => out.push(Inline::HardBreak),
            Event::FootnoteReference(label) => out.push(Inline::FootnoteRef(label.to_string())),
            Event::Start(tag) => out.push(inline_container(events, tag)),
            _ => {}
        }
    }
    out
}
