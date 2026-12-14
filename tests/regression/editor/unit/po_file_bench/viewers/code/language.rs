use super::Language;
#[test]
fn languages_and_indent_match_current_ts() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../fixtures/editor/code.json"
    ))
    .unwrap();
    for case in fixture["languageCases"].as_array().unwrap() {
        let result = Language::resolve(case["language"].as_str(), case["name"].as_str().unwrap());
        assert_eq!(result.0, case["expected"].as_str().unwrap(), "{case}");
        assert_eq!(
            result.tab_size(),
            case["tabSize"].as_u64().unwrap() as usize,
            "{case}"
        );
        assert_eq!(
            " ".repeat(result.tab_size()),
            case["indent"].as_str().unwrap(),
            "{case}"
        );
    }
}
