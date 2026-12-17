use super::*;
use crate::file_bench::{engines::table::operation::Operation, viewers::csv::document::Delimiter};

/// `csvColumnLayoutModel.test.ts`: the view's widths catch up with the
/// document whenever it syncs (also after columns were added while it
/// was away, and on undo); a cell edit never resizes a column; widths
/// follow column identities through a move, a delete and its undo;
/// compatible stored widths are restored without entering the CSV;
/// only initial and reset widths are capped, an explicit width is kept;
/// fitting scales proportionally and keeps readable minimums.
#[test]
fn widths_follow_column_identities_and_never_follow_cell_content() {
    let mut m = CsvModel::new("Name,Score\nAda,1", Delimiter::Comma);
    let mut layout = ColumnLayout::new(&m, None);
    assert!(layout.set_width(0, 240.));
    assert!(m.append_column(true).changed);
    assert!(layout.sync(&m));
    assert_eq!(layout.widths, [240., 96., 96.]);
    assert!(m.append_column(true).changed);
    assert!(layout.sync(&m));
    assert_eq!(layout.widths, [240., 96., 96., 96.]);
    assert!(m.undo(false));
    assert!(layout.sync(&m));
    assert_eq!(layout.widths, [240., 96., 96.]);

    let mut m = CsvModel::new("Name,Score\nAda,1", Delimiter::Comma);
    let mut layout = ColumnLayout::new(&m, None);
    assert!(m.set_cell(1, 0, "Ada Lovelace with a deliberately long display value"));
    assert!(!layout.sync(&m));
    assert_eq!(layout.widths, [96., 96.]);

    let mut m = CsvModel::new("Name,Score\nAda,1", Delimiter::Comma);
    let mut layout = ColumnLayout::new(&m, None);
    layout.set_width(0, 240.);
    assert!(m.apply(true, Operation::MoveColumnRight, 1, 0).changed);
    layout.sync(&m);
    assert_eq!(layout.widths, [96., 240.]);
    assert!(m.apply(true, Operation::DeleteColumn, 1, 1).changed);
    layout.sync(&m);
    assert_eq!(layout.widths, [96.]);
    assert!(m.undo(false));
    layout.sync(&m);
    assert_eq!(layout.widths, [96., 240.]);

    let m = CsvModel::new("Name,Score\nAda,1", Delimiter::Comma);
    assert_eq!(
        ColumnLayout::new(&m, Some(&[180., 260.])).widths,
        [180., 260.]
    );
    assert_eq!(*m.text(), "Name,Score\nAda,1");

    let long = format!("Name\n{}", "x".repeat(100));
    let m = CsvModel::new(&long, Delimiter::Comma);
    assert_eq!(
        ColumnLayout::new(&m, None).widths,
        [COLUMN_INITIAL_MAX_WIDTH]
    );
    let mut restored = ColumnLayout::new(&m, Some(&[420.]));
    assert_eq!(restored.widths, [420.]);
    assert!(restored.reset(&m));
    assert_eq!(restored.widths, [COLUMN_INITIAL_MAX_WIDTH]);

    let fit = |current: &[f32], available| table::fit_widths(current, available, MAX_WIDTH);
    assert_eq!(fit(&[100., 200.], 600.), [200., 400.]);
    assert_eq!(fit(&[100., 200.], 120.), [96., 96.]);
    assert_eq!(fit(&[500., 100.], 1_400.), [560., 560.]);
}
