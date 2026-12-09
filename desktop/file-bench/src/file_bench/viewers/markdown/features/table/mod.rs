//! Markdown tables (product features/table): the model of rows and cells
//! over the source, its block plan, the cell decorations (each cell's inline
//! Markdown; pipes and the delimiter row are not caret positions) and the
//! table widget.
mod commands;
#[cfg(test)]
pub(crate) mod controls;
#[cfg(not(test))]
mod controls;
mod focus;
mod keys;
#[cfg(test)]
pub(crate) mod interaction;
#[cfg(not(test))]
mod interaction;
#[cfg(test)]
pub(crate) mod layout;
#[cfg(not(test))]
mod layout;
mod menu;
pub mod model;
mod operation;
pub mod plan;
pub mod scroll;
pub mod style;
#[cfg(test)]
#[path = "tests.rs"]
mod component_tests;
pub mod viewport;
#[cfg(test)]
pub(crate) mod widget;
#[cfg(not(test))]
mod widget;

use crate::file_bench::{
    viewers::markdown::{
        core::{
            decorations::BlockDecoration,
            features::{CommandCx, CompileCx, FeatureKeybinding, MarkdownFeature, WidgetFactoryCx},
            plans::{BlockEmbed, Plan},
        },
        platform::sessions::{self, Sessions},
        style::cascade::LineContext,
    },
    engines::text::state::Transaction,
    engines::view::{command::Command, extension::EditIntent, widget::BlockWidget},
};
use model::Table;
use std::rc::Rc;
use widget::TableWidget;

pub struct TableFeature;
pub static FEATURE: TableFeature = TableFeature;
pub const ID: &str = "table";
#[cfg(test)]
pub(crate) use commands::structure as structure_command;

impl MarkdownFeature for TableFeature {
    fn id(&self) -> &'static str {
        ID
    }

    /// `tableFeature` collectBlock: the model narrows the parser's table.
    fn compile_blocks(&self, cx: &CompileCx, out: &mut Vec<Plan>) {
        plan::compile_blocks(cx, out);
    }

    fn block_widget(
        &self,
        embed: &BlockEmbed,
        cx: &WidgetFactoryCx,
    ) -> Option<Rc<dyn BlockWidget>> {
        let namespace = cx
            .assets
            .map(|a| format!("{}:{}", a.workspace_identity(), a.document.display()));
        Some(Rc::new(
            TableWidget::new(
                embed.model::<Table>()?,
                &cx.theme.table,
                cx.theme.body.text.weight,
                cx.theme.dark,
            )
            .with_sessions(
                cx.feature_state::<Sessions>(sessions::SLOT).cloned(),
                namespace,
            ),
        ))
    }

    /// Structure operations from the widget's rails, grips and menu, and
    /// Mod-Enter's row below the caret's cell.
    fn command(&self, command: &Command, cx: &CommandCx) -> Option<Transaction> {
        if command.payload::<keys::InsertRowHere>().is_some() {
            return keys::insert_row_here(cx);
        }
        commands::transaction(command, cx)
    }

    /// Tab, Shift-Tab, Enter and Escape in a cell.
    fn intercept(&self, intent: EditIntent, cx: &CommandCx) -> Option<Transaction> {
        keys::intercept(intent, cx)
    }

    fn keybindings(&self) -> &'static [FeatureKeybinding] {
        &[FeatureKeybinding {
            chord: "secondary-enter",
            command: keys::insert_row_command,
        }]
    }

    /// Cells render their inline Markdown (header cells inherit the header
    /// weight, `th strong { font-weight: inherit }`); the pipes, cell padding
    /// and delimiter row are not caret positions.
    fn decorate_block(&self, embed: &BlockEmbed, cx: &mut BlockDecoration) {
        let Some(table) = embed.model::<Table>() else {
            return;
        };
        let (header_weight, body_weight) =
            (cx.theme().table.header_weight, cx.theme().body.text.weight);
        for line in table.lines.clone() {
            let range = cx.doc().line_range(line);
            match table.rows.iter().find(|r| r.line == line) {
                Some(row) => {
                    let context = LineContext {
                        weight: if row.header {
                            header_weight
                        } else {
                            body_weight
                        },
                        heading: row.header,
                        ..Default::default()
                    };
                    cx.inline_line(line, context);
                    let mut at = range.start;
                    for cell in row.cells.iter().filter(|c| c.editable) {
                        cx.atomic(at..cell.range.start);
                        at = cell.range.end;
                    }
                    cx.atomic(at..range.end);
                }
                // The delimiter row (and its line break).
                None => {
                    let end = (range.end + 1).min(cx.doc().len());
                    cx.atomic(range.start..end);
                }
            }
        }
    }
}
