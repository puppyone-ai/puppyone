//! File-only projection. Ranges cover the source *and* its visible body in
//! UTF-16 code units, so TextKit can patch the original without serializing an AST.
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use std::ops::Range;

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    Heading,
    Strong,
    Emphasis,
    Strike,
    Link,
    Bullet,
    Number,
    Task,
    Quote,
    Literal,
    Code,
    Table,
    Locked,
    Rule,
    Unsafe,
}

#[derive(uniffi::Record, Debug)]
pub struct FileMark {
    pub kind: MarkKind,
    pub start: u32,
    pub end: u32,
    pub body_start: u32,
    pub body_end: u32,
    pub value: String,
}

struct Projection<'a> {
    text: &'a str,
    offsets: Vec<u32>,
    marks: Vec<FileMark>,
}

impl Projection<'_> {
    fn push(&mut self, kind: MarkKind, span: Range<usize>, body: Range<usize>, value: &str) {
        if body.start > body.end
            || body.start < span.start
            || body.end > span.end
            || self.text.get(body.clone()).is_none()
        {
            self.lock(MarkKind::Unsafe, span, "");
            return;
        }
        self.marks.push(FileMark {
            kind,
            start: self.offsets[span.start],
            end: self.offsets[span.end],
            body_start: self.offsets[body.start],
            body_end: self.offsets[body.end],
            value: value.into(),
        });
    }

    fn lock(&mut self, kind: MarkKind, span: Range<usize>, value: &str) {
        self.push(kind, span.clone(), span, value);
    }

    fn item(&mut self, range: Range<usize>) {
        use MarkKind::*;
        let raw = &self.text[range.clone()];
        let number = raw.bytes().take_while(u8::is_ascii_digit).count();
        let Some(rest) = raw.get(number + 1..) else {
            return;
        };
        let trimmed = rest.trim_start_matches([' ', '\t']);
        let task = number == 0
            && matches!(trimmed.get(..3), Some("[ ]" | "[x]" | "[X]"))
            && trimmed[3..].starts_with([' ', '\t']);
        let (kind, value, body) = if task {
            (
                Task,
                &trimmed[1..2],
                trimmed[3..].trim_start_matches([' ', '\t']),
            )
        } else if number > 0 {
            (Number, &raw[..number], trimmed)
        } else {
            (Bullet, "", trimmed)
        };
        let end = range.end - body.len();
        self.push(kind, range.start..end, end..end, value);
    }
}

#[uniffi::export]
pub fn file_markup(text: String) -> Vec<FileMark> {
    use MarkKind::*;
    let mut offsets = vec![0; text.len() + 1];
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        offsets[index] = units;
        units += ch.len_utf16() as u32;
    }
    offsets[text.len()] = units;
    let mut out = Projection {
        text: &text,
        offsets,
        marks: vec![],
    };
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_MATH
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;
    let parser = Parser::new_ext(&text, options);
    for (_, def) in parser.reference_definitions().iter() {
        out.lock(Locked, def.span.clone(), "");
    }
    let mut covered = 0;
    for (event, mut r) in parser.into_offset_iter() {
        if r.start < covered || r.is_empty() {
            continue;
        }
        if matches!(event, Event::Start(_) | Event::Rule) {
            r.end = r.start + text[r.clone()].trim_end_matches('\n').len();
        }
        let raw = &text[r.clone()];
        let start = r.start;
        let end = r.end;
        match event {
            Event::Start(Tag::Item) => out.item(r),
            Event::Start(Tag::Heading { level, .. }) => {
                let body = raw.trim_start_matches('#').trim_start_matches([' ', '\t']);
                if !raw.starts_with('#') || raw.contains('\n') {
                    out.lock(Locked, r, "");
                    covered = end;
                } else {
                    let left = end - body.len();
                    let right = if body.trim_end().trim_end_matches('#').ends_with(' ') {
                        left + body.trim_end().trim_end_matches('#').trim_end().len()
                    } else {
                        end
                    };
                    out.push(Heading, r, left..right, &(level as u8).to_string());
                }
            }
            Event::Start(Tag::Strong | Tag::Emphasis | Tag::Strikethrough) => {
                let (kind, width) = match event {
                    Event::Start(Tag::Strong) => (Strong, 2),
                    Event::Start(Tag::Emphasis) => (Emphasis, 1),
                    _ => (Strike, if raw.starts_with("~~") { 2 } else { 1 }),
                };
                out.push(kind, r, start + width..end - width, "");
            }
            Event::Start(Tag::Link {
                link_type: LinkType::Inline,
                dest_url,
                ..
            }) => {
                if let Some(i) = raw.find("](") {
                    out.push(Link, r, start + 1..start + i, &dest_url);
                } else {
                    out.lock(Locked, r, "");
                    covered = end;
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                let mut pos = start;
                for line in raw.split_inclusive('\n') {
                    if line.starts_with('>') {
                        let stop = pos + if line.starts_with("> ") { 2 } else { 1 };
                        out.push(Quote, pos..stop, stop..stop, "");
                    }
                    pos += line.len();
                }
            }
            Event::Start(Tag::Table(_)) => {
                out.lock(Table, r, "");
                covered = end;
            }
            Event::Start(Tag::CodeBlock(_)) => {
                out.lock(Code, r, "");
                covered = end;
            }
            Event::Start(
                Tag::HtmlBlock
                | Tag::MetadataBlock(_)
                | Tag::FootnoteDefinition(_)
                | Tag::Image { .. }
                | Tag::Link { .. },
            ) => {
                out.lock(Locked, r, "");
                covered = end;
            }
            Event::Html(_)
            | Event::InlineHtml(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::FootnoteReference(_) => out.lock(Locked, r, ""),
            Event::Code(code) => out.lock(Code, r, &code),
            Event::Rule => out.lock(Rule, r, "────────"),
            Event::Text(value) if value.as_ref() != raw => out.lock(Literal, r, &value),
            Event::Text(value)
                if start > 0
                    && text.as_bytes()[start - 1] == b'\\'
                    && value
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_punctuation) =>
            {
                out.lock(Literal, start - 1..start + 1, &value[..1]);
            }
            _ => {}
        }
    }
    if (text.starts_with("---\n") || text.starts_with("+++\n"))
        && !out
            .marks
            .iter()
            .any(|mark| mark.start == 0 && mark.kind == Locked)
        && text
            .lines()
            .nth(1)
            .is_some_and(|line| line.contains(':') || line.contains('='))
    {
        out.lock(Unsafe, 0..text.len(), "");
    }
    out.marks
        .sort_by_key(|m| (m.start, std::cmp::Reverse(m.end)));
    out.marks
}
