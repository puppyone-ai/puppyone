use super::provider_prompt;
use serde_json::json;

#[test]
fn computer_hint_only_reaches_the_selected_provider_turn() {
    let original = "Compare @CNM";
    let path = std::env::temp_dir().join("po-turn-test");
    let mut request = json!({"prompt":original,"computer":{"alias":"CNM","endpoint":path}});
    let (native, selection) = provider_prompt(original, &request, true).unwrap();
    assert_eq!(native, original);
    assert_eq!(selection.unwrap().entries()[0].alias, "CNM");
    let (sent, selection) = provider_prompt(original, &request, false).unwrap();
    assert!(selection.is_none());
    assert!(sent.starts_with(original));
    assert!(sent.contains("fresh entry on later turns"));
    assert!(sent.contains(" ssh CNM "));
    for removed in [" exec CNM ", " folders CNM", " read CNM ", " ls CNM "] {
        assert!(!sent.contains(removed));
    }
    assert!(sent.contains("one-time approval"));
    assert!(sent.contains("before dispatch"));
    assert!(sent.contains("Never substitute"));
    assert!(sent.contains("retry an unknown outcome"));
    assert_eq!(request["prompt"], original);
    for native_tool in [true, false] {
        assert_eq!(
            provider_prompt(original, &json!({}), native_tool).unwrap(),
            (original.to_owned(), None)
        );
    }
    let pair = json!({"computer":[request["computer"],{
        "alias":"Ding","shell":"power_shell",
        "endpoint":std::env::temp_dir().join("po-turn-other")
    }]});
    let (sent, _) = provider_prompt(original, &pair, false).unwrap();
    assert!(sent.contains(" ssh CNM ") && sent.contains(" ssh Ding "));
    assert!(sent.contains("PowerShell"));
    let (_, native) = provider_prompt(original, &pair, true).unwrap();
    let refs = native.unwrap();
    assert_eq!(refs.entries().len(), 2);
    assert!(
        refs.find("Ding")
            .unwrap()
            .endpoint
            .ends_with("po-turn-other")
    );
    assert!(refs.find("Unselected").is_none());
    request["computer"]["alias"] = json!("other\nname");
    assert!(provider_prompt(original, &request, false).is_err());
    assert!(provider_prompt(original, &request, true).is_err());
}
