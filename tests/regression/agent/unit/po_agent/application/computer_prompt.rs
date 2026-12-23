use super::provider_prompt;
use crate::agent::contract::session_port::ComputerReference;
use serde_json::json;

#[test]
fn computer_hint_only_reaches_the_selected_provider_turn() {
    let original = "Compare @CNM";
    let path = std::env::temp_dir()
        .join("po-turn-test")
        .join(ComputerReference::binary_name());
    let mut request = json!({"prompt":original,"computer":{"alias":"CNM","executable":path}});
    let (native, selection) = provider_prompt(original, &request, true).unwrap();
    assert_eq!(native, original);
    assert_eq!(selection.unwrap().alias, "CNM");
    let (sent, selection) = provider_prompt(original, &request, false).unwrap();
    assert!(selection.is_none());
    assert!(sent.starts_with(original));
    assert!(sent.contains("fresh entry on later turns"));
    assert!(sent.contains(" bash CNM -- "));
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
    request["computer"]["alias"] = json!("other\nname");
    assert!(provider_prompt(original, &request, false).is_err());
    assert!(provider_prompt(original, &request, true).is_err());
}
