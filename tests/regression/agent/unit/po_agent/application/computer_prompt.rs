use super::provider_prompt;
use serde_json::json;

#[test]
fn computer_hint_is_provider_neutral_and_contains_no_private_arguments() {
    let original = "Compare @CNM";
    assert_eq!(
        provider_prompt(original, &json!({})).unwrap(),
        (original.to_owned(), None)
    );
    let entry = json!({"alias":"CNM","endpoint":std::env::temp_dir().join("po-turn-test")});
    let mut request = json!({"prompt":original,"computer":[entry,{
        "alias":"Ding","shell":"power_shell","endpoint":std::env::temp_dir().join("po-turn-other")
    }]});
    let (sent, refs) = provider_prompt(original, &request).unwrap();
    assert!(sent.starts_with(original));
    for wanted in [
        "puppyone skill",
        "puppyone ls --json",
        "puppyone -c CNM apps ls --available",
        "puppyone -c Ding run APP -- ARGS",
        "Never use execute as a fallback",
        "one-time approval",
        "before dispatch",
        "retry an unknown outcome",
    ] {
        assert!(sent.contains(wanted), "{wanted}");
    }
    for private in [
        "--puppyone-turn",
        "po-turn-",
        "puppy-one-rust",
        "computer_ssh",
        " ssh CNM ",
        "PUPPYONE_COMPUTER_CONTEXT",
    ] {
        assert!(!sent.contains(private), "{private}");
    }
    let refs = refs.unwrap();
    assert!(
        refs.find("Ding")
            .unwrap()
            .endpoint
            .ends_with("po-turn-other")
    );
    assert!(refs.find("Unselected").is_none());
    assert_eq!(request["prompt"], original);
    request["computer"][0]["alias"] = json!("other\nname");
    assert!(provider_prompt(original, &request).is_err());
}

#[test]
fn private_directory_has_no_persisted_alias_or_personal_fallback() {
    let entry = json!({"alias":"directory","directory":true,"endpoint":std::env::temp_dir().join("po-turn-private")});
    let (prompt, refs) = provider_prompt("Find my phone", &json!({"computer":[entry]})).unwrap();
    assert!(prompt.contains("puppyone ls --json"));
    assert!(!prompt.contains("po-turn-private"));
    assert!(!prompt.contains("@directory"));
    assert!(refs.unwrap().entries()[0].directory);
    let pin = json!({"alias":"Mac","endpoint":std::env::temp_dir().join("po-turn-pin")});
    assert!(provider_prompt("no", &json!({"computer":[entry,pin]})).is_err());
}
