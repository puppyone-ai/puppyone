//! Shared input for built-in Rust themes and the GPUI author tool.
//! Keep resolution here so a sparse theme also updates its derived colours.
use super::{markdown::MarkdownOverrides, table::TableOverrides};
use crate::{Appearance, Color, Style, file::ThemeEntry};

pub struct Overrides<C> {
    pub style: Style<Option<C>>,
    pub markdown: MarkdownOverrides<C>,
    pub table: TableOverrides<C>,
}

impl<C> Default for Overrides<C> {
    fn default() -> Self {
        Self {
            style: Style::default(),
            markdown: MarkdownOverrides::default(),
            table: TableOverrides::default(),
        }
    }
}

impl<C> Overrides<C> {
    pub fn into_entry(self, appearance: Appearance, color: impl Fn(C) -> Color) -> ThemeEntry {
        ThemeEntry {
            appearance,
            inherits: None,
            style: self.style.overrides(&color),
            markdown: self.markdown.overrides(&color),
            table: self.table.overrides(&color),
        }
    }
}
