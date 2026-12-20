use super::*;
use core::prelude::v1::test;

/// Cloud's opt-in managed AI contract consumes exactly what this client serializes.
#[test]
fn managed_cloud_wire_contract() {
    let tools = json!([{"type":"function","function":{"name":"read","description":"Read a fixture",
        "parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}}]);
    let mut cases = vec![];
    for field in [
        "plain",
        "reasoning",
        "reasoning_content",
        "reasoning_details",
    ] {
        for tool in [false, true] {
            let mut messages = vec![json!({"role":"user","content":"Read the fixture."})];
            let mut delta = if tool {
                json!({"tool_calls":[{"id":"call-read","index":0,"type":"function",
                    "function":{"name":"read","arguments":"{\"path\":\"fixture.txt\"}"}}]})
            } else {
                json!({"content":"Ready."})
            };
            if field == "reasoning_details" {
                delta[field] = json!([{"type":"reasoning.text","text":"Fixture.","index":0,"format":"unknown"}]);
            } else if field != "plain" {
                delta[field] = json!("Fixture.");
            }
            let chunk = json!({"choices":[{"delta":delta}]});
            let stream = format!("data: {chunk}\n\ndata: [DONE]\n\n");
            let mut parser = Parser::default();
            assert!(parser.feed(stream.as_bytes(), &mut |_, _| {}).unwrap());
            let reply = parser.finish().unwrap().message();
            for round in 1..=2 {
                let body = completion_body("test/model", &messages, tools.clone());
                cases.push(json!({"field":field,"tool":tool,"round":round,"body":body}));
                if round == 1 {
                    messages.push(reply.clone());
                    messages.push(if tool {
                        json!({"role":"tool","tool_call_id":"call-read","content":"OK"})
                    } else {
                        json!({"role":"user","content":"Continue."})
                    });
                }
            }
        }
    }
    assert_eq!(cases.len(), 16);
    if let Ok(encoded) = std::env::var("PUPPYONE_TEST_AI_REFUSAL") {
        let value = serde_json::from_str(&encoded).unwrap();
        let error = crate::cloud::auth::completion_refusal(422, &value, None);
        assert!(managed_refusal(error).contains("request is not valid"));
        println!("PUPPYONE_WIRE={}", json!(cases));
    }
}

#[test]
fn the_stream_parser_assembles_text_and_tool_calls_across_chunks() {
    let mut parser = Parser::default();
    let mut deltas = vec![];
    let mut sink = |kind: &str, text: &str| deltas.push((kind.to_owned(), text.to_owned()));
    let events = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"lo\",\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"read\",\"arguments\":\"{}\"}}]}}]}\n",
        "data: [DONE]\n"
    );
    let (a, b) = events.split_at(30);
    assert!(!parser.feed(a.as_bytes(), &mut sink).unwrap());
    assert!(parser.feed(b.as_bytes(), &mut sink).unwrap());
    let completion = parser.finish().unwrap();
    assert_eq!(completion.text, "Hello");
    assert_eq!(completion.calls.len(), 1);
    assert_eq!(deltas.len(), 2);
    // No receipt: nothing is assumed.
    assert!(Parser::default().finish().is_err());
}

/// `managedConnection.test.mjs` #17 (`returns a readable local protocol
/// error for invalid input`, the oversized body): a managed request
/// over 512 KiB is answered here with its reference, before any
/// account or network is asked.
#[test]
fn an_oversized_managed_request_is_refused_before_it_is_sent() {
    struct Asked(std::sync::atomic::AtomicBool);
    impl crate::agent::model_connections::ComputeAccount for Asked {
        fn current(
            &self,
        ) -> Option<(
            std::sync::Arc<crate::cloud::auth::Broker>,
            crate::cloud::auth::model::Binding,
        )> {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            None
        }
    }
    let asked = Asked(Default::default());
    let body = json!({"model": "test/model", "messages": [{"role": "user", "content": "x".repeat(524_289)}]});
    let error =
        futures_util::FutureExt::now_or_never(complete_managed(&asked, body, None, |_, _| {}))
            .unwrap()
            .err()
            .unwrap();
    let reference = error
        .strip_prefix("This conversation is too large. Start a new conversation. Reference: ")
        .unwrap();
    assert!(uuid::Uuid::parse_str(reference).is_ok(), "{error}");
    assert!(
        !asked.0.load(std::sync::atomic::Ordering::SeqCst),
        "nothing asked"
    );
    // Within the limit, the account is asked.
    let small = json!({"model": "test/model", "messages": []});
    let _ = futures_util::FutureExt::now_or_never(complete_managed(&asked, small, None, |_, _| {}));
    assert!(asked.0.load(std::sync::atomic::Ordering::SeqCst));
}

/// #15 at the model client: the reviewed refusal reads as words with
/// its reference; prose and unknown codes never surface.
#[test]
fn a_reviewed_refusal_reads_as_words_with_its_reference() {
    use crate::cloud::auth::{
        Error,
        model::{Diagnostic, RequestId},
    };
    let refused = |code, reference: Option<&str>| {
        managed_refusal(Error::Response(
            422,
            Some(code),
            Diagnostic {
                retryable: None,
                request_id: reference.and_then(RequestId::parse),
                stage: None,
            },
        ))
    };
    assert_eq!(
        refused("ai_request_invalid", Some("reference-123")),
        "The Agent request is not valid. Reference: reference-123"
    );
    assert_eq!(
        refused("ai_model_unavailable", None),
        "Select an available Agent model."
    );
    assert_eq!(
        refused("ai_usage_pending", Some("r-1")),
        "PuppyOne compute could not answer the request. Reference: r-1"
    );
    // HTTP 402 with an explicit `ai_*` code (such as `ai_balance_insufficient`)
    // must surface the reviewed AI message and reference, never the generic 402 fallback.
    assert_eq!(
        managed_refusal(Error::Response(
            402,
            Some("ai_balance_insufficient"),
            Diagnostic {
                retryable: None,
                request_id: RequestId::parse("ref-402"),
                stage: None,
            },
        )),
        "Add credit to use this model. Reference: ref-402"
    );
    assert_eq!(
        managed_refusal(Error::Unavailable),
        "PuppyOne compute did not complete the request; it was not replayed"
    );
}

/// `redacts split provider echoes before native persistence, preserving
/// Unicode`: one byte at a time, the key never reaches the parser.
#[test]
fn an_echoed_key_is_redacted_even_one_byte_at_a_time() {
    let text = "data: {\"choices\":[{\"delta\":{\"content\":\"中文😀 synthetic-private-key done\"}}]}\n\ndata: [DONE]\n";
    let mut redactor = Redactor::new(Some("synthetic-private-key"));
    let mut out = Vec::new();
    for byte in text.as_bytes() {
        out.extend(redactor.feed(std::slice::from_ref(byte)));
    }
    out.extend(redactor.finish());
    assert_eq!(
        String::from_utf8(out.clone()).unwrap(),
        text.replace("synthetic-private-key", "[redacted]")
    );
    let mut parser = Parser::default();
    let mut shown = String::new();
    let mut sink = |_: &str, text: &str| shown.push_str(text);
    assert!(parser.feed(&out, &mut sink).unwrap());
    assert_eq!(shown, "中文😀 [redacted] done");
    assert_eq!(parser.finish().unwrap().text, "中文😀 [redacted] done");
    // Without a key the stream passes through untouched.
    assert_eq!(Redactor::new(None).feed(b"abc"), b"abc");
}

#[test]
fn parser_ignores_null_error_surfaces_stream_error_and_parses_reasoning_dialects() {
    let mut parser = Parser::default();
    let mut deltas = vec![];
    let mut sink = |kind: &str, text: &str| deltas.push((kind.to_owned(), text.to_owned()));
    let events = concat!(
        "data: {\"error\":null,\"choices\":[{\"delta\":{\"reasoning\":\"step 1 \"}}]}\n",
        "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"id\":\"r1\",\"index\":0,\"text\":\"step 2\"}]}}]}\n",
        "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"id\":\"r1\",\"index\":0,\"text\":\" done\",\"signature\":\"sig1\"}]}}]}\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Answer\"}}]}\n",
        "data: [DONE]\n"
    );
    assert!(parser.feed(events.as_bytes(), &mut sink).unwrap());
    let completion = parser.finish().unwrap();
    assert_eq!(completion.text, "Answer");
    assert_eq!(completion.reasoning, "step 1 step 2 done");
    let details = completion.reasoning_details.as_ref().unwrap();
    assert_eq!(details.len(), 1);
    assert_eq!(details[0]["text"], "step 2 done");
    assert_eq!(details[0]["signature"], "sig1");
    assert_eq!(
        completion.message()["reasoning_details"][0]["signature"],
        "sig1"
    );

    let mut err_parser = Parser::default();
    let err = err_parser
        .feed(
            b"data: {\"error\":{\"code\":\"ai_usage_pending\",\"message\":\"interrupted\"}}\n",
            &mut |_, _| {},
        )
        .unwrap_err();
    assert!(
        err.contains("interrupted") || err.contains("reconciled"),
        "{err}"
    );
}
