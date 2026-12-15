use super::*;
use core::prelude::v1::test;
use std::collections::HashMap;
fn environment(provider: Option<&str>) -> HashMap<String, String> {
    let mut env = HashMap::from([
        (env::ENDPOINT.to_owned(), "/tmp/activity.sock".to_owned()),
        (env::TOKEN.to_owned(), "t".repeat(43)),
        (env::TERMINAL_SESSION_ID.to_owned(), "term-1".to_owned()),
    ]);
    if let Some(p) = provider {
        env.insert(env::PROVIDER.into(), p.into());
    }
    env
}
#[test]
fn a_hook_event_becomes_one_authenticated_frame() {
    let env = environment(None);
    let lookup = |k: &str| env.get(k).cloned();
    let args = ["bridge".into(), "--provider".into(), "claude".into()];
    let input = br#"{"hook_event_name":"PreToolUse","tool_name":"Read","tool_input":{"file_path":"a.rs"},"cwd":"/repo"}"#;
    let mut sent = None;
    assert!(forward(
        &lookup,
        &args,
        &input[..],
        "/",
        |endpoint, frame| {
            sent = Some((endpoint.to_owned(), frame.to_owned()));
            true
        }
    ));
    let (endpoint, frame) = sent.unwrap();
    assert_eq!(endpoint, "/tmp/activity.sock");
    assert!(frame.ends_with('\n'));
    let envelope = Envelope::parse(&serde_json::from_str(frame.trim_end()).unwrap()).unwrap();
    assert_eq!(envelope.provider_id, "claude");
    assert_eq!(envelope.terminal_session_id, "term-1");
    assert_eq!(envelope.payload.input["file_path"], "a.rs");
    // The session's provider wins over the command's argument.
    let env = environment(Some("codex"));
    let lookup = |k: &str| env.get(k).cloned();
    let mut provider = None;
    forward(&lookup, &args, &input[..], "/", |_, frame| {
        provider = Envelope::parse(&serde_json::from_str(frame.trim_end()).unwrap())
            .map(|e| e.provider_id);
        true
    });
    assert_eq!(provider.as_deref(), Some("codex"));
}
#[test]
fn outside_a_prepared_terminal_or_with_bad_input_nothing_is_sent() {
    let never = |_: &str, _: &str| -> bool { panic!("sent") };
    let empty = |_: &str| None;
    assert!(!forward(&empty, &[], &b"{}"[..], "/", never));
    let env = environment(None);
    let lookup = |k: &str| env.get(k).cloned();
    // No provider at all.
    assert!(!forward(
        &lookup,
        &[],
        &b"{\"event\":\"x\"}"[..],
        "/",
        never
    ));
    let args = ["--provider".into(), "Bad Id".into()];
    assert!(!forward(
        &lookup,
        &args,
        &b"{\"event\":\"x\"}"[..],
        "/",
        never
    ));
    let args = ["--provider".into(), "codex".into()];
    assert!(!forward(&lookup, &args, &b"not json"[..], "/", never));
    assert!(!forward(&lookup, &args, &b""[..], "/", never));
    let huge = vec![b' '; limits::FRAME_BYTES * 4 + 1];
    assert!(!forward(&lookup, &args, &huge[..], "/", never));
}
