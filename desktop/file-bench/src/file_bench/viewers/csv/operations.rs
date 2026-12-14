//! Structural table edits (viewers/csv/csvTableOperations.ts): a pure model
//! over the row matrix. The first row stays fixed while it is the header.

pub use crate::file_bench::engines::table::operation::{Focus, MAX_COLUMNS, MAX_DATA_ROWS, Operation};

fn empty(columns: usize) -> Vec<String> {
    vec![String::new(); columns]
}

fn move_item<T>(items: &mut Vec<T>, from: usize, to: usize) {
    let item = items.remove(from);
    items.insert(to.min(items.len()), item);
}

/// `applyCsvTableOperation` at (`row`, `column`).
pub fn apply(
    source: &[Vec<String>],
    header: bool,
    op: Operation,
    row: usize,
    column: usize,
) -> (Vec<Vec<String>>, Focus) {
    let columns = source.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let mut rows: Vec<Vec<String>> = source
        .iter()
        .map(|r| {
            let mut r = r.clone();
            r.resize(columns, String::new());
            r
        })
        .collect();
    if rows.is_empty() {
        rows.push(empty(columns));
    }
    let first = usize::from(header);
    let data_count = rows.len().saturating_sub(first);
    let movable = row >= first && row < rows.len();
    let r = row.clamp(first, first.max(rows.len() - 1));
    let c = column.min(columns - 1);
    let mut focus = Focus {
        row: r.min(rows.len() - 1),
        column: c,
    };
    match op {
        Operation::InsertRowAbove => {
            if data_count < MAX_DATA_ROWS {
                let at = r.clamp(first, rows.len());
                rows.insert(at, empty(columns));
                focus = Focus { row: at, column: 0 };
            }
        }
        Operation::InsertRowBelow => {
            if data_count < MAX_DATA_ROWS {
                let at = (r + 1).clamp(first, rows.len());
                rows.insert(at, empty(columns));
                focus = Focus { row: at, column: 0 };
            }
        }
        Operation::DuplicateRow => {
            if movable && r < rows.len() && data_count < MAX_DATA_ROWS {
                let copy = rows[r].clone();
                rows.insert(r + 1, copy);
                focus = Focus {
                    row: r + 1,
                    column: 0,
                };
            }
        }
        Operation::MoveRowUp => {
            if movable && r > first && r < rows.len() {
                rows.swap(r, r - 1);
                focus = Focus {
                    row: r - 1,
                    column: c,
                };
            }
        }
        Operation::MoveRowDown => {
            if movable && r + 1 < rows.len() {
                rows.swap(r, r + 1);
                focus = Focus {
                    row: r + 1,
                    column: c,
                };
            }
        }
        Operation::MoveRowTo(target) => {
            let target = target.clamp(first, first.max(rows.len() - 1));
            if movable && r < rows.len() && r != target {
                move_item(&mut rows, r, target);
                focus = Focus {
                    row: target,
                    column: c,
                };
            }
        }
        Operation::DeleteRow => {
            if movable && r < rows.len() {
                if header || rows.len() > 1 {
                    rows.remove(r);
                } else {
                    rows[0] = empty(columns);
                }
                let next = if rows.len() > first {
                    r.min(rows.len() - 1).max(first)
                } else {
                    rows.len().saturating_sub(1)
                };
                focus = Focus {
                    row: next,
                    column: c,
                };
            }
        }
        Operation::InsertColumnLeft => {
            if columns < MAX_COLUMNS {
                for row in &mut rows {
                    row.insert(c, String::new());
                }
                focus = Focus {
                    row: r.min(rows.len() - 1),
                    column: c,
                };
            }
        }
        Operation::InsertColumnRight => {
            if columns < MAX_COLUMNS {
                for row in &mut rows {
                    row.insert(c + 1, String::new());
                }
                focus = Focus {
                    row: r.min(rows.len() - 1),
                    column: c + 1,
                };
            }
        }
        Operation::MoveColumnLeft => {
            if c > 0 {
                for row in &mut rows {
                    row.swap(c, c - 1);
                }
                focus = Focus {
                    row: r.min(rows.len() - 1),
                    column: c - 1,
                };
            }
        }
        Operation::MoveColumnRight => {
            if c + 1 < columns {
                for row in &mut rows {
                    row.swap(c, c + 1);
                }
                focus = Focus {
                    row: r.min(rows.len() - 1),
                    column: c + 1,
                };
            }
        }
        Operation::MoveColumnTo(target) => {
            let target = target.min(columns - 1);
            if c != target {
                for row in &mut rows {
                    move_item(row, c, target);
                }
                focus = Focus {
                    row: r.min(rows.len() - 1),
                    column: target,
                };
            }
        }
        Operation::DeleteColumn => {
            if columns > 1 {
                for row in &mut rows {
                    row.remove(c);
                }
                focus = Focus {
                    row: r.min(rows.len() - 1),
                    column: c.min(columns - 2),
                };
            }
        }
        Operation::ExpandToShape {
            data_rows,
            columns: target_columns,
        } => {
            let header_rows = usize::from(header);
            let current_data = rows.len().saturating_sub(header_rows);
            let target_data = current_data.max(data_rows.min(MAX_DATA_ROWS));
            let target_columns = columns.max(target_columns.clamp(1, MAX_COLUMNS));
            let target_rows = (target_data + header_rows).max(1);
            let original = rows.len();
            for row in &mut rows {
                row.resize(target_columns, String::new());
            }
            while rows.len() < target_rows {
                rows.push(empty(target_columns));
            }
            let first_focusable = header_rows.min(rows.len() - 1);
            focus = Focus {
                row: if rows.len() > original {
                    original
                } else {
                    r.clamp(first_focusable, rows.len() - 1)
                },
                column: if target_columns > columns { columns } else { c },
            };
        }
        // Markdown-only operations: a CSV has no alignment row.
        Operation::SetColumnAlignment(_) | Operation::DeleteTable => {}
    }
    (rows, focus)
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/unit/po_file_bench/viewers/csv/operations.rs"]
mod unit_tests;
