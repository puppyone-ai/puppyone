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
