//! Shared Cloud main-flow harness for `cloud::e2e_live_tests` and loopback
//! verification: sign-in -> create project -> open Cloud Computer -> write file
//! & read back -> delete project (with guaranteed cleanup on panic).
use crate::cloud_access::{
    account::{Broker, Cancellation, model::Binding},
    Target, catalog, organizations,
    opening::{self, Phase},
    services::{BrokerTransport, Client},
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
    let spaces = organizations::discover(&client).expect("discover cloud spaces");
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
    let project_id = created.id.clone();
    // Everything after creation (including the idempotency and catalog assertions)
    // belongs inside the cleanup boundary.
    let mut phases = Vec::new();
    let mut written_path = String::new();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let retried = client
            .create_project(&project_name, &personal.id, &operation)
            .expect("idempotent create_project retry");
        assert_eq!(
            created.id, retried.id,
            "idempotent create_project retry must return the same project id"
        );

        let listed = catalog::parse_projects(
            &broker
                .request(&binding, &catalog::projects_request())
                .expect("list cloud projects after creation"),
        );
        assert!(
            listed.iter().any(|entry| entry.id == project_id),
            "newly created project {project_id} must appear in catalog"
        );
        step(&format!(
            "2 created project {project_id} in space {}",
            personal.id
        ));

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
    let delete_result = client.remove_test_project(&project_id);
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

#[path = "../../../../tests/regression/cloud/unit/po_client/cloud_access/account/main_flow.rs"]
mod unit_tests;

#[path = "../../../../tests/regression/cloud/integration/po_client/cloud_access/account/main_flow.rs"]
mod integration_tests;
