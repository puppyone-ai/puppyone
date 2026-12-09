//! Table cell keys (product `tableCellEditor.ts` keydown, the shortcut
//! reference's `markdownTable` group): with the caret in a cell, Tab and
//! Shift-Tab move to the next and previous cell (Tab past the last cell adds
//! a row; Shift-Tab before the first leaves the table), Enter moves to the
//! cell below (from the last row it leaves the table), Mod-Enter inserts a
//! row below and Escape leaves the table. Cells edit in place in the source,
//! so moving is a caret move to the end of the target cell's text.
use super::{ID, commands, model::Table};
use crate::file_bench::{
    engines::{
        table::operation::Operation,
        text::{selection::Selection, state::Transaction},
        view::{command::Command, extension::EditIntent},
    },
    viewers::markdown::core::features::CommandCx,
};

/// The table, row and column of a selection inside one editable cell.
fn cell_at<'a>(cx: &'a CommandCx) -> Option<(&'a Table, usize, usize)> {
    let s = cx.state.selection;
    let (from, to) = (s.from(), s.to());
    cx.plans
        .iter()
        .filter(|p| p.source.start <= from && to <= p.source.end)
        .filter_map(|p| p.embed())
        .filter(|e| e.feature == ID)
        .filter_map(|e| e.model::<Table>())
        .find_map(|table| {
            table.rows.iter().enumerate().find_map(|(r, row)| {
                let c = row.cells.iter().position(|cell| {
                    cell.editable && cell.range.start <= from && to <= cell.range.end
                })?;
                Some((table, r, c))
            })
        })
}

fn caret_in(table: &Table, row: usize, column: usize) -> Option<Transaction> {
    let cell = table.rows.get(row)?.cells.get(column)?;
    Some(Transaction::select(Selection::cursor(cell.range.end)))
}

/// Leave the table: to the line after it, or before it backwards.
fn leave(cx: &CommandCx, table: &Table, forward: bool) -> Option<Transaction> {
    let doc = &cx.state.doc;
    let at = if forward {
        let last = doc.line_index(table.range.end);
        if last + 1 < doc.line_count() {
            doc.line_range(last + 1).start
        } else {
            table.range.end
        }
    } else {
        table.range.start.saturating_sub(1)
    };
    Some(Transaction::select(Selection::cursor(at)))
}

fn insert_row_below(
    cx: &CommandCx,
    table: &Table,
    row: usize,
    column: usize,
) -> Option<Transaction> {
    let command = commands::structure(table.range.start, Operation::InsertRowBelow, row, column);
    commands::transaction(&command, cx)
}

/// `getAdjacentMarkdownTableCellTarget`: row-major, skipping padding cells.
fn adjacent(table: &Table, row: usize, column: usize, forward: bool) -> Option<(usize, usize)> {
    let cells: Vec<(usize, usize)> = table
        .rows
        .iter()
        .enumerate()
        .flat_map(|(r, cells)| {
            cells
                .cells
                .iter()
                .enumerate()
                .filter(|(_, c)| c.editable)
                .map(move |(c, _)| (r, c))
        })
        .collect();
    let at = cells.iter().position(|&p| p == (row, column))?;
    if forward {
        cells.get(at + 1).copied()
    } else {
        at.checked_sub(1).and_then(|i| cells.get(i).copied())
    }
}

pub(super) fn intercept(intent: EditIntent, cx: &CommandCx) -> Option<Transaction> {
    if !matches!(
        intent,
        EditIntent::Tab | EditIntent::BackTab | EditIntent::Enter | EditIntent::Escape
    ) {
        return None;
    }
    let (table, row, column) = cell_at(cx)?;
    match intent {
        EditIntent::Tab => match adjacent(table, row, column, true) {
            Some((r, c)) => caret_in(table, r, c),
            None => insert_row_below(cx, table, row, column),
        },
        EditIntent::BackTab => match adjacent(table, row, column, false) {
            Some((r, c)) => caret_in(table, r, c),
            None => leave(cx, table, false),
        },
        EditIntent::Enter if row + 1 < table.rows.len() => {
            caret_in(table, row + 1, column).or_else(|| caret_in(table, row + 1, 0))
        }
        EditIntent::Enter | EditIntent::Escape => leave(cx, table, true),
        _ => None,
    }
}

/// Mod-Enter's payload: insert a row below the caret's cell.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct InsertRowHere;

pub fn insert_row_command() -> Command {
    Command::new(ID, InsertRowHere)
}

pub(super) fn insert_row_here(cx: &CommandCx) -> Option<Transaction> {
    let (table, row, column) = cell_at(cx)?;
    insert_row_below(cx, table, row, column)
}
