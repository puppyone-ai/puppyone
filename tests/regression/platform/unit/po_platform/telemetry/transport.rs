use super::*;
use core::prelude::v1::test;

#[test]
fn only_a_versioned_batch_goes_to_a_pinned_https_endpoint() {
    let event = contract::daily_active(&contract::EventInput {
        activity_day: "2026-08-27",
        anonymous_id: "m1_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        app_version: "0.3.10",
        architecture: "arm64",
        event_id: "123e4567-e89b-42d3-a456-426614174000",
        os_major: "15",
        platform: "darwin",
        retention_id: Some("r1_ccccccccccccccccccccccccccccccccccccccccccc"),
    })
    .unwrap();
    let sent = chrono::DateTime::parse_from_rfc3339("2026-08-27T08:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let body: serde_json::Value =
        serde_json::from_slice(&body(std::slice::from_ref(&event), sent)).unwrap();
    assert_eq!(
        body,
        serde_json::json!({
            "schema_version": 2,
            "sent_at": "2026-08-27T08:00:00.000Z",
            "events": [serde_json::to_value(&event).unwrap()],
        })
    );
    assert!(normalize_endpoint(contract::INGEST_URL).is_ok());
    assert!(Http::new(contract::INGEST_URL).is_ok());
    let https = |e: &str| normalize_endpoint(e).unwrap_err();
    assert!(https("http://telemetry.puppyone.ai/events").contains("HTTPS"));
    assert!(https("https://token@example.com/events").contains("credentials"));
    assert!(https("https://example.com/events?secret=1").contains("query"));
    assert!(https("https://example.com/events#x").contains("fragment"));
    // Retries: network, 408, 425, 429 and 5xx; other answers drop the batch.
    assert!([408, 425, 429, 500, 503].into_iter().all(retryable));
    assert!(![400, 401, 403, 404, 413, 422].into_iter().any(retryable));
    // An invalid batch never reaches the network.
    let http = Http::new(contract::INGEST_URL).unwrap();
    assert!(!http.send(&[]).unwrap_err().retryable);
    let mut tampered = event;
    tampered.properties.os_major = "15.6".into();
    assert_eq!(
        http.send(&[tampered]).unwrap_err(),
        SendError {
            status: None,
            retryable: false
        }
    );
}
