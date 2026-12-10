//! What an accepted suggestion writes: the shortest wiki target that still
//! opens the file, a Markdown destination relative to the document, and a
//! heading in the form a `#fragment` finds it by.
use super::rank::folder;
use crate::file_bench::{
    navigation::{Document, ReferenceContext},
    viewers::markdown::core::links::{
        OutlineHeading, fragment,
        headings::{numbered_slug, plain_text, slug},
    },
};
use std::collections::HashMap;

fn is_markdown(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

fn strip_extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((base, extension)) if !base.is_empty() && !extension.contains('/') => base,
        _ => name,
    }
}

/// The name key a bare wiki target is looked up by (`ReferenceIndex`
/// titles): the file name without its extension, lowercased.
fn title(name: &str) -> String {
    strip_extension(name).to_lowercase()
}

/// How many files share each [`title`].
pub fn titles(documents: &[Document]) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for document in documents {
        *out.entry(title(super::rank::name(document))).or_default() += 1;
    }
    out
}

/// The shortest wiki target naming `document`: its bare name (without
/// `.md`) when no other file has that name, else its workspace path (a
/// Markdown file's without `.md`), from the root when a path relative to
/// the document would name another file. Each is checked against the
/// resolution a click on it gets.
pub fn wiki_target(
    context: &ReferenceContext,
    titles: &HashMap<String, usize>,
    document: &Document,
) -> String {
    let name = super::rank::name(document);
    let path = document.path.as_str();
    let opens = |target: &str| {
        let resolution = context.resolve(target);
        resolution.exists && !resolution.ambiguous && resolution.path.as_deref() == Some(path)
    };
    let markdown = is_markdown(name);
    let bare = if markdown {
        strip_extension(name)
    } else {
        name
    };
    if titles.get(&title(name)) == Some(&1) && opens(bare) {
        return bare.to_owned();
    }
    let full = if is_markdown(path) {
        strip_extension(path)
    } else {
        path
    };
    if opens(full) {
        return full.to_owned();
    }
    format!("/{full}")
}

/// A Markdown link destination: `%` escapes for what would end it, split
/// it or change its meaning (space, parentheses, angle brackets, `#`, `?`
/// and `%` itself).
fn encode_destination(value: &str, escape_percent: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            ' ' | '(' | ')' | '<' | '>' | '#' | '?' => out.push_str(&format!("%{:02X}", c as u32)),
            '%' if escape_percent => out.push_str("%25"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// `path` relative to the folder of `source`, as a link destination.
pub fn relative_href(source: &str, path: &str) -> String {
    let from: Vec<&str> = folder(source)
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let to: Vec<&str> = path.split('/').collect();
    let (folders, file) = to.split_at(to.len() - 1);
    let shared = from.iter().zip(folders).take_while(|(a, b)| a == b).count();
    let mut parts = vec![".."; from.len() - shared];
    parts.extend(&folders[shared..]);
    parts.extend(file);
    encode_destination(&parts.join("/"), true)
}

/// A fragment written into a link destination (its own `%` escapes kept).
pub fn link_fragment(fragment: &str) -> String {
    encode_destination(fragment, false)
}

/// One heading as a link names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingKey {
    pub level: u8,
    /// What a reader sees.
    pub text: String,
    /// The fragment of a wiki link (`[[Note#Getting Started]]`): the text,
    /// unless it cannot stand in one.
    pub wiki: String,
    /// The fragment of a Markdown link (`note.md#getting-started`).
    pub slug: String,
}

/// What makes a heading's text unusable as a wiki fragment: it would end or
/// split the link, or be read as an escape.
const NOT_IN_WIKI: &[char] = &['[', ']', '|', '#', '%'];

/// The fragments that reach each heading of an outline, assigned as the
/// document's heading index assigns them: the first heading to claim a
/// text or a slug owns it, and a repeated slug is numbered (`intro-1`).
pub fn heading_keys(headings: &[OutlineHeading]) -> Vec<HeadingKey> {
    let mut counts = HashMap::new();
    let mut owners: HashMap<String, usize> = HashMap::new();
    let forms: Vec<(String, String)> = headings
        .iter()
        .enumerate()
        .map(|(i, heading)| {
            let plain = plain_text(&heading.text);
            let slug = numbered_slug(&slug(&plain), &mut counts);
            for key in [fragment(&plain), fragment(&slug)] {
                if !key.is_empty() {
                    owners.entry(key).or_insert(i);
                }
            }
            (plain, slug)
        })
        .collect();
    let owns = |i: usize, key: &str| owners.get(&fragment(key)) == Some(&i);
    headings
        .iter()
        .zip(forms)
        .enumerate()
        .filter_map(|(i, (heading, (plain, slug)))| {
            let wiki = if owns(i, &plain) && !plain.contains(NOT_IN_WIKI) {
                plain.clone()
            } else if owns(i, &slug) && !slug.is_empty() {
                slug.clone()
            } else {
                return None;
            };
            let slug = if owns(i, &slug) && !slug.is_empty() {
                slug
            } else {
                link_fragment(&plain)
            };
            Some(HeadingKey {
                level: heading.level,
                text: plain,
                wiki,
                slug,
            })
        })
        .collect()
}
