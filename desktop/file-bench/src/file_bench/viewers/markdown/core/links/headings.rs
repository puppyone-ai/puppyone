//! Pane-local heading fragment index derived lazily from `Syntax`
//! (`TA-34`, `TODO-39`, product `core/links/markdownHeadingTargets.ts`).
use super::fragments::fragment;
use crate::file_bench::{
    viewers::markdown::core::syntax::{Kind, Syntax},
    engines::text::buffer::Buffer,
};
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

/// In-page fragment targets: explicit inline HTML ids (exact, first wins)
/// before heading slugs (`markdownFragmentTargets.ts`).
#[derive(Clone, Debug, Default)]
pub struct Headings(HashMap<String, usize>, HashMap<String, usize>);

impl Headings {
    /// Derive heading fragment targets from parsed `Syntax` `Kind::Heading`
    /// elements (`TA-34`, `TODO-39`) so `#` lines inside fenced code blocks are
    /// ignored and Setext headings are resolved without re-scanning raw text.
    pub fn from_syntax(doc: &Buffer, syntax: &Syntax) -> Self {
        static TRAILING: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"[ \t]+#+[ \t]*$").unwrap());
        static IMAGE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"!\[([^\]]*)\]\([^)]*\)").unwrap());
        static LINK: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\([^)]*\)").unwrap());
        static PUNCTUATION: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"[^\p{Letter}\p{Number}\p{Mark}\s_-]").unwrap());
        static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

        let mut positions = HashMap::new();
        let mut ids: HashMap<String, usize> = HashMap::new();
        let mut counts: HashMap<String, usize> = HashMap::new();
        for el in &syntax.elements {
            if el.kind == Kind::InlineHtml
                && let Some(id) = el.html.as_ref().and_then(|h| h.id.clone())
            {
                ids.entry(id).or_insert(el.range.start);
            }
        }

        for el in &syntax.elements {
            if el.kind != Kind::Heading {
                continue;
            }
            let Some(content_span) = &el.content else {
                continue;
            };
            let clamped = doc.clamp_range(content_span.clone());
            if clamped.is_empty() {
                continue;
            }
            let raw = doc.slice_cow(clamped.clone());
            let stripped = TRAILING.replace(&raw, "");
            let leading = stripped.len() - stripped.trim_start().len();
            let text = stripped.trim();
            if text.is_empty() {
                continue;
            }
            let position = clamped.start + leading;
            let plain = IMAGE.replace_all(text, "$1");
            let plain = LINK.replace_all(&plain, "$1");
            let plain = plain.replace(['`', '*', '_', '~'], "").trim().to_owned();
            let lower = plain.to_lowercase();
            let slug = PUNCTUATION.replace_all(&lower, "");
            let slug = WHITESPACE.replace_all(slug.trim(), "-").into_owned();
            let count = counts.entry(slug.clone()).or_default();
            let key = if *count == 0 {
                slug
            } else {
                format!("{slug}-{count}")
            };
            *count += 1;
            for key in [fragment(&plain), fragment(&key)] {
                if !key.is_empty() {
                    positions.entry(key).or_insert(position);
                }
            }
        }
        Self(positions, ids)
    }

    /// The position `key` (`#fragment`) names: an explicit id with exactly
    /// that decoded name, else a heading. A malformed escape names nothing.
    pub fn get(&self, key: &str) -> Option<usize> {
        let exact = super::fragments::decode_exact(key)?;
        self.1
            .get(&exact)
            .or_else(|| self.0.get(&fragment(key)))
            .copied()
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> &HashMap<String, usize> {
        &self.0
    }
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/core/links/headings.rs"]
mod unit_tests;
