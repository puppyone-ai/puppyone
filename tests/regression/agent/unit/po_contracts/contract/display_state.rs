use super::*;
use core::prelude::v1::test;

fn display(messages: Value) -> AgentDisplay {
    let mut value = create_empty_agent_display().to_value();
    value["messages"] = messages;
    AgentDisplay::from_value(&value).unwrap()
}

#[test]
fn patches_carry_appends_removals_and_order() {
    let long = "x".repeat(200);
    let previous = display(json!([
        {"id": "a", "text": long, "streaming": true, "sequence": 1},
        {"id": "b", "text": "b", "streaming": false, "sequence": 2, "extra": 1},
    ]));
    let mut next = display(json!([
        {"id": "c", "text": "c", "streaming": false, "sequence": 3},
        {"id": "a", "text": format!("{long}yz"), "streaming": false, "sequence": 1},
    ]));
    next.set("lastSequence", 3);
    let patch = create_agent_display_patch(&previous, &next);
    assert_eq!(patch["values"], json!({"lastSequence": 3}));
    let delta = &patch["collections"]["messages"];
    assert_eq!(delta["remove"], json!(["b"]));
    assert_eq!(
        delta["update"][0]["append"]["text"],
        json!({"offset": 200, "text": "yz"})
    );
    assert_eq!(delta["update"][0]["changes"], json!({"streaming": false}));
    assert_eq!(delta["order"], json!(["c", "a"]));
    assert_eq!(apply_agent_display_patch(&previous, &patch).unwrap(), next);
}

#[test]
fn stale_appends_are_rejected() {
    let long = "x".repeat(200);
    let previous = display(json!([{"id": "a", "text": long}]));
    let next = display(json!([{"id": "a", "text": format!("{long}!")}]));
    let patch = create_agent_display_patch(&previous, &next);
    let stale = display(json!([{"id": "a", "text": "short"}]));
    assert_eq!(
        apply_agent_display_patch(&stale, &patch).unwrap_err().0,
        "Agent display text revision is stale."
    );
    assert_eq!(apply_agent_display_patch(&previous, &patch).unwrap(), next);
}

#[test]
fn shared_entries_are_not_compared() {
    let previous = display(json!([{"id": "a", "text": "a"}]));
    let next = previous.clone();
    let patch = create_agent_display_patch(&previous, &next);
    assert_eq!(patch["collections"], json!({}));
}

#[test]
fn chat_origin_headers_are_stripped_from_titles_and_prompts() {
    assert_eq!(
        strip_chat_origin_prefix("[Slack · #kyoto-trip · 小林]\n把第三天改成岚山"),
        "把第三天改成岚山"
    );
    assert_eq!(
        sanitize_session_title("[Slack · #kyoto-trip · 小林]\n把第三天改成岚山\n补充细节"),
        Some("把第三天改成岚山")
    );
    assert_eq!(
        clean_provisional_title("[Slack · #kyoto-trip · 小林]\n把第三天改成岚山"),
        Some("把第三天改成岚山".to_owned())
    );
    assert_eq!(
        session_title_from_prompt("[Slack · #kyoto-trip · 小林]\n把第三天改成岚山"),
        Some("把第三天改成岚山".to_owned())
    );
    assert_eq!(sanitize_session_title("[Slack · #kyoto-trip · 小林]"), None);
    assert_eq!(
        sanitize_session_title("[Slack · #a-very-long-channel-name-truncated-at-80-chars"),
        None
    );
    assert_eq!(
        clean_provisional_title("[Slack · #a-very-long-channel-name-truncated-at-80-chars"),
        None
    );
    // Normal bracketed titles without gateway attribution stay intact.
    assert_eq!(
        sanitize_session_title("[WIP] Update deployment docs"),
        Some("[WIP] Update deployment docs")
    );
}
