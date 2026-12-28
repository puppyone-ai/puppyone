use super::*;
use std::{
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};
fn path(value: &str) -> RelativePath {
    RelativePath::new(Path::new(value)).unwrap()
}
fn paths(values: &[&str]) -> WatchEvent {
    WatchEvent::Changed(values.iter().map(|p| path(p)).collect())
}

#[test]
fn actual_typescript_event_parser_oracle_including_fragmented_unicode() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../fixtures/test-parity-oracle.json"
    ))
    .unwrap();
    for (index, case) in fixture["eventCases"].as_array().unwrap().iter().enumerate() {
        let frame = case["frame"].as_str().unwrap();
        for chunk in [1, 3, 17, frame.len()] {
            let mut parser = Parser::default();
            let mut events = Vec::new();
            let mut valid = true;
            for bytes in frame.as_bytes().chunks(chunk) {
                if parser
                    .feed(bytes, "one", &mut |paths| {
                        events.push(paths.map(|paths| {
                            paths
                                .iter()
                                .map(|p| p.as_path().to_str().unwrap().to_owned())
                                .collect::<Vec<_>>()
                        }));
                    })
                    .is_err()
                {
                    valid = false;
                    break;
                }
            }
            assert_eq!(
                valid,
                case["valid"].as_bool().unwrap(),
                "TS case {index}, chunk {chunk}"
            );
            assert_eq!(
                serde_json::json!(events),
                case["events"],
                "TS case {index}, chunk {chunk}"
            );
        }
    }
}

/// `cloudWorkspaceEvents.test.mjs`: "decodes split UTF-8 frames and
/// heartbeats without requiring Agent cursors", with its chunks verbatim.
#[test]
fn heartbeats_and_split_frames_decode_without_event_ids() {
    let mut parser = Parser::default();
    let mut events = Vec::new();
    for chunk in [
        ": keepalive\r\n\r\nevent: cha",
        "nge\ndata: {\"generation\":\"one\",\"reset\":true}\n\n",
    ] {
        parser
            .feed(chunk.as_bytes(), "one", &mut |p| events.push(p))
            .unwrap();
    }
    assert_eq!(events, vec![None]);
    // An `unavailable` the server does not call retryable is a decision
    // that ends the subscription, not an interruption to reconnect from.
    assert_eq!(
        parser.feed(
            b": keepalive\n\nevent: unavailable\ndata: {}\n\n",
            "one",
            &mut |p| events.push(p)
        ),
        Err(auth::Error::Http(409))
    );
    assert_eq!(events, vec![None]);
}

#[test]
fn scoped_changes_accept_legacy_and_current_wire_shapes_and_deduplicate_paths() {
    for legacy in [true, false] {
        let data = serde_json::json!({"generation":"one","reset":legacy,"paths":["docs/你好.md","b.md","docs/你好.md"]});
        let frame = format!("event: change\r\ndata: {data}\r\n\r\n");
        let mut events = Vec::new();
        let mut parser = Parser::default();
        for byte in frame.bytes() {
            parser
                .feed(&[byte], "one", &mut |p| events.push(p))
                .unwrap();
        }
        assert_eq!(events, vec![Some(vec![path("docs/你好.md"), path("b.md")])]);
    }
}

#[test]
fn invalid_path_hints_reset_everything_only_with_the_legacy_reset_flag() {
    use serde_json::json;
    for hints in [
        json!([]),
        json!(["docs/a.md", ""]),
        json!(["docs/../secret"]),
        json!(["./a.md"]),
        json!(["/etc/passwd"]),
        json!(["docs//a.md"]),
        json!(["docs\\a.md"]),
        json!(["a\0.md"]),
        json!([42]),
        json!(["a".repeat(4097)]),
        json!(["😀".repeat(2049)]),
        json!((0..257).map(|i| format!("{i}.md")).collect::<Vec<_>>()),
        json!(null),
    ] {
        for legacy in [true, false] {
            let frame = format!(
                "event: change\ndata: {}\n\n",
                json!({"generation":"one","reset":legacy,"paths":hints})
            );
            let mut events = Vec::new();
            let result = Parser::default().feed(frame.as_bytes(), "one", &mut |p| events.push(p));
            assert_eq!(result.is_ok(), legacy, "{hints}");
            assert_eq!(events, if legacy { vec![None] } else { vec![] });
        }
    }
}

#[test]
fn only_matching_documents_wake_and_coalescing_never_loses_an_unknown_scope() {
    let count = Arc::new(AtomicUsize::new(0));
    let slot = Arc::new(Mutex::new(None));
    let wake = count.clone();
    let sink = Sink {
        path: Some(path("docs/a.md")),
        slot: Arc::downgrade(&slot),
        notify: Arc::new(move || {
            wake.fetch_add(1, Ordering::SeqCst);
        }),
    };
    deliver(vec![sink.clone()], paths(&["other/a.md"]));
    assert!(slot.lock().unwrap().is_none());
    deliver(vec![sink.clone()], paths(&["docs"]));
    deliver(vec![sink.clone()], paths(&["docs/a.md"]));
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(matches!(&*slot.lock().unwrap(), Some(WatchEvent::Changed(p)) if p.len()==2));
    deliver(vec![sink.clone()], WatchEvent::Invalidated);
    deliver(vec![sink], paths(&["docs/a.md"]));
    assert!(matches!(
        &*slot.lock().unwrap(),
        Some(WatchEvent::Invalidated)
    ));
}

#[test]
fn too_many_coalesced_paths_fall_back_to_a_full_revalidation() {
    let many = WatchEvent::Changed((0..256).map(|i| path(&format!("{i}.md"))).collect());
    assert!(matches!(
        many.coalesce(paths(&["last.md"])),
        WatchEvent::Invalidated
    ));
}
