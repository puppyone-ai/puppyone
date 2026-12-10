//! Where a link target is being typed: after `[[` (a wiki link, or a `![[`
//! embed) or after `[label](` (a Markdown link destination), with the caret
//! on the same line and nothing between that ends the target.
use crate::file_bench::{
    engines::text::buffer::Buffer,
    viewers::markdown::core::{
        links::is_escaped,
        syntax::{Kind, Syntax, insert_boundaries::front_matter_end_line},
    },
};

/// Which link syntax the target belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    /// `[[target#fragment|alias]]`.
    Wiki,
    /// `[label](destination#fragment)`.
    Link,
}

impl Form {
    /// What closes the link.
    pub fn closing(self) -> &'static str {
        match self {
            Self::Wiki => "]]",
            Self::Link => ")",
        }
    }
}

/// A target being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub form: Form,
    /// Where the opening `[[` or `(` is.
    pub open: usize,
    /// Where the target starts, just after its opening: what identifies
    /// the span while the target is typed.
    pub start: usize,
    pub caret: usize,
    /// What has been typed of the target (`start..caret`).
    pub typed: String,
}

impl Trigger {
    /// Once a `#` is typed: the document part and the fragment typed so far.
    pub fn fragment(&self) -> Option<(&str, &str)> {
        self.typed.split_once('#')
    }

    /// Where the fragment starts (just after the `#`).
    pub fn fragment_start(&self) -> Option<usize> {
        self.typed.find('#').map(|i| self.start + i + 1)
    }
}

/// The target the caret is typing, if any (text only: [`in_code`] says
/// whether the parse makes it code).
pub fn detect(doc: &Buffer, caret: usize) -> Option<Trigger> {
    let caret = doc.clamp(caret);
    let line_start = doc.line_range(doc.line_index(caret)).start;
    let before = doc.slice_cow(line_start..caret);
    let (form, open, start) = match (wiki_open(&before), link_open(&before)) {
        (Some(w), Some(l)) if l > w => (Form::Link, l, l + 1),
        (Some(w), _) => (Form::Wiki, w, w + 2),
        (None, Some(l)) => (Form::Link, l, l + 1),
        (None, None) => return None,
    };
    Some(Trigger {
        form,
        open: line_start + open,
        start: line_start + start,
        caret,
        typed: before[start..].to_owned(),
    })
}

/// The last unescaped `[[` whose target runs to the end of `before`.
fn wiki_open(before: &str) -> Option<usize> {
    let open = before.rfind("[[")?;
    let typed = &before[open + 2..];
    (!typed.contains(['[', ']', '|']) && !is_escaped(before.as_bytes(), open)).then_some(open)
}

/// The `(` of a `[label](` whose destination runs to the end of `before`:
/// no space, bracket or angle bracket in it, and no URL scheme.
fn link_open(before: &str) -> Option<usize> {
    let close = before.rfind("](")?;
    let typed = &before[close + 2..];
    if typed.contains(|c: char| c.is_whitespace() || "()<>[]:".contains(c))
        || typed.starts_with("//")
    {
        return None;
    }
    let label = before[..close].rfind('[')?;
    if is_escaped(before.as_bytes(), label) || is_escaped(before.as_bytes(), close) {
        return None;
    }
    Some(close + 1)
}

/// Whether the target sits where nothing is a link: a code block or HTML
/// block, front matter, inline code, a comment, math, or an HTML run.
pub fn in_code(doc: &Buffer, syntax: &Syntax, trigger: &Trigger) -> bool {
    let at = trigger.open;
    let inside = |r: &std::ops::Range<usize>| r.start <= at && at < r.end;
    if syntax.code_blocks.iter().any(inside) || syntax.html_blocks.iter().any(inside) {
        return true;
    }
    if front_matter_end_line(doc).is_some_and(|line| at <= doc.line_range(line).end) {
        return true;
    }
    syntax.elements_in(at..trigger.caret).any(|e| {
        matches!(
            e.kind,
            Kind::InlineCode | Kind::Comment | Kind::FeatureInline(_) | Kind::HtmlRun
        ) && e.range.start <= at
            && at < e.range.end
    })
}
