use super::*;

#[test]
fn resolves_the_reference_table_geometry() {
    let t = CsvTheme::resolve(true, Scale::Medium);
    assert_eq!(
        (
            t.body.size,
            t.header.weight,
            t.table.row_min_height,
            t.index_width
        ),
        (13., 650., 31., 31.)
    );
    assert!((t.body.line_height_px() - 18.85).abs() < 1e-4);
    assert_eq!(t.table.cell_padding, Edges::new(6., 10., 6., 10.));
    assert_eq!(t.inset, Edges::all(32.));
}
