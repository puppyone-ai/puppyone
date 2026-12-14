//! Inline syntax feature slice (product `features/inline-syntax/`):
//! `==highlight==`, `%%comment%%`, and `:shortcode:` emoji recognition.
pub mod syntax;

use crate::file_bench::{
    viewers::markdown::core::{
        features::MarkdownFeature,
        syntax::{Element, Syntax},
    },
    engines::text::buffer::Buffer,
};
use std::ops::Range;

pub struct InlineSyntaxFeature;
pub static FEATURE: InlineSyntaxFeature = InlineSyntaxFeature;
pub const ID: &str = "inline-syntax";

impl MarkdownFeature for InlineSyntaxFeature {
    fn id(&self) -> &'static str {
        ID
    }

    fn recognize_inline(&self, line_start: usize, line_text: &str, out: &mut Vec<Element>) {
        syntax::recognize_line(line_start, line_text, out);
    }

    fn collect_range(
        &self,
        doc: &Buffer,
        syntax: &Syntax,
        window: Range<usize>,
        out: &mut Vec<Element>,
    ) {
        syntax::collect_emoji_in_range(doc, syntax, window, out);
    }
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/features/inline_syntax/mod.rs"]
mod unit_tests;
