use super::*;

#[test]
fn rows_cells_and_alignments_follow_the_product_model() {
    let doc = Buffer::new("| Name | Value \\| x |\n| :-- | --: |\n| a | b |\n| c |\nprose");
    let t = table_block(&doc, &(0..doc.len())).unwrap();
    assert_eq!(t.lines, 0..4);
    assert_eq!(t.alignments, vec![Alignment::Left, Alignment::Right]);
    assert_eq!(t.rows[0].cells[1].text, "Value | x");
    assert_eq!(doc.slice(t.rows[0].cells[0].range.clone()), "Name");
    assert!(!t.rows[2].cells[1].editable);
    assert!(is_table_source_line("| a | b |") && !is_table_source_line("a | b"));
}
