//! An Agent's Markdown answer as the chat reads it, before any drawing:
//! `react-markdown` + `remark-gfm` semantics parsed with pulldown-cmark
//! ([`parse`]) into an [`ast`] of blocks and inlines, bare addresses linked
//! like GFM ([`autolink`]), and links and inline-code paths classified into
//! file / web / mail chips ([`reference`]). Desktop lays the AST out with
//! GPUI; the phone apps draw the same blocks natively.
pub mod ast;
pub mod autolink;
pub mod parse;
pub mod reference;
#[cfg(test)]
#[path = "../../../../../../tests/regression/chat/unit/po_client/application/chat/domain/markdown/tests.rs"]
mod unit_tests;

pub use ast::{Align, Block, Inline, Item, plain, plain_blocks, safe_href};
pub use parse::parse;
