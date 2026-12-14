use super::*;

/// `csvDocumentModel.test.ts` with the product's inputs: an edit replaces
/// only its row and serializes on demand (the same text until the next
/// change); accepted source stays byte-exact until a local edit, and a
/// replacement is taken as written; row and column identities follow
/// their moves; undo and redo belong to the model; one edit in a
/// 500 × 20 table shares every other row.
#[test]
fn the_product_model_cases_keep_rows_identities_and_history() {
    let mut m = CsvModel::new("Name,Score\nAda,1\nLin,2", Delimiter::Comma);
    let header = Arc::clone(m.rows().get_arc(0).unwrap());
    let other = Arc::clone(m.rows().get_arc(2).unwrap());
    let target = Arc::clone(m.rows().get_arc(1).unwrap());
    assert!(m.set_cell(1, 1, "10"));
    assert!(Arc::ptr_eq(m.rows().get_arc(0).unwrap(), &header));
    assert!(Arc::ptr_eq(m.rows().get_arc(2).unwrap(), &other));
    assert!(!Arc::ptr_eq(m.rows().get_arc(1).unwrap(), &target));
    assert_eq!(*m.text(), "Name,Score\nAda,10\nLin,2");
    assert!(Rc::ptr_eq(&m.text(), &m.text()));

    let source = "\u{FEFF}name,notes\r\nAda,\"hello\"\r\n";
    let mut m = CsvModel::new(source, Delimiter::Comma);
    assert_eq!(*m.text(), source);
    assert!(m.set_cell(1, 1, "updated"));
    assert_eq!(*m.text(), "\u{FEFF}name,notes\r\nAda,updated\r\n");
    let external = "name,notes\nGrace,\"quoted\"";
    m.replace_content(external);
    assert_eq!(*m.text(), external);

    let mut m = CsvModel::new("Name,Score\nAda,1\nLin,2", Delimiter::Comma);
    let (ada, lin) = (m.rows()[1].id, m.rows()[2].id);
    let (name, score) = (m.content().columns[0], m.content().columns[1]);
    assert!(m.apply(true, Operation::MoveRowDown, 1, 0).changed);
    assert_eq!((m.rows()[1].id, m.rows()[2].id), (lin, ada));
    assert!(m.apply(true, Operation::MoveColumnRight, 1, 0).changed);
    assert_eq!(
        (m.content().columns[0], m.content().columns[1]),
        (score, name)
    );

    let mut m = CsvModel::new("Name,Score\nAda,1", Delimiter::Comma);
    assert!(m.set_cell(1, 1, "2"));
    assert_eq!(*m.text(), "Name,Score\nAda,2");
    assert!(m.undo(false));
    assert_eq!(*m.text(), "Name,Score\nAda,1");
    assert!(m.undo(true));
    assert_eq!(*m.text(), "Name,Score\nAda,2");

    let large = (0..500)
        .map(|r| {
            (0..20)
                .map(|c| format!("r{r}c{c}"))
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut m = CsvModel::new(&large, Delimiter::Comma);
    let before: Vec<_> = (0..500)
        .map(|r| Arc::clone(m.rows().get_arc(r).unwrap()))
        .collect();
    assert!(m.set_cell(250, 10, "updated"));
    for (r, row) in before.iter().enumerate() {
        assert_eq!(
            Arc::ptr_eq(m.rows().get_arc(r).unwrap(), row),
            r != 250,
            "{r}"
        );
    }
    assert_eq!(m.rows()[250].cell_or_empty(10), "updated");
}

#[test]
fn edits_share_history_and_serialize_canonically() {
    let mut m = CsvModel::new("a,b\n1,2\n", Delimiter::Comma);
    assert!(m.content().suggested_header);
    assert!(m.set_cell(1, 1, "x, y"));
    assert_eq!(*m.text(), "a,b\n1,\"x, y\"\n");
    let first = m.rows()[1].id;
    let c = m.apply(true, Operation::InsertRowAbove, 1, 0);
    assert_eq!(c.focus, Some(Focus { row: 1, column: 0 }));
    assert_eq!(m.rows()[2].id, first, "row identities follow their rows");
    assert!(m.append_column(true).changed);
    assert_eq!(m.column_count(), 3);
    assert!(m.undo(false) && m.undo(false) && m.undo(false));
    assert_eq!(*m.text(), "a,b\n1,2\n");
    assert!(m.undo(true));
    assert_eq!(*m.text(), "a,b\n1,\"x, y\"\n");
}

/// `CS-01` & `CS-02`: 200 single-cell edits on a `10,000 × 20` table share
/// untouched rows/cells and retain all 200 undo steps within the 8 MiB budget.
#[test]
fn large_table_10000x20_retains_all_200_incremental_undo_steps() {
    let mut text = String::with_capacity(2_000_000);
    for c in 0..20 {
        if c > 0 {
            text.push(',');
        }
        text.push_str(&format!("col_{c:02}"));
    }
    text.push('\n');
    for r in 0..10_000 {
        for c in 0..20 {
            if c > 0 {
                text.push(',');
            }
            text.push_str(&format!("v{r:04}_{c:02}"));
        }
        text.push('\n');
    }
    let mut m = CsvModel::new(&text, Delimiter::Comma);
    assert_eq!((m.row_count(), m.column_count()), (10_001, 20));
    let untouched_row_before = Arc::clone(m.rows().get_arc(5_000).unwrap());
    let untouched_cell_in_edited_row = Arc::clone(&m.rows()[1].cells[19]);

    for step in 0..200usize {
        let row = 1 + (step * 47) % 9_999;
        // Skip row 5_000 so we can assert zero-copy pointer identity on it!
        let row = if row == 5_000 { 5_001 } else { row };
        let col = step % 18;
        assert!(m.set_cell(row, col, &format!("edited_{step}")));
    }

    // Untouched row and untouched cell inside an edited row keep exact Arc allocations!
    assert!(Arc::ptr_eq(
        &untouched_row_before,
        m.rows().get_arc(5_000).unwrap()
    ));
    assert!(Arc::ptr_eq(
        &untouched_cell_in_edited_row,
        &m.rows()[1].cells[19]
    ));

    // All 200 undo steps MUST be retained!
    assert_eq!(m.undo_len(), 200);
    let mut undone = 0;
    while m.undo(false) {
        undone += 1;
    }
    assert_eq!(undone, 200);
    assert_eq!(*m.text(), text);
}

/// `CS-02` edge case: a single edit exceeding 8 MiB trims older history
/// while retaining that single step itself.
#[test]
fn single_step_exceeding_budget_trims_prior_steps_and_keeps_itself() {
    let mut m = CsvModel::new("a,b\n1,2\n", Delimiter::Comma);
    assert!(m.set_cell(1, 0, "first"));
    assert!(m.set_cell(1, 1, "second"));
    assert_eq!(m.undo_len(), 2);

    // ~4.5M ASCII chars * 2 > 8 MiB in `cell_bytes`.
    let huge = "x".repeat(4_500_000);
    assert!(m.set_cell(1, 0, &huge));
    assert_eq!(m.undo_len(), 1, "older steps trimmed, huge step kept");
    assert!(m.undo(false));
    assert_eq!(m.rows()[1].cell_or_empty(0), "first");
    assert_eq!(m.redo_len(), 1, "huge step stays redoable too");
    assert!(m.undo(true));
    assert_eq!(m.rows()[1].cell_or_empty(0).len(), 4_500_000);
}

/// `CS-05`: unclosed quote disables model edits and never auto-closes on save.
#[test]
fn unclosed_quote_locks_model_and_preserves_raw_bytes() {
    let raw = "id,name\n1,\"alice\n2,bob\n";
    let mut m = CsvModel::new(raw, Delimiter::Comma);
    assert_eq!(m.has_unclosed_quote(), Some(1));
    assert!(!m.input_enabled());
    assert!(!m.set_cell(0, 0, "changed"));
    assert!(!m.apply(true, Operation::InsertRowBelow, 0, 0).changed);
    assert_eq!(*m.text(), raw);
}

/// `CS-10`: `adopt_text` preserves unchanged row/column IDs and pushes an
/// undoable step instead of wiping history.
#[test]
fn adopt_text_preserves_identities_and_undo_stack() {
    let mut m = CsvModel::new("id,name\n1,alice\n2,bob\n", Delimiter::Comma);
    let orig_col_ids = m.content().columns.clone();
    let row0_id = m.rows()[0].id;
    let row1_id = m.rows()[1].id;
    let row2_id = m.rows()[2].id;

    // First make a table edit so undo stack is non-empty.
    assert!(m.set_cell(1, 1, "alicia"));
    assert_eq!(m.undo_len(), 1);

    // External / Source-mode text edits row 1 and inserts a row before `2,bob`.
    assert!(m.adopt_text("id,name\n1,alicia_v2\n9,inserted\n2,bob\n"));
    assert_eq!(m.undo_len(), 2, "history preserved + 1 step added");
    assert_eq!(m.content().columns, orig_col_ids);
    assert_eq!(m.rows()[0].id, row0_id);
    assert_eq!(m.rows()[1].id, row1_id);
    assert_eq!(m.rows()[3].id, row2_id, "unchanged row `2,bob` kept its ID");
    assert_ne!(m.rows()[2].id, row2_id);

    // Undo 1: undoes the external/source adopt!
    assert!(m.undo(false));
    assert_eq!(*m.text(), "id,name\n1,alicia\n2,bob\n");
    // Undo 2: undoes the earlier table cell edit!
    assert!(m.undo(false));
    assert_eq!(*m.text(), "id,name\n1,alice\n2,bob\n");
}
