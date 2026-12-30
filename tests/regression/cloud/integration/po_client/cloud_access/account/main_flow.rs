use super::*;
use crate::cloud_access::{account as auth, account::model::Error as AuthError};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

const TEST_GENERATION: &str = "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859";

#[derive(Default)]
struct MockCloudState {
    projects: BTreeMap<String, (String, String)>, // id -> (name, org_id)
    by_op: BTreeMap<String, String>,              // idempotency_key -> id
    woken: BTreeMap<String, bool>,
    files: BTreeMap<String, BTreeMap<String, Vec<u8>>>, // project_id -> (path -> bytes)
    deleted: Vec<String>,
    revoked: bool,
    fail_save_once: bool,
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn mock_cloud_broker(state: Arc<Mutex<MockCloudState>>) -> (Arc<Broker>, Binding) {
    let responder: auth::Responder = Arc::new(move |req| {
        let mut st = state.lock().unwrap();
        let path = req.path.as_str();
        let method = &req.method;

        if *method == reqwest::Method::GET && path == "/organizations/" {
            return Ok(json!({
                "code": 0,
                "data": [{
                    "id": "org-personal",
                    "name": "Personal",
                    "is_default": true,
                    "can_create_projects": true
                }]
            }));
        }

        if *method == reqwest::Method::POST && path == "/projects/" {
            let body = req.body.as_ref().expect("create project body");
            let name = body["name"].as_str().unwrap().to_owned();
            let org_id = body["org_id"].as_str().unwrap().to_owned();
            let id = if let Some(op) = req.idempotency_key.as_ref() {
                if let Some(existing) = st.by_op.get(op) {
                    existing.clone()
                } else {
                    let new_id = format!("proj-{}", st.projects.len() + 1);
                    st.by_op.insert(op.clone(), new_id.clone());
                    st.projects
                        .insert(new_id.clone(), (name.clone(), org_id.clone()));
                    st.files.entry(new_id.clone()).or_default();
                    new_id
                }
            } else {
                let new_id = format!("proj-{}", st.projects.len() + 1);
                st.projects
                    .insert(new_id.clone(), (name.clone(), org_id.clone()));
                st.files.entry(new_id.clone()).or_default();
                new_id
            };
            return Ok(json!({
                "code": 0,
                "data": { "id": id, "name": name, "org_id": org_id }
            }));
        }

        if *method == reqwest::Method::GET && path == "/projects/" {
            let items: Vec<Value> = st
                .projects
                .iter()
                .map(|(id, (name, org_id))| {
                    json!({
                        "id": id,
                        "name": name,
                        "org_id": org_id,
                        "updated_at": "2026-12-11T00:00:00Z",
                        "capabilities": ["project.delete"]
                    })
                })
                .collect();
            return Ok(json!({ "code": 0, "data": items }));
        }

        if *method == reqwest::Method::DELETE
            && path == "/hosts/devices/aaaaaaaa-1111-4111-8111-111111111111"
        {
            assert!(st.deleted.is_empty());
            st.revoked = true;
            return Ok(json!({"revoked": true}));
        }
        if let Some(rest) = path.strip_prefix("/projects/") {
            let mut parts = rest.splitn(2, '/');
            let project_id = parts.next().unwrap().to_owned();
            let tail = parts.next().unwrap_or("");

            if tail == "agent-compute" && *method == reqwest::Method::GET {
                return Ok(json!({"personal_agent": {
                    "project_id": project_id, "workbench_kind": "project_host",
                    "host_device_id": "aaaaaaaa-1111-4111-8111-111111111111"
                }}));
            }

            if *method == reqwest::Method::DELETE && tail.is_empty() {
                assert!(
                    st.revoked,
                    "revoke the test device before deleting its project"
                );
                st.projects
                    .remove(&project_id)
                    .ok_or(AuthError::Http(404))?;
                st.files.remove(&project_id);
                st.deleted.push(project_id.clone());
                return Ok(json!({ "code": 0, "data": {
                    "project_id": project_id,
                    "deletion_job_id": "job-1",
                    "status": "completed"
                }}));
            }

            if tail == "repository-context" && *method == reqwest::Method::POST {
                let (name, _) = st
                    .projects
                    .get(&project_id)
                    .cloned()
                    .ok_or(AuthError::Http(404))?;
                return Ok(json!({
                    "code": 0,
                    "data": {
                        "target": { "kind": "project_root", "project_id": project_id },
                        "project": {
                            "id": project_id,
                            "name": name,
                            "capabilities": ["content.read", "content.write"]
                        },
                        "scope_path": null
                    }
                }));
            }

            if tail == "workbench" && *method == reqwest::Method::GET {
                let running = *st.woken.get(&project_id).unwrap_or(&false);
                return Ok(json!({
                    "workspace": {
                        "id": format!("ws-{project_id}"),
                        "project_id": project_id,
                        "generation": TEST_GENERATION,
                        "state": if running { "running" } else { "paused" },
                        "operation": null
                    }
                }));
            }

            if tail == "workbench" && *method == reqwest::Method::POST {
                st.woken.insert(project_id.clone(), true);
                return Ok(json!({
                    "id": format!("ws-{project_id}"),
                    "project_id": project_id,
                    "generation": TEST_GENERATION,
                    "state": "running",
                    "operation": null
                }));
            }

            if tail == "workbench/files" && *method == reqwest::Method::GET {
                let entries: Vec<Value> = st
                    .files
                    .get(&project_id)
                    .into_iter()
                    .flat_map(|m| m.iter())
                    .map(|(name, bytes)| {
                        json!({
                            "name": name,
                            "kind": "file",
                            "size": bytes.len() as u64,
                            "mtime_ms": 1_765_411_200_000_i64
                        })
                    })
                    .collect();
                return Ok(json!({ "entries": entries }));
            }

            if tail == "workbench/files" && *method == reqwest::Method::POST {
                let body = req.body.as_ref().expect("change body");
                let action = body["action"].as_str().unwrap();
                let rel = body["path"].as_str().unwrap().to_owned();
                if action == "create_file" {
                    st.files
                        .entry(project_id)
                        .or_default()
                        .entry(rel)
                        .or_default();
                }
                return Ok(json!({}));
            }

            if tail == "workbench/file" && *method == reqwest::Method::GET {
                let rel = req
                    .query
                    .iter()
                    .find(|(k, _)| k == "path")
                    .map(|(_, v)| v.clone())
                    .expect("file path query");
                let bytes = st
                    .files
                    .get(&project_id)
                    .and_then(|m| m.get(&rel))
                    .cloned()
                    .ok_or(AuthError::Http(404))?;
                let name = Path::new(&rel)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&rel);
                return Ok(json!({
                    "name": name,
                    "kind": "file",
                    "size": bytes.len() as u64,
                    "revision": sha256_hex(&bytes),
                    "content_base64": STANDARD.encode(&bytes)
                }));
            }

            if tail == "workbench/file" && *method == reqwest::Method::PUT {
                if st.fail_save_once {
                    st.fail_save_once = false;
                    return Err(AuthError::Http(500));
                }
                let body = req.body.as_ref().expect("write body");
                let rel = body["path"].as_str().unwrap().to_owned();
                let bytes = STANDARD
                    .decode(body["content_base64"].as_str().unwrap())
                    .unwrap();
                let rev = sha256_hex(&bytes);
                let len = bytes.len() as u64;
                st.files.entry(project_id).or_default().insert(rel, bytes);
                return Ok(json!({ "revision": rev, "size": len }));
            }
        }

        panic!("unexpected Cloud request in main-flow test: {method} {path}");
    });
    let (broker, _browser) = auth::responding_account_fixture(responder);
    let binding = broker.signed_in_binding().expect("fixture signed in");
    (broker, binding)
}

