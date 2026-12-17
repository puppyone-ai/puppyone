use super::*;
use crate::agent::model_connections::{NoComputeAccount, configuration::Auth};
use std::io::{Read, Write};

fn conn(id: &str, model: &str, managed: bool, endpoint: &str) -> ModelConnection {
    ModelConnection {
        id: id.into(),
        name: id.into(),
        endpoint: endpoint.into(),
        model: model.into(),
        auth: Auth::None,
        managed,
        ..ModelConnection::default()
    }
}

#[test]
fn select_title_model_prefers_same_connection_fast_then_managed_fast_then_fallback() {
    let byok_id = "11111111-1111-4111-8111-111111111111";
    let managed_id = "22222222-2222-4222-8222-222222222222";
    let connections = vec![
        conn(byok_id, "claude-sonnet-4-5", false, "http://127.0.0.1:1/v1"),
        conn(byok_id, "claude-haiku-4-5", false, "http://127.0.0.1:1/v1"),
        conn(managed_id, "gpt-5.4", true, "https://api.example/v1"),
        conn(managed_id, "gpt-5-mini", true, "https://api.example/v1"),
    ];

    // Built-in Agent using `mc_<byok_id>/claude-sonnet-4-5` picks the fast tier on that same connection.
    let same_conn_fast = select_title_model(
        &connections,
        Some(&format!("mc_{byok_id}/claude-sonnet-4-5")),
    )
    .unwrap();
    assert_eq!(same_conn_fast.id, byok_id);
    assert_eq!(same_conn_fast.model, "claude-haiku-4-5");

    // External runtime (no preferred route) picks managed fast model first.
    let external = select_title_model(&connections, None).unwrap();
    assert!(external.managed);
    assert_eq!(external.model, "gpt-5-mini");

    // Only heavy BYOK model available -> falls back cleanly to it.
    let single = vec![conn(
        "33333333-3333-4333-8333-333333333333",
        "deepseek-r1",
        false,
        "http://127.0.0.1:1/v1",
    )];
    assert_eq!(
        select_title_model(&single, None).unwrap().model,
        "deepseek-r1"
    );

    // No ready connections -> None.
    assert!(select_title_model(&[], None).is_none());
}

#[test]
fn summarize_with_connection_parses_sse_and_sanitizes_generated_title() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&request);
            if let Some(split) = text.find("\r\n\r\n") {
                let content_len = text[..split]
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if request.len() >= split + 4 + content_len {
                    break;
                }
            }
        }
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"<think>ok</think>\\n标题：「\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"修复深色输入框背景」\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{sse}",
            sse.len()
        );
        stream.write_all(response.as_bytes()).unwrap();
        stream.flush().unwrap();
    });

    let connection = conn(
        &uuid::Uuid::new_v4().to_string(),
        "qwen2.5-7b",
        false,
        &endpoint,
    );
    connection
        .validate()
        .expect("test connection must validate");
    let input = TitleSummaryInput::from_turns(
        "puppyone-agent",
        "PuppyOne Agent",
        None,
        &[(
            "深色模式下输入框底色太暗了".into(),
            "我调整了 agent_theme.rs 里的 composer_surface".into(),
        )],
    );
    let messages = build_title_prompt(&input);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let title = rt.block_on(summarize_with_connection(
        &connection,
        &NoComputeAccount,
        &messages,
        "PuppyOne Agent",
        Duration::from_secs(5),
    ));
    assert_eq!(title.as_deref(), Some("修复深色输入框背景"));
    server.join().unwrap();
}
