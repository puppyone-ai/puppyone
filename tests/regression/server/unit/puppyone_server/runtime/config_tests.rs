use super::*;

fn read(args: &[&str], env: &[(&str, &str)]) -> Result<ServerConfig, ConfigError> {
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    ServerConfig::from_args(
        args.iter().map(|a| a.to_string()),
        |key| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()),
        || PathBuf::from("/default/data"),
        "9.9.9",
    )
}

/// The desktop's Host: started as `<app> --puppyone-host`, keys in the
/// keychain, behind the release gate, its Cloud told later by the app.
#[test]
fn the_desktop_server_uses_the_keychain_the_gate_and_the_apps_data() {
    let config = read(&["--puppyone-server"], &[]).unwrap();
    let legacy = read(&["--puppyone-host"], &[]).unwrap();
    assert_eq!(config.data_dir, legacy.data_dir);
    assert_eq!(config.gated, legacy.gated);
    assert_eq!(
        config,
        ServerConfig {
            data_dir: PathBuf::from("/default/data"),
            version: "9.9.9".into(),
            deployment: None,
            keys: KeyStorage::System,
            records: Records::Local,
            gated: true,
            enrollment: None,
            cli_manifest: None,
        }
    );
}

/// A headless Server keeps its keys in files, ignores the gate and is told
/// its Cloud; flags beat the environment, which beats the default.
#[test]
fn a_headless_server_is_told_where_it_lives_and_which_cloud_it_belongs_to() {
    let config = read(
        &[
            "--headless",
            "--data-dir",
            "/var/lib/puppyone",
            "--deployment=https://api.puppyone.ai/api/v1/",
        ],
        &[(DATA_DIR_ENV, "/env/data"), (DEPLOYMENT_ENV, "https://other.example/api/v1")],
    )
    .unwrap();
    assert_eq!(config.data_dir, PathBuf::from("/var/lib/puppyone"));
    assert_eq!(config.deployment.as_deref(), Some("https://api.puppyone.ai/api/v1"));
    assert_eq!(config.keys, KeyStorage::Files);
    assert!(!config.gated);

    let from_env = read(
        &["--headless"],
        &[(DATA_DIR_ENV, "/env/data"), (DEPLOYMENT_ENV, "http://127.0.0.1:9090/api/v1")],
    )
    .unwrap();
    assert_eq!(from_env.data_dir, PathBuf::from("/env/data"));
    assert_eq!(from_env.deployment.as_deref(), Some("http://127.0.0.1:9090/api/v1"));
}

/// Plain http to another machine, a missing value or an unknown flag stop
/// the Server before it starts.
#[test]
fn a_wrong_command_line_is_refused() {
    assert_eq!(
        read(&["--deployment", "http://api.puppyone.ai"], &[]),
        Err(ConfigError::BadDeployment("http://api.puppyone.ai".into()))
    );
    assert_eq!(
        read(&["--deployment", "not a url"], &[]),
        Err(ConfigError::BadDeployment("not a url".into()))
    );
    assert_eq!(
        read(&["--data-dir"], &[]),
        Err(ConfigError::MissingValue(DATA_DIR_FLAG))
    );
    assert_eq!(
        read(&["--verbose"], &[]),
        Err(ConfigError::Unknown("--verbose".into()))
    );
}

/// A cloud computer keeps its chat records in the Cloud; that needs the
/// Cloud it belongs to.
#[test]
fn cloud_records_are_chosen_on_the_command_line_and_need_a_deployment() {
    let config = read(
        &["--headless", "--records", "cloud", "--deployment", "https://api.puppyone.ai/api/v1"],
        &[],
    )
    .unwrap();
    assert_eq!(config.records, Records::Cloud);
    assert_eq!(read(&["--headless"], &[]).unwrap().records, Records::Local);
    assert_eq!(
        read(&["--records", "cloud"], &[]),
        Err(ConfigError::RecordsNeedDeployment)
    );
    assert_eq!(
        read(&["--records", "supabase"], &[]),
        Err(ConfigError::BadRecords("supabase".into()))
    );
}

/// A cloud computer's Server keeps the Cloud's pinned Agent CLIs installed
/// (`--cli-manifest`); the desktop's Server leaves the person's CLIs alone.
#[test]
fn a_headless_server_tends_the_clis_its_manifest_pins() {
    let config = read(
        &[
            "--headless",
            "--cli-manifest",
            "/opt/puppyone-agent/agent-compute/catalog.json",
        ],
        &[],
    )
    .unwrap();
    assert_eq!(
        config.cli_manifest.as_deref(),
        Some(std::path::Path::new(
            "/opt/puppyone-agent/agent-compute/catalog.json"
        ))
    );
    assert_eq!(read(&["--headless"], &[]).unwrap().cli_manifest, None);
    assert_eq!(
        read(&["--cli-manifest", "/catalog.json"], &[]),
        Err(ConfigError::CliManifestNeedsHeadless)
    );
}
