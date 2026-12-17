use super::super::*;
use std::io::{Read, Write};

/// Serve one streamed chat reply per request, returning the request bodies.
fn serve(replies: Vec<&'static str>) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!(
        "http://127.0.0.1:{}/v1",
        listener.local_addr().unwrap().port()
    );
    let server = std::thread::spawn(move || {
        let mut bodies = vec![];
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![];
            let mut buffer = [0u8; 4096];
            loop {
                let n = stream.read(&mut buffer).unwrap();
                request.extend_from_slice(&buffer[..n]);
                let text = String::from_utf8_lossy(&request).to_string();
                if let Some(split) = text.find("\r\n\r\n") {
                    let length = text[..split]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if request.len() >= split + 4 + length {
                        bodies.push(text[split + 4..].to_owned());
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                )
                .unwrap();
        }
        bodies
    });
    (endpoint, server)
}

fn connection(endpoint: String) -> configuration::ModelConnection {
    configuration::ModelConnection {
        id: uuid::Uuid::new_v4().to_string(),
        name: "Local".into(),
        endpoint,
        model: "qwen3".into(),
        ..Default::default()
    }
}

fn run(connection: &configuration::ModelConnection) -> Result<(), String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(verify(
            connection,
            &crate::agent::model_connections::NoComputeAccount,
        ))
}

#[test]
fn a_model_passes_after_calling_the_check_tool_and_replying() {
    let (endpoint, server) = serve(vec![
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"puppyone_connection_check\",\"arguments\":\"{\\\"token\\\":\\\"puppyone-model-check\\\"}\"}}]}}]}\ndata: [DONE]\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Done.\"}}]}\ndata: [DONE]\n",
    ]);
    run(&connection(endpoint)).unwrap();
    let bodies = server.join().unwrap();
    assert!(bodies[0].contains("puppyone_connection_check"));
    let second: serde_json::Value = serde_json::from_str(&bodies[1]).unwrap();
    let messages = second["messages"].as_array().unwrap();
    assert_eq!(messages.last().unwrap()["role"], "tool");
    assert_eq!(messages.last().unwrap()["tool_call_id"], "c1");
}

#[test]
fn a_model_that_answers_without_the_tool_fails_verification() {
    let (endpoint, server) = serve(vec![
        "data: {\"choices\":[{\"delta\":{\"content\":\"puppyone-model-check\"}}]}\ndata: [DONE]\n",
    ]);
    assert_eq!(
        run(&connection(endpoint)).unwrap_err(),
        "VERIFICATION_FAILED"
    );
    assert_eq!(server.join().unwrap().len(), 1);
}
