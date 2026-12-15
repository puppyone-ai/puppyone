use super::*;
#[test]
fn actual_ts_workspace_reference_resolutions() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../fixtures/editor/navigation.json"
    ))
    .unwrap();
    for graph in fixture["graphs"].as_array().unwrap() {
        let index = Arc::new(ReferenceIndex::new(
            serde_json::from_value(graph["documents"].clone()).unwrap(),
        ));
        for case in graph["cases"].as_array().unwrap() {
            let context = ReferenceContext {
                source: case["source"].as_str().unwrap().into(),
                index: index.clone(),
            };
            let target = case["target"].as_str().unwrap();
            let result = if case["kind"] == "wiki" {
                Some(context.resolve(target))
            } else {
                context.markdown(target)
            };
            let actual = result.map(|r| serde_json::json!({"exists":r.exists,"ambiguous":r.ambiguous,"path":r.path,"candidates":r.candidates}));
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                case["expected"],
                "{case}"
            );
        }
    }
}
#[test]
fn qualified_resources_never_fall_back_to_local_paths() {
    let index = ReferenceIndex::new(vec![Document {
        path: "puppyone-local:/foreign/note.md".into(),
        name: "note.md".into(),
    }]);
    assert_eq!(
        index.resolve("source.md", "puppyone-local://foreign/note.md"),
        Resolution::default()
    );
}
