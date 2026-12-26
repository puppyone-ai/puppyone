use super::*;
#[test]
fn names_match_product_extensions_and_reject_path_escape() {
    assert_eq!(
        normalize_name(Entry::Markdown, " Readme.MDX ").unwrap(),
        "Readme.MDX"
    );
    assert_eq!(normalize_name(Entry::Csv, "Table").unwrap(), "Table.csv");
    assert_eq!(
        normalize_name(Entry::Whiteboard, "Plan").unwrap(),
        "Plan.excalidraw"
    );
    assert_eq!(
        normalize_name(Entry::Whiteboard, "Plan.Excalidraw.json").unwrap(),
        "Plan.Excalidraw.json"
    );
    for name in ["", "..", "a/b", "a\\b", "a\0b"] {
        assert!(normalize_name(Entry::Text, name).is_err())
    }
}
