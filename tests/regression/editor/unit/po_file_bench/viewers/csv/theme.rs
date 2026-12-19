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

#[test]
fn drawer_balanced_reading_tightens_csv_grid_without_affecting_files_view() {
    let style = crate::file_bench::registry::ReadingStyle {
        drawer: Some(po_theme::visuals::DrawerReading::balanced()),
        ..Default::default()
    };
    let mut t = CsvTheme::resolve(false, Scale::Medium);
    t.apply_reading_style(style);
    assert_eq!(
        (
            t.body.size,
            t.header.size,
            t.header.weight,
            t.index.size,
            t.table.row_min_height,
            t.index_width,
        ),
        (13., 13., 600., 12., 32., 32.)
    );
    assert_eq!(t.table.cell_padding, Edges::new(6., 9., 6., 9.));
    assert_eq!(t.inset, Edges::new(16., 16., 48., 16.));

    let mut plain = CsvTheme::resolve(false, Scale::Medium);
    plain.apply_reading_style(Default::default());
    assert_eq!(plain.inset, Edges::all(32.));
    assert_eq!(plain.header.weight, 650.);
}
