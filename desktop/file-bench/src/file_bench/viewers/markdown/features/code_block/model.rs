//! Fenced code block model (`codeBlockModel.ts`, `MA-04`: zero `gpui`).
use std::ops::Range;

/// A fenced code block (`codeBlockModel.ts`).
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct CodeBlock {
    /// Opening line start to closing (or last) line end.
    pub range: Range<usize>,
    /// The code lines between the fences.
    pub code: Range<usize>,
    /// Exact line count inside `code` (`>= 1`), enabling 0px-error
    /// `BlockWidget::estimate_height` before layout so upward scrolls into
    /// tall code blocks never trigger anchor jumps.
    pub code_lines: usize,
    pub language: String,
}
