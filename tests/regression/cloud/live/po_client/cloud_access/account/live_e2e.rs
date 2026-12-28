//! Live Cloud main-flow E2E test against the deployed staging backend (qubits):
//! sign-in -> create project -> open Cloud Computer -> write file & read back ->
//! delete project.
//!
//! Run explicitly with staging test credentials (never a personal login):
//! ```text
//! PUPPYONE_STAGING_EMAIL=... \
//! PUPPYONE_STAGING_PASSWORD=... \
//! PUPPYONE_STAGING_SUPABASE_URL=... \
//! PUPPYONE_STAGING_SUPABASE_ANON_KEY=... \
//! cargo test --locked -p po-client --features live-tests -- \
//!   cloud::e2e_live_tests::cloud_main_flow_login_create_open_write_read_delete \
//!   --exact --nocapture
//! ```
use super::main_flow::{StagingConfig, run_cloud_main_flow};
use serde_json::{Value, json};
use std::time::Duration;

fn staging_config_from_env() -> StagingConfig {
    StagingConfig::from_lookup(
        |name| std::env::var(name).ok(),
        |path| std::fs::read_to_string(path).map_err(|e| e.to_string()),
    )
    .unwrap_or_else(|message| panic!("{message}"))
}

fn sign_in_supabase(cfg: &StagingConfig) -> Value {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .expect("build HTTP client");
    let endpoint = format!(
        "{}/auth/v1/token?grant_type=password",
        cfg.supabase_url.trim_end_matches('/')
    );
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");
    let response = rt.block_on(async {
        http.post(&endpoint)
            .header("apikey", &cfg.supabase_anon_key)
            .json(&json!({
                "email": cfg.email,
                "password": cfg.password,
            }))
            .send()
            .await
            .expect("send Supabase password grant request")
    });
    let status = response.status();
    let grant: Value = rt
        .block_on(response.json())
        .expect("decode Supabase grant JSON");
    assert!(
        status.is_success() && grant["refresh_token"].is_string(),
        "staging Supabase sign-in failed (HTTP {status})"
    );
    grant
}

#[test]
fn cloud_main_flow_login_create_open_write_read_delete() {
    let cfg = staging_config_from_env();
    let grant = sign_in_supabase(&cfg);
    let user_id = grant["user"]["id"]
        .as_str()
        .expect("Supabase grant missing user.id");
    let email = grant["user"]["email"]
        .as_str()
        .unwrap_or(cfg.email.as_str());
    let refresh_token = grant["refresh_token"]
        .as_str()
        .expect("Supabase grant missing refresh_token");

    let broker = crate::cloud_access::account::refresh_token_broker(
        &cfg.api_url,
        &cfg.web_url,
        user_id,
        email,
        refresh_token,
    );
    let binding = broker
        .signed_in_binding()
        .expect("broker failed to establish staging session");

    let receipt = run_cloud_main_flow(broker, binding);
    assert!(
        !receipt.project_id.is_empty() && !receipt.written_path.is_empty(),
        "main flow receipt must record created project and verified file"
    );
}
