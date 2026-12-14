use super::*;
use crate::file_bench::{
    engines::text::buffer::Buffer,
    viewers::markdown::features::table::model::{Cell, Row, table_block},
};

fn table(source: &str) -> Table {
    let doc = Buffer::new(source);
    table_block(&doc, &(0..doc.len())).unwrap()
}

fn synthetic_table(row_count: usize, col_count: usize, cell_text: &str) -> Table {
    let rows = (0..row_count)
        .map(|r| Row {
            cells: (0..col_count)
                .map(|_| Cell {
                    range: 0..0,
                    text: cell_text.to_owned(),
                    editable: true,
                })
                .collect(),
            header: r == 0,
            line: if r == 0 { 0 } else { r + 1 },
        })
        .collect();
    Table {
        range: 0..10,
        lines: 0..row_count + 1,
        alignments: vec![Alignment::None; col_count],
        rows,
        refinement_valid: true,
    }
}

#[test]
fn serialization_pads_escapes_and_keeps_alignment() {
    let t = table("| Name | Value |\n| :-- | --: |\n| a\\|b | 1 |");
    let edit = apply(&t, Operation::SetColumnAlignment(Alignment::Center), 1, 1);
    assert_eq!(
        edit.replacement,
        "| Name | Value |\n| :--- | :---: |\n| a\\|b | 1     |"
    );
    assert_eq!(&edit.replacement[edit.cells[1][0].clone()], "a\\|b");
    assert_eq!(
        serialize(&[vec!["中文".into()], vec!["x".into()]], &[Alignment::None]).0,
        "| 中文  |\n| --- |\n| x   |"
    );
}

#[test]
fn rows_and_columns_follow_the_product_rules() {
    let t = table("| h1 | h2 |\n| --- | --- |\n| a | b |\n| c | d |");
    let e = apply(&t, Operation::InsertRowAbove, 0, 1);
    assert_eq!(e.replacement.lines().nth(2), Some("|     |     |"));
    assert_eq!(e.focus, Some(Focus { row: 1, column: 0 }));
    let e = apply(&t, Operation::MoveRowTo(1), 2, 0);
    assert_eq!(e.replacement.lines().nth(2), Some("| c   | d   |"));
    assert_eq!(e.focus, Some(Focus { row: 1, column: 0 }));
    assert_eq!(
        apply(&t, Operation::DeleteRow, 0, 0)
            .replacement
            .lines()
            .count(),
        4
    );
    let e = apply(&t, Operation::InsertColumnRight, 1, 0);
    assert_eq!(e.replacement.lines().next(), Some("| h1  |     | h2  |"));
    assert_eq!(e.focus, Some(Focus { row: 1, column: 1 }));
    let e = apply(&t, Operation::MoveColumnTo(0), 1, 1);
    assert_eq!(e.replacement.lines().nth(2), Some("| b   | a   |"));
    assert_eq!(apply(&t, Operation::DeleteTable, 0, 0).replacement, "");
}

#[test]
fn capacity_limits_refuse_row_and_column_insertions_cleanly() {
    // Row limit (`ROW_LIMIT = 2000`).
    let at_row_cap = synthetic_table(ROW_LIMIT, 2, "x");
    assert!(try_apply(&at_row_cap, Operation::InsertRowAbove, 1, 0).is_none());
    assert!(try_apply(&at_row_cap, Operation::InsertRowBelow, 1, 0).is_none());
    assert!(try_apply(&at_row_cap, Operation::DuplicateRow, 1, 0).is_none());
    // Deleting a row at capacity is still allowed!
    assert!(try_apply(&at_row_cap, Operation::DeleteRow, 1, 0).is_some());

    // Column limit (`COLUMN_LIMIT = 64`).
    let at_col_cap = synthetic_table(3, COLUMN_LIMIT, "x");
    assert!(try_apply(&at_col_cap, Operation::InsertColumnLeft, 0, 0).is_none());
    assert!(try_apply(&at_col_cap, Operation::InsertColumnRight, 0, 0).is_none());
    assert!(try_apply(&at_col_cap, Operation::DeleteColumn, 0, 0).is_some());

    // Cell budget (`CELL_LIMIT = 20_000`): 500 rows * 40 cols = 20_000 cells.
    let at_cell_cap = synthetic_table(500, 40, "x");
    assert!(try_apply(&at_cell_cap, Operation::InsertRowBelow, 1, 0).is_none());
    assert!(try_apply(&at_cell_cap, Operation::InsertColumnRight, 0, 0).is_none());

    // Per-row byte budget (`ROW_BYTE_LIMIT = 64 KiB`): adding a column when near 64 KiB refuses cleanly.
    let wide_cell = "a".repeat(ROW_BYTE_LIMIT - 4);
    let near_byte_cap = synthetic_table(2, 1, &wide_cell);
    assert!(try_apply(&near_byte_cap, Operation::InsertColumnRight, 0, 0).is_none());
}
