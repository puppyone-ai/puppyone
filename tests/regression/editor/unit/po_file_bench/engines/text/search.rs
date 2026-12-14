#[test]
fn literal_unicode_search_matches_current_ts() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../fixtures/editor/code.json"
    ))
    .unwrap();
    for case in fixture["searches"].as_array().unwrap() {
        let actual: Vec<_> = super::find_all(
            case["source"].as_str().unwrap(),
            case["query"].as_str().unwrap(),
        )
        .into_iter()
        .map(|r| [r.start, r.end])
        .collect();
        assert_eq!(serde_json::json!(actual), case["expected"], "{case}");
    }
}
