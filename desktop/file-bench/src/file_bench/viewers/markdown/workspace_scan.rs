//! A Markdown document read off the UI thread, as the editor would parse
//! it (its built-in features), for workspace indexes: its outgoing links
//! and its heading outline.
use super::{
    composition::FEATURES,
    core::{
        links::{OutgoingLink, OutlineHeading, outgoing_links, outline_headings},
        syntax::Syntax,
    },
};
use crate::file_bench::engines::text::buffer::Buffer;

/// What a document links to and how it is outlined.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkdownScan {
    pub links: Vec<OutgoingLink>,
    pub headings: Vec<OutlineHeading>,
}

/// Parse `text` once and read its links and headings.
pub fn scan(text: &str) -> MarkdownScan {
    let doc = Buffer::new(text);
    let syntax = Syntax::parse_with(&doc, FEATURES);
    MarkdownScan {
        links: outgoing_links(&doc, &syntax),
        headings: outline_headings(&doc, &syntax),
    }
}
