use super::*;
use crate::agent::contract::dto::EventPayload;
use core::prelude::v1::test;
use serde_json::json;
use std::cell::RefCell;

#[test]
fn round_trips_adapter_capabilities_and_typed_callbacks() {
    for cap in [
        AdapterCapability::BootstrapSession,
        AdapterCapability::SteerTurn,
        AdapterCapability::ResolveApproval,
        AdapterCapability::ResolveQuestion,
        AdapterCapability::ForkSession,
        AdapterCapability::CompactSession,
        AdapterCapability::ArchiveNativeSession,
        AdapterCapability::DeleteNativeSession,
        AdapterCapability::ReferenceMentionDelivery,
    ] {
        assert_eq!(AdapterCapability::parse(cap.as_str()), Some(cap));
    }
    assert_eq!(
        ReferenceMentionDelivery::parse(ReferenceMentionDelivery::Path.as_str()),
        Some(ReferenceMentionDelivery::Path)
    );
    assert_eq!(
        ReferenceMentionDelivery::parse(ReferenceMentionDelivery::Resource.as_str()),
        Some(ReferenceMentionDelivery::Resource)
    );

    let seen_events = Rc::new(RefCell::new(Vec::new()));
    let seen_exits = Rc::new(RefCell::new(Vec::new()));
    let seen_persisted = Rc::new(RefCell::new(Vec::new()));
    let opts = AdapterOptions::with_typed_callbacks(
        json!({}),
        "/repo".into(),
        {
            let sink = seen_events.clone();
            Rc::new(move |msg| sink.borrow_mut().push(msg))
        },
        {
            let sink = seen_exits.clone();
            Rc::new(move |info| sink.borrow_mut().push(info))
        },
        Some({
            let sink = seen_persisted.clone();
            Rc::new(move |id| sink.borrow_mut().push(id))
        }),
    );

    (opts.on_event)(json!({
        "type": "assistant.delta",
        "providerSessionId": "s-1",
        "turnId": "t-1",
        "itemId": "m-1",
        "payload": { "delta": "hi" }
    }));
    (opts.on_event)(json!({ "type": "unknown.custom.event" }));
    (opts.on_exit)(json!({ "expected": false, "diagnostics": "segfault" }));
    opts.on_session_persisted.as_ref().unwrap()(json!({
        "providerSessionId": "s-1",
        "sourceScopeId": "default"
    }));

    let events = seen_events.borrow();
    assert!(matches!(
        &events[0],
        AdapterEventMessage::Typed(ev)
            if matches!(&ev.payload, EventPayload::AssistantDelta(p) if p.delta == "hi")
    ));
    assert!(matches!(&events[1], AdapterEventMessage::RawInvalid(_)));
    assert_eq!(seen_exits.borrow()[0].diagnostic_text(), "segfault");
    assert!(!seen_exits.borrow()[0].expected);
    assert_eq!(
        seen_persisted.borrow()[0].provider_session_id.as_deref(),
        Some("s-1")
    );
}
