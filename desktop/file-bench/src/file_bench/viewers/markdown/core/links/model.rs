//! Standard inline link and image token scanners
//! (product `core/links/markdownLinkModel.ts`).
use crate::file_bench::viewers::markdown::shared::token_scan::{closing_paren, is_escaped, scan_delimiter};
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Debug, PartialEq)]
pub struct LinkToken {
    pub range: Range<usize>,
    pub label: Range<usize>,
    pub href: String,
}

/// A standard `![alt](destination "title")` image (`MarkdownImageToken`).
#[derive(Clone, Debug, PartialEq)]
pub struct ImageToken {
    pub range: Range<usize>,
    pub alt: Range<usize>,
    pub href: String,
    pub title: Option<String>,
}

fn trailing_title_start(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    let quote = *bytes.last()?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    for i in (0..bytes.len().saturating_sub(1)).rev() {
        if bytes[i] != quote || is_escaped(bytes, i) {
            continue;
        }
        let before = value[..i].trim_end();
        if before.is_empty() || before.len() == i {
            return None;
        }
        return Some(i);
    }
    None
}

fn destination(value: &str) -> Option<String> {
    destination_and_title(value).map(|(href, _)| href)
}

/// `parseMarkdownImageDestination`: the destination as authored (spaces
/// included) and its optional quoted title.
fn destination_and_title(value: &str) -> Option<(String, Option<String>)> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let unquote = |title: &str| title[1..title.len() - 1].to_owned();
    // `/^<([^>\n]+)>(?:\s+["'][^"']*["'])?$/`
    if let Some(rest) = trimmed.strip_prefix('<')
        && let Some(close) = rest.find('>')
    {
        let (inner, tail) = (&rest[..close], &rest[close + 1..]);
        let title = tail.trim_start();
        let tail_ok = tail.is_empty()
            || (title.len() < tail.len()
                && title.len() >= 2
                && matches!(title.as_bytes()[0], b'"' | b'\'')
                && matches!(title.as_bytes()[title.len() - 1], b'"' | b'\'')
                && !title[1..title.len() - 1].contains(['"', '\'']));
        if !inner.is_empty() && !inner.contains('\n') && tail_ok {
            let href = inner.trim();
            return (!href.is_empty())
                .then(|| (href.to_owned(), (!title.is_empty()).then(|| unquote(title))));
        }
    }
    let (href, title) = match trailing_title_start(trimmed) {
        Some(at) => (trimmed[..at].trim(), Some(unquote(&trimmed[at..]))),
        None => (trimmed, None),
    };
    (!href.is_empty()).then(|| (href.to_owned(), title))
}

/// `[label](destination "title")` tokens of one source string.
pub fn find_links(source: &str) -> Vec<LinkToken> {
    // No inline destination can exist without this adjacent delimiter. Avoid
    // building a bracket index for ordinary prose and unmatched opening runs.
    if !source.contains("](") {
        return Vec::new();
    }
    let bytes = source.as_bytes();
    // Pair nested labels once. Looking for the first `]` mistakes an image's
    // destination for the outer link; rescanning every unmatched `[` is quadratic.
    let mut openings = Vec::new();
    let mut closings = HashMap::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\n' => openings.clear(),
            b'\\' => at += 1,
            b'[' => openings.push(at),
            b']' => {
                if let Some(open) = openings.pop() {
                    closings.insert(open, at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'[' || (i > 0 && bytes[i - 1] == b'!') || is_escaped(bytes, i) {
            i += 1;
            continue;
        }
        let Some(label_to) = closings
            .get(&i)
            .copied()
            .filter(|&t| t > i + 1 && bytes.get(t + 1) == Some(&b'('))
        else {
            i += 1;
            continue;
        };
        let href_from = label_to + 2;
        let (href_to, next) = closing_paren(bytes, href_from);
        let Some(href_to) = href_to.filter(|&t| t > href_from) else {
            i = next;
            continue;
        };
        let label = &source[i + 1..label_to];
        match destination(&source[href_from..href_to]) {
            Some(href) if !label.trim().is_empty() => tokens.push(LinkToken {
                range: i..href_to + 1,
                label: i + 1..label_to,
                href,
            }),
            _ => {}
        }
        i = href_to + 1;
    }
    tokens
}

/// `findStandardMarkdownImageTokens`: `![alt](destination "title")`
/// images of one source string, the alt text on its own line and the
/// destination taken as authored, spaces included (a macOS screenshot's
/// name). Obsidian `![[…]]` embeds are not these.
pub fn find_images(source: &str) -> Vec<ImageToken> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i..].starts_with(b"![") || is_escaped(bytes, i) {
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"![[") {
            i += 3;
            continue;
        }
        let alt_from = i + 2;
        let (alt_to, next) = scan_delimiter(bytes, alt_from, b"]");
        let Some(alt_to) = alt_to.filter(|&t| bytes.get(t + 1) == Some(&b'(')) else {
            i = next.max(i + 1);
            continue;
        };
        let href_from = alt_to + 2;
        let (href_to, next) = closing_paren(bytes, href_from);
        let Some(href_to) = href_to.filter(|&t| t > href_from) else {
            i = next.max(i + 1);
            continue;
        };
        if let Some((href, title)) = destination_and_title(&source[href_from..href_to]) {
            tokens.push(ImageToken {
                range: i..href_to + 1,
                alt: alt_from..alt_to,
                href,
                title,
            });
        }
        i = href_to + 1;
    }
    tokens
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/core/links/model.rs"]
mod unit_tests;
