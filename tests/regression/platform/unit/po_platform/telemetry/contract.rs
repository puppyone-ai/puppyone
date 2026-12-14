use super::*;
use core::prelude::v1::test;
use serde_json::json;

fn input(retention: Option<&'static str>) -> EventInput<'static> {
    EventInput {
        activity_day: "2026-08-27",
        anonymous_id: "m1_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        app_version: "0.3.10",
        architecture: "arm64",
        event_id: "123e4567-e89b-42d3-a456-426614174000",
        os_major: "15.6.1",
        platform: "darwin",
        retention_id: retention,
    }
}
const R: &str = "r1_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[test]
fn a_daily_active_payload_is_fixed_and_carries_no_workspace_or_account_fields() {
    let event = daily_active(&input(Some(R))).unwrap();
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(
        value,
        json!({
            "schema_version": 2,
            "event_id": "123e4567-e89b-42d3-a456-426614174000",
            "event": "desktop_daily_active",
            "activity_day": "2026-08-27",
            "anonymous_id": "m1_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "retention_id": R,
            "properties": {
                "app_version": "0.3.10",
                "platform": "darwin",
                "architecture": "arm64",
                "os_major": "15",
                "notice_version": 2,
            },
        })
    );
    // The product's field order, as the ingest service receives it.
    let text = serde_json::to_string(&event).unwrap();
    assert!(text.starts_with(r#"{"schema_version":2,"event_id":"#));
    assert!(text.contains(r#""anonymous_id":"m1_"#) && text.ends_with(r#""notice_version":2}}"#));
    let lower = text.to_lowercase();
    for word in ["path", "prompt", "account", "email", "remote", "repository"] {
        assert!(!lower.contains(word), "{word}");
    }
    assert!(is_event(&value));
}

#[test]
fn unregistered_fields_timestamps_and_impossible_days_are_rejected() {
    let mut value = serde_json::to_value(daily_active(&input(Some(R))).unwrap()).unwrap();
    let mut extra = value.clone();
    extra["workspace_path"] = json!("/private/project");
    assert!(!is_event(&extra));
    let mut locale = value.clone();
    locale["properties"]["locale"] = json!("en-US");
    assert!(!is_event(&locale));
    let mut null_retention = value.clone();
    null_retention["retention_id"] = Value::Null;
    assert!(!is_event(&null_retention));
    assert_eq!(
        daily_active(&EventInput {
            activity_day: "2026-08-27T07:00:00.000Z",
            ..input(Some(R))
        }),
        Err(Invalid::ActivityDay)
    );
    value["activity_day"] = json!("2026-02-30");
    assert!(!is_event(&value));
}

#[test]
fn daily_activity_outside_the_cohort_window_omits_the_retention_id() {
    let event = daily_active(&EventInput {
        activity_day: "2026-12-05",
        ..input(None)
    })
    .unwrap();
    assert_eq!(event.retention_id, None);
    let value = serde_json::to_value(&event).unwrap();
    assert!(value.get("retention_id").is_none());
    assert!(is_event(&value));
}

#[test]
fn exactly_one_first_run_shape_is_allowed() {
    let event = first_run(&input(Some(R))).unwrap();
    assert_eq!(event.event, FIRST_RUN);
    assert_eq!(event.retention_id.as_deref(), Some(R));
    assert_eq!(event.properties.onboarding_version, Some(1));
    let mut value = serde_json::to_value(&event).unwrap();
    assert!(is_event(&value));
    value["properties"]["onboarding_version"] = json!(2);
    assert!(!is_event(&value));
    // A first-run event without its retention ID cannot be built.
    assert_eq!(first_run(&input(None)), Err(Invalid::RetentionId));
    // Daily activity never carries the onboarding version.
    let mut daily = serde_json::to_value(daily_active(&input(None)).unwrap()).unwrap();
    daily["properties"]["onboarding_version"] = json!(1);
    assert!(!is_event(&daily));
}

#[test]
fn the_exact_legacy_schema_still_validates_for_queued_events() {
    let legacy = json!({
        "schema_version": 1,
        "event_id": "123e4567-e89b-42d3-a456-426614174000",
        "event": "desktop_daily_active",
        "activity_day": "2026-08-27",
        "anonymous_id": "m1_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "properties": {
            "app_version": "0.3.10",
            "platform": "darwin",
            "architecture": "arm64",
            "os_major": "15",
            "notice_version": 1,
        },
    });
    assert!(is_event(&legacy));
    let mut with_retention = legacy.clone();
    with_retention["retention_id"] = json!(R);
    assert!(!is_event(&with_retention));
    let mut unnormalized = legacy.clone();
    unnormalized["properties"]["os_major"] = json!("15.1");
    assert!(!is_event(&unnormalized));
}

#[test]
fn os_majors_and_identifier_shapes_follow_the_patterns() {
    assert_eq!(normalize_os_major(" 15.6.1 "), "15");
    assert_eq!(normalize_os_major("024"), "24");
    assert_eq!(normalize_os_major("1234"), "unknown");
    assert_eq!(normalize_os_major("Darwin"), "unknown");
    assert_eq!(normalize_os_major(""), "unknown");
    assert!(event_id("123E4567-E89B-42D3-A456-426614174000"));
    assert!(!event_id("123e4567-e89b-02d3-a456-426614174000"));
    assert!(!event_id("123e4567-e89b-42d3-c456-426614174000"));
    assert!(!scoped_id("m1_short", "m1_"));
    assert!(!scoped_id(&format!("m1_{}", "a".repeat(65)), "m1_"));
    assert!(!scoped_id(&format!("m1_{}=", "a".repeat(43)), "m1_"));
    assert!(version("0.4.0-beta.1+build.7") && !version("-0.4") && !version(""));
    assert!(token("x64") && token("win32") && !token("arm 64") && !token(&"a".repeat(33)));
}