#[test]
fn cloud_main_flow_creates_opens_writes_reads_and_deletes_project() {
    let state = Arc::new(Mutex::new(MockCloudState::default()));
    let (broker, binding) = mock_cloud_broker(state.clone());

    let receipt = run_cloud_main_flow(broker, binding);
    assert_eq!(receipt.space_id, "org-personal");
    assert!(receipt.written_path.starts_with("cloud-main-flow-"));
    assert!(receipt.phases.contains(&Phase::Files));

    let st = state.lock().unwrap();
    assert!(
        st.projects.is_empty(),
        "project must be removed on completion"
    );
    assert!(st.revoked);
    assert_eq!(st.deleted, vec![receipt.project_id]);
}

#[test]
fn cloud_main_flow_still_deletes_project_when_write_fails() {
    let state = Arc::new(Mutex::new(MockCloudState {
        fail_save_once: true,
        ..Default::default()
    }));
    let (broker, binding) = mock_cloud_broker(state.clone());

    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_cloud_main_flow(broker, binding);
    }));
    assert!(panicked.is_err(), "write failure must fail the test");

    let st = state.lock().unwrap();
    assert!(
        !st.fail_save_once,
        "the failure must have happened at the file-write step"
    );
    assert_eq!(st.woken.get("proj-1"), Some(&true));
    assert!(
        st.projects.is_empty(),
        "cleanup must delete the project even when write fails"
    );
    assert!(st.revoked);
    assert_eq!(st.deleted.len(), 1);
}
