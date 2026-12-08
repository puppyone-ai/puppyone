//! The hosted Agent's port over a scripted Cloud: the shared conformance
//! suite, and a refused prompt handed back to the composer.
use super::{CloudHostedSessionPort, Hub};
use crate::agent::contract::session_port::conformance::{Fixture, check_port};
use crate::agent::contract::session_port::{AgentSessionPort, InputPart, SubmitTurn};
use crate::cloud::auth::Cancellation;
use crate::cloud::auth::model::ApiRequest;
use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PROJECT: &str = "project-c";
const SESSION: &str = "session-c";

/// A Cloud whose hosted Agent answers each prompt at once, except one
/// containing `endless`, which runs until it is stopped, and one containing
/// `refuse`, which it turns down.
#[derive(Default)]
struct ScriptedCloud {
    runs: Mutex<HashMap<String, Value>>,
}

impl ScriptedCloud {
    fn not_found() -> Error {
        Error {
            status: Some(404),
            code: None,
            request_id: None,
            unknown: false,
            message: "HTTP 404".into(),
        }
    }

    fn run(&self, id: &str) -> Result<Value, Error> {
        self.runs
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(Self::not_found)
    }
}

impl Transport for ScriptedCloud {
    fn request(&self, request: ApiRequest) -> Result<Value, Error> {
        let path = request.path.as_str();
        let method = request.method.as_str();
        let body = request.body.unwrap_or_default();
        match (method, path) {
            ("POST", "/agents/runs") => {
                let request_id = body["request_id"].as_str().unwrap_or_default().to_owned();
                let mut runs = self.runs.lock().unwrap();
                if let Some(run) = runs.values().find(|r| r["request_id"] == request_id) {
                    return Ok(run.clone());
                }
                let prompt = body["prompt"].as_str().unwrap_or_default().to_owned();
                if prompt.contains("refuse") {
                    return Err(Error {
                        status: Some(403),
                        message: "HTTP 403".into(),
                        ..Self::not_found()
                    });
                }
                let endless = prompt.contains("endless");
                let id = format!("run-{}", runs.len() + 1);
                let run = json!({
                    "id": id, "project_id": PROJECT, "workbench_id": body["workbench_id"],
                    "agent_id": "agent-c", "session_id": SESSION, "request_id": request_id,
                    "prompt": prompt, "state": if endless { "running" } else { "succeeded" },
                    "sequence": 1,
                    "snapshot": {"text": if endless { "Working".to_owned() } else { format!("Answer to {prompt}") }},
                    "created_at": "2026-12-08T00:00:00Z", "updated_at": "2026-12-08T00:00:00Z",
                });
                runs.insert(id, run.clone());
                Ok(run)
            }
            ("GET", _) if path.starts_with("/agents/requests/") => {
                let request_id = path.rsplit('/').next().unwrap_or_default();
                self.runs
                    .lock()
                    .unwrap()
                    .values()
                    .find(|r| r["request_id"] == request_id)
                    .cloned()
                    .ok_or_else(Self::not_found)
            }
            ("POST", _) if path.ends_with("/stop") => {
                let id = path
                    .trim_start_matches("/agents/runs/")
                    .trim_end_matches("/stop");
                let mut runs = self.runs.lock().unwrap();
                let run = runs.get_mut(id).ok_or_else(Self::not_found)?;
                run["state"] = json!("stopped");
                run["stop_requested"] = json!(true);
                run["sequence"] = json!(run["sequence"].as_u64().unwrap_or(1) + 1);
                Ok(run.clone())
            }
            ("GET", _) if path.starts_with("/agents/sessions/") && path.ends_with("/runs") => {
                Ok(json!(
                    self.runs
                        .lock()
                        .unwrap()
                        .values()
                        .cloned()
                        .collect::<Vec<_>>()
                ))
            }
            ("GET", _) if path.starts_with("/agents/runs/") => {
                self.run(path.trim_start_matches("/agents/runs/"))
            }
            ("GET", "/agents/sessions") | ("GET", "/access/surfaces") => Ok(json!([])),
            ("GET", _) if path.ends_with("/access/surfaces") => Ok(json!([])),
            _ => Ok(json!({})),
        }
    }

    fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
        std::thread::sleep(Duration::from_millis(10));
        Ok(Vec::new())
    }
}

fn hosted_port(dir: &tempfile::TempDir) -> CloudHostedSessionPort {
    let hub = Hub::new(
        Client::new(
            Arc::new(ScriptedCloud::default()),
            PROJECT.into(),
            "wb-c".into(),
        ),
        format!("puppyone-cloud://api/user-c/{PROJECT}/root/"),
        dir.path().to_path_buf(),
        Box::new(|| {}),
    );
    CloudHostedSessionPort::new(hub, "conformance-tab", None, false).expect("a hosted chat")
}

#[test]
fn the_hosted_port_passes_the_conformance_suite() {
    let dirs: Arc<Mutex<Vec<tempfile::TempDir>>> = Arc::default();
    let kept = dirs.clone();
    check_port(&Fixture {
        name: "cloud hosted",
        make: Box::new(move || {
            let dir = tempfile::tempdir().unwrap();
            let port = hosted_port(&dir);
            kept.lock().unwrap().push(dir);
            Arc::new(port) as Arc<dyn AgentSessionPort>
        }),
        quick_prompt: "Hello",
        endless_prompt: "endless work",
    });
    drop(dirs);
}

/// The chat empties its composer as a prompt goes out; when the Cloud turns
/// the prompt down, the port hands it back as a draft the chat takes once.
#[test]
fn a_refused_prompt_comes_back_to_the_composer() {
    let dir = tempfile::tempdir().unwrap();
    let port = hosted_port(&dir);
    assert_eq!(port.status(None).draft_override, None);
    port.sync_draft("", &[]);
    port.submit(SubmitTurn {
        request_id: "req-refused".into(),
        parts: vec![InputPart::Text {
            text: "please refuse this".into(),
        }],
        ..Default::default()
    })
    .expect("the turn goes out");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let handed_back = loop {
        if let Some(draft) = port.status(None).draft_override {
            break draft;
        }
        assert!(std::time::Instant::now() < deadline, "the prompt came back");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(handed_back.text, "please refuse this");
    assert_eq!(handed_back.revision, 1);
    assert_eq!(
        port.status(None).draft_override.map(|d| d.revision),
        Some(1),
        "one hand-back is one revision, however often the status is read"
    );
}
