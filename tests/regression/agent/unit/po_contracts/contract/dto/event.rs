use super::*;
use crate::agent::contract::constants::AGENT_EVENT_TYPES;
use serde_json::json;

#[test]
fn event_kind_and_payload_cover_every_canonical_agent_event_type() {
    for &raw in AGENT_EVENT_TYPES {
        let kind = AgentEventKind::parse(raw)
            .unwrap_or_else(|| panic!("missing AgentEventKind variant for {raw}"));
        assert_eq!(kind.as_str(), raw);
        let serialized = serde_json::to_value(kind).unwrap();
        assert_eq!(serialized, Value::from(raw));
        let parsed: AgentEventKind = serde_json::from_value(serialized).unwrap();
        assert_eq!(parsed, kind);
        let payload = EventPayload::from_kind_and_value(kind, &json!({}));
        assert_eq!(payload.kind(), kind);
    }
    assert!(AgentEventKind::parse("unknown.event").is_none());
}

#[test]
fn agent_event_round_trips_canonical_envelope_and_decodes_typed_payloads() {
    let raw = json!({
        "schemaVersion": 1,
        "sequence": 7,
        "sessionId": "session-1",
        "runtimeId": "claude",
        "provider": "claude",
        "providerSessionId": "native-1",
        "turnId": "turn-1",
        "itemId": "item-1",
        "emittedAt": "2026-12-02T00:00:00.000Z",
        "type": "usage.updated",
        "payload": {
            "inputTokens": 100,
            "outputTokens": 25,
            "totalTokens": 125,
            "cost": 0.02,
        },
    });
    let event = AgentEvent::from_value(&raw).unwrap();
    assert_eq!(event.kind, AgentEventKind::UsageUpdated);
    assert_eq!(event.event_type(), "usage.updated");
    assert_eq!(event.sequence(), 7);
    assert_eq!(event.turn_id(), Some("turn-1"));
    assert_eq!(event.item_id(), Some("item-1"));
    assert_eq!(
        event.usage().unwrap().to_value(),
        json!({ "inputTokens": 100, "outputTokens": 25, "totalTokens": 125, "cost": 0.02 })
    );
    assert!(matches!(
        event.typed_payload(),
        EventPayload::UsageUpdated(_)
    ));
    assert_eq!(event.to_value(), raw);

    let unknown = json!({
        "schemaVersion": 1,
        "sequence": 8,
        "type": "not.a.real.event",
        "payload": {},
    });
    assert!(AgentEvent::from_value(&unknown).is_err());
}

#[test]
fn typed_payloads_extract_structured_fields_for_approvals_commands_and_connections() {
    let approval = EventPayload::from_kind_and_value(
        AgentEventKind::ApprovalRequested,
        &json!({
            "requestId": "req-1",
            "kind": "file-change",
            "title": "Write config",
            "proposedNetworkPolicyAmendments": [{ "host": "api.example.com" }],
        }),
    );
    match approval {
        EventPayload::ApprovalRequested(p) => {
            assert_eq!(p.request_id, "req-1");
            assert_eq!(p.display_kind(), "file-change");
            assert!(p.policy_change_requested);
        }
        other => panic!("unexpected payload: {other:?}"),
    }

    let cmd = EventPayload::from_kind_and_value(
        AgentEventKind::CommandOutputDelta,
        &json!({ "delta": "ok\n", "updateMode": "replace" }),
    );
    match cmd {
        EventPayload::CommandOutputDelta(p) => {
            assert_eq!(p.delta, "ok\n");
            assert!(p.is_replace());
        }
        other => panic!("unexpected payload: {other:?}"),
    }

    let conn = EventPayload::from_kind_and_value(
        AgentEventKind::ProviderConnectionUpdated,
        &json!({
            "scope": "transport",
            "state": "reconnecting",
            "message": "retrying",
            "attempt": 2,
            "maxRetries": 5,
        }),
    );
    match conn {
        EventPayload::ProviderConnectionUpdated(p) => {
            assert!(p.is_transport_scope());
            assert_eq!(p.state.as_deref(), Some("reconnecting"));
            assert_eq!(p.effective_max_attempts(), Some(&json!(5)));
        }
        other => panic!("unexpected payload: {other:?}"),
    }

    let adapter_event = NormalizedAdapterEvent::new(
        Some("native-1".into()),
        Some("turn-1".into()),
        None,
        EventPayload::TurnStarted(TurnStartedPayload {
            prompt: "Hi".into(),
            status: Some("running".into()),
            restored: true,
            ..Default::default()
        }),
    );
    let wire = adapter_event.to_value();
    let decoded = NormalizedAdapterEvent::from_value(&wire).unwrap();
    assert_eq!(decoded.kind, AgentEventKind::TurnStarted);
    assert_eq!(decoded.turn_id.as_deref(), Some("turn-1"));
    assert!(matches!(
        decoded.payload,
        EventPayload::TurnStarted(ref p) if p.prompt == "Hi" && p.restored
    ));
}
