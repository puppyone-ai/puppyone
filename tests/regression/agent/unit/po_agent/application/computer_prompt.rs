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
    let sent = provider_prompt(original, &request).unwrap();
    assert!(sent.starts_with(original));
    assert!(sent.contains(" exec CNM -- "));
    assert!(sent.contains("one-time approval"));
    assert!(sent.contains("before dispatch"));
    assert!(sent.contains("Never substitute"));
    assert!(sent.contains("retry an unknown outcome"));
    assert_eq!(request["prompt"], original);
    assert_eq!(provider_prompt(original, &json!({})).unwrap(), original);
    request["computer"]["alias"] = json!("other\nname");
    assert!(provider_prompt(original, &request).is_err());
}
