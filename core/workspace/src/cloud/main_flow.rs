//! Shared Cloud main-flow harness for `cloud::e2e_live_tests` and loopback
//! verification: sign-in -> create project -> open Cloud Computer -> write file
//! & read back -> delete project (with guaranteed cleanup on panic).
use crate::{
    cloud::auth::{Broker, Cancellation, model::Binding},
    workspace::cloud::{
        Target, catalog, machines,
        opening::{self, Phase},
        services::{BrokerTransport, Client},
    },
};
use std::{path::Path, sync::Arc, time::Instant};

pub(super) const DEFAULT_STAGING_API: &str = "https://qubits-api.puppyone.ai/api/v1";
pub(super) const DEFAULT_STAGING_WEB: &str = "https://qubits-try.puppyone.ai";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StagingConfig {
    pub email: String,
    pub password: String,
    pub supabase_url: String,
    pub supabase_anon_key: String,
    pub api_url: String,
    pub web_url: String,
}

impl StagingConfig {
    /// Resolves staging credentials strictly from explicit CI/test env vars or
    /// explicit `ACCEPT_ACCOUNT_FILE` / `ACCEPT_SUPABASE_FILE` paths. Never reads
    /// a developer's personal login state or `$HOME/.secrets` implicitly, and
    /// never includes credential values in error messages.
    pub(super) fn from_lookup<F, R>(get_var: F, read_file: R) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<String>,
        R: Fn(&str) -> Result<String, String>,
    {
        let non_empty = |name: &str| get_var(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let api_url = non_empty("PUPPYONE_STAGING_API_URL")
            .or_else(|| non_empty("ACCEPT_API"))
            .unwrap_or_else(|| DEFAULT_STAGING_API.to_owned());
        let web_url = non_empty("PUPPYONE_STAGING_WEB_URL")
            .or_else(|| non_empty("ACCEPT_WEB"))
            .unwrap_or_else(|| DEFAULT_STAGING_WEB.to_owned());

        let direct_email = non_empty("PUPPYONE_STAGING_EMAIL");
        let direct_password = non_empty("PUPPYONE_STAGING_PASSWORD");
        let direct_supa_url = non_empty("PUPPYONE_STAGING_SUPABASE_URL");
        let direct_supa_key = non_empty("PUPPYONE_STAGING_SUPABASE_ANON_KEY");

        if direct_email.is_some()
            || direct_password.is_some()
            || direct_supa_url.is_some()
            || direct_supa_key.is_some()
        {
            let mut missing = Vec::new();
            if direct_email.is_none() {
                missing.push("PUPPYONE_STAGING_EMAIL");
            }
            if direct_password.is_none() {
                missing.push("PUPPYONE_STAGING_PASSWORD");
            }
            if direct_supa_url.is_none() {
                missing.push("PUPPYONE_STAGING_SUPABASE_URL");
            }
            if direct_supa_key.is_none() {
                missing.push("PUPPYONE_STAGING_SUPABASE_ANON_KEY");
            }
            if !missing.is_empty() {
                return Err(format!(
                    "Missing required staging environment variables: {}",
                    missing.join(", ")
                ));
            }
            return Ok(Self {
                email: direct_email.unwrap(),
                password: direct_password.unwrap(),
                supabase_url: direct_supa_url.unwrap(),
                supabase_anon_key: direct_supa_key.unwrap(),
                api_url,
                web_url,
            });
        }

        let account_path = non_empty("ACCEPT_ACCOUNT_FILE");
        let supabase_path = non_empty("ACCEPT_SUPABASE_FILE");
        match (account_path, supabase_path) {
            (Some(acc_path), Some(supa_path)) => {
                let acc_raw = read_file(&acc_path)
                    .map_err(|_| "Failed to read ACCEPT_ACCOUNT_FILE".to_owned())?;
                let supa_raw = read_file(&supa_path)
                    .map_err(|_| "Failed to read ACCEPT_SUPABASE_FILE".to_owned())?;
                let acc: serde_json::Value = serde_json::from_str(&acc_raw)
                    .map_err(|_| "ACCEPT_ACCOUNT_FILE is not valid JSON".to_owned())?;
                let supa: serde_json::Value = serde_json::from_str(&supa_raw)
                    .map_err(|_| "ACCEPT_SUPABASE_FILE is not valid JSON".to_owned())?;
                let field = |val: &serde_json::Value, key: &str, src: &str| -> Result<String, String> {
                    val.get(key)
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .ok_or_else(|| format!("Missing required field '{key}' in {src}"))
                };
                Ok(Self {
                    email: field(&acc, "email", "ACCEPT_ACCOUNT_FILE")?,
                    password: field(&acc, "password", "ACCEPT_ACCOUNT_FILE")?,
                    supabase_url: field(&supa, "SUPABASE_URL", "ACCEPT_SUPABASE_FILE")?,
                    supabase_anon_key: field(&supa, "SUPABASE_ANON_KEY", "ACCEPT_SUPABASE_FILE")?,
                    api_url,
                    web_url,
                })
            }
            _ => Err(
                "Staging live credentials are not configured; set PUPPYONE_STAGING_EMAIL, \
                 PUPPYONE_STAGING_PASSWORD, PUPPYONE_STAGING_SUPABASE_URL, and \
                 PUPPYONE_STAGING_SUPABASE_ANON_KEY (or ACCEPT_ACCOUNT_FILE + ACCEPT_SUPABASE_FILE)"
                    .to_owned(),
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CloudMainFlowReceipt {
    pub project_id: String,
    pub space_id: String,
    pub written_path: String,
    pub phases: Vec<Phase>,
}

/// Runs the canonical Cloud main flow over a signed-in [`Broker`]:
/// 1. Verify active signed-in session
/// 2. Discover default personal Space and create a disposable Project (verifying idempotency)
/// 3. Open the Project's Cloud Computer
/// 4. Create & write a UTF-8 file, then read it back and verify exact round-trip content
/// 5. Delete the Project (always executed, even on panic) and verify it disappears from catalog
pub(super) fn run_cloud_main_flow(
    broker: Arc<Broker>,
    binding: Binding,
) -> CloudMainFlowReceipt {
    let started = Instant::now();
    let step = |what: &str| {
        eprintln!(
            "[cloud-main-flow] {what} ({} ms)",
            started.elapsed().as_millis()
        );
    };

    // 1. Confirm the broker holds a valid authenticated binding.
    let active = broker
        .signed_in_binding()
        .expect("broker must hold an authenticated session");
    assert_eq!(active.user, binding.user, "active binding user mismatch");
    step("1 authenticated session verified");

    let client = Client::new(Arc::new(BrokerTransport {
        broker: broker.clone(),
        binding: binding.clone(),
        cancel: Cancellation::default(),
    }));

    // 2. Discover default personal Space & create a disposable Project idempotently.
    let spaces = machines::discover(&client).expect("discover cloud spaces");
    let personal = spaces
        .iter()
        .find(|space| space.is_default)
        .expect("account must have a default personal space");
    let run_tag = uuid::Uuid::new_v4().to_string();
    let project_name = format!("Rust cloud main flow {}", &run_tag[..8]);
    let operation = uuid::Uuid::new_v4().to_string();
    let created = client
        .create_project(&project_name, &personal.id, &operation)
        .expect("create disposable cloud project");
    let retried = client
        .create_project(&project_name, &personal.id, &operation)
        .expect("idempotent create_project retry");
    assert_eq!(
        created.id, retried.id,
        "idempotent create_project retry must return the same project id"
    );
    let project_id = created.id.clone();

    let listed = catalog::parse_projects(
        &broker
            .request(&binding, &catalog::projects_request())
            .expect("list cloud projects after creation"),
    );
    assert!(
        listed.iter().any(|entry| entry.id == project_id),
        "newly created project {project_id} must appear in catalog"
    );
    step(&format!("2 created project {project_id} in space {}", personal.id));

    // 3 & 4. Open Cloud Computer, write a file, read it back. Always clean up on unwind.
    let mut phases = Vec::new();
    let mut written_path = String::new();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let prepared = opening::prepare(
            broker.clone(),
            binding.clone(),
            Target::ProjectRoot {
                project_id: project_id.clone(),
            },
            &Cancellation::default(),
            false,
            |phase: Phase| {
                eprintln!("[cloud-main-flow]   opening phase {phase:?}");
                phases.push(phase);
            },
        )
        .unwrap_or_else(|failure| {
            panic!(
                "Cloud Computer failed to open: {} ({:?}, status {:?}, reason {:?})",
                failure.code, failure.recovery, failure.status, failure.reason
            )
        });
        let (workspace, _) = prepared
            .into_parts()
            .expect("opened Cloud Computer must hand off a workspace");
        assert!(
            workspace.local_root().is_none(),
            "Cloud Computer workspace must never fall back to a local root"
        );
        step("3 opened Cloud Computer");

        let file_name = format!("cloud-main-flow-{}.md", &run_tag[..8]);
        let relative = workspace
            .create_entry(Path::new(""), &file_name, false, "")
            .expect("create markdown file on Cloud Computer");
        let initial = workspace
            .read(&relative)
            .expect("read newly created file before writing");
        let expected = format!(
            "# Cloud Main Flow\nmarker={run_tag}\nutf8=云电脑读写校验\n"
        );
        let saved = workspace
            .save(&initial, &expected)
            .expect("save content to Cloud Computer");
        assert!(
            !saved.updated,
            "fresh write to a newly created file must not conflict"
        );
        let read_back = workspace
            .read(&relative)
            .expect("read file back from Cloud Computer");
        assert_eq!(
            read_back.text, expected,
            "read-back file content must exactly match written content"
        );
        written_path = relative.to_string_lossy().into_owned();
        step(&format!("4 wrote and read back {written_path}"));
    }));

    // 5. Delete project unconditionally and confirm removal from catalog.
    let delete_result = client.delete_project(&project_id);
    if let Err(panic) = outcome {
        if let Err(err) = delete_result {
            eprintln!("[cloud-main-flow] cleanup failed after test panic for {project_id}: {err:?}");
        }
        std::panic::resume_unwind(panic);
    }
    delete_result.expect("delete disposable cloud project");
    let remaining = catalog::parse_projects(
        &broker
            .request(&binding, &catalog::projects_request())
            .expect("list cloud projects after deletion"),
    );
    assert!(
        !remaining.iter().any(|entry| entry.id == project_id),
        "deleted project {project_id} must no longer appear in catalog"
    );
    step(&format!("5 deleted project {project_id} and verified removal"));

    CloudMainFlowReceipt {
        project_id,
        space_id: personal.id.clone(),
        written_path,
        phases,
    }
}

mod unit_tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn staging_config_loads_direct_env_vars_and_default_staging_urls() {
        let env = HashMap::from([
            ("PUPPYONE_STAGING_EMAIL", "qa@example.test"),
            ("PUPPYONE_STAGING_PASSWORD", "test-pass"),
            ("PUPPYONE_STAGING_SUPABASE_URL", "https://supa.example.test"),
            ("PUPPYONE_STAGING_SUPABASE_ANON_KEY", "anon-key"),
        ]);
        let cfg = StagingConfig::from_lookup(
            |key| env.get(key).map(|v| (*v).to_owned()),
            |_| Err("should not read files".into()),
        )
        .expect("direct env config");
        assert_eq!(cfg.email, "qa@example.test");
        assert_eq!(cfg.api_url, DEFAULT_STAGING_API);
        assert_eq!(cfg.web_url, DEFAULT_STAGING_WEB);
    }

    #[test]
    fn staging_config_supports_accept_files_and_never_leaks_secrets_on_error() {
        let env = HashMap::from([
            ("ACCEPT_ACCOUNT_FILE", "/virtual/account.json"),
            ("ACCEPT_SUPABASE_FILE", "/virtual/supabase.json"),
            ("ACCEPT_API", "https://custom-api.example.test/api/v1"),
            ("ACCEPT_WEB", "https://custom-web.example.test"),
        ]);
        let files = HashMap::from([
            (
                "/virtual/account.json",
                r#"{"email":"file@example.test","password":"file-password"}"#,
            ),
            (
                "/virtual/supabase.json",
                r#"{"SUPABASE_URL":"https://file-supa.example.test","SUPABASE_ANON_KEY":"file-anon"}"#,
            ),
        ]);
        let cfg = StagingConfig::from_lookup(
            |key| env.get(key).map(|v| (*v).to_owned()),
            |path| {
                files
                    .get(path)
                    .map(|v| (*v).to_owned())
                    .ok_or_else(|| "missing".to_owned())
            },
        )
        .expect("file-backed config");
        assert_eq!(cfg.email, "file@example.test");
        assert_eq!(cfg.api_url, "https://custom-api.example.test/api/v1");
        assert_eq!(cfg.web_url, "https://custom-web.example.test");

        let partial = HashMap::from([("PUPPYONE_STAGING_PASSWORD", "super-secret-value")]);
        let err = StagingConfig::from_lookup(
            |key| partial.get(key).map(|v| (*v).to_owned()),
            |_| Err("no file".into()),
        )
        .unwrap_err();
        assert!(err.contains("PUPPYONE_STAGING_EMAIL"));
        assert!(!err.contains("super-secret-value"));
    }

    #[test]
    fn staging_config_fails_explicitly_when_no_credentials_are_provided() {
        let err = StagingConfig::from_lookup(|_| None, |_| Err("never called".into())).unwrap_err();
        assert!(err.contains("PUPPYONE_STAGING_EMAIL"));
        assert!(err.contains("ACCEPT_ACCOUNT_FILE"));
    }
}

mod integration_tests {
    use super::*;
    use crate::cloud::auth::{self, model::Error as AuthError};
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
                        st.projects.insert(new_id.clone(), (name.clone(), org_id.clone()));
                        st.files.entry(new_id.clone()).or_default();
                        new_id
                    }
                } else {
                    let new_id = format!("proj-{}", st.projects.len() + 1);
                    st.projects.insert(new_id.clone(), (name.clone(), org_id.clone()));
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

            if let Some(rest) = path.strip_prefix("/projects/") {
                let mut parts = rest.splitn(2, '/');
                let project_id = parts.next().unwrap().to_owned();
                let tail = parts.next().unwrap_or("");

                if *method == reqwest::Method::DELETE && tail.is_empty() {
                    st.projects.remove(&project_id);
                    st.files.remove(&project_id);
                    st.deleted.push(project_id);
                    return Ok(json!({ "code": 0, "data": {} }));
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
                    st.files
                        .entry(project_id)
                        .or_default()
                        .insert(rel, bytes);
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
        assert!(st.projects.is_empty(), "project must be removed on completion");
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
        assert_eq!(st.deleted.len(), 1);
    }
}
