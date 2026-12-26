#[allow(unused_imports)]
use super::*;

mod source_tests {
    use super::Environment;

    /// N-22: a packaged app never takes its endpoints from the environment,
    /// and the old `PUPPYONE_CLOUD_*` names are not read.
    #[test]
    fn a_packaged_app_reads_only_its_file_and_a_development_build_only_vite_names() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("desktop-cloud.json");
        std::fs::write(
            &file,
            r#"{"schemaVersion":1,"apiBase":"https://api.puppyone.ai/api/v1","webOrigin":"https://www.puppyone.ai"}"#,
        )
        .unwrap();
        let env = |name: &str| match name {
            "VITE_DESKTOP_CLOUD_API_URL" => Some("http://localhost:9000/api/v1".to_owned()),
            "VITE_DESKTOP_CLOUD_WEB_URL" => Some("http://localhost:3000".to_owned()),
            "PUPPYONE_CLOUD_API_URL" => Some("http://127.0.0.1:1/api/v1".to_owned()),
            _ => None,
        };
        let packaged = Environment::from_sources(Some(&file), env).unwrap();
        assert_eq!(packaged.api(), "https://api.puppyone.ai/api/v1");
        let development = Environment::from_sources(None, env).unwrap();
        assert_eq!(development.api(), "http://localhost:9000/api/v1");
        let legacy = |name: &str| match name {
            "PUPPYONE_CLOUD_API_URL" => Some("http://localhost:9000/api/v1".to_owned()),
            "PUPPYONE_CLOUD_WEB_URL" => Some("http://localhost:3000".to_owned()),
            _ => None,
        };
        assert!(Environment::from_sources(None, legacy).is_err());
    }

    #[test]
    fn packaged_configuration_path_finds_macos_windows_and_linux_bundle_layouts() {
        let mac = tempfile::tempdir().unwrap();
        let mac_bin = mac.path().join("Contents/MacOS");
        let mac_res = mac.path().join("Contents/Resources");
        std::fs::create_dir_all(&mac_bin).unwrap();
        std::fs::create_dir_all(&mac_res).unwrap();
        let mac_cfg = mac_res.join("desktop-cloud.json");
        std::fs::write(&mac_cfg, "{}").unwrap();
        assert_eq!(
            Environment::packaged_configuration_path(&mac_bin).as_deref(),
            Some(mac_bin.join("../Resources/desktop-cloud.json").as_path())
        );

        let win = tempfile::tempdir().unwrap();
        let win_res = win.path().join("resources");
        std::fs::create_dir_all(&win_res).unwrap();
        let win_cfg = win_res.join("desktop-cloud.json");
        std::fs::write(&win_cfg, "{}").unwrap();
        assert_eq!(
            Environment::packaged_configuration_path(win.path()).as_deref(),
            Some(win_cfg.as_path())
        );

        let linux = tempfile::tempdir().unwrap();
        let linux_bin = linux.path().join("usr/bin");
        let linux_share = linux.path().join("usr/share/puppyone");
        std::fs::create_dir_all(&linux_bin).unwrap();
        std::fs::create_dir_all(&linux_share).unwrap();
        let linux_cfg = linux_share.join("desktop-cloud.json");
        std::fs::write(&linux_cfg, "{}").unwrap();
        assert_eq!(
            Environment::packaged_configuration_path(&linux_bin).as_deref(),
            Some(
                linux_bin
                    .join("../share/puppyone/desktop-cloud.json")
                    .as_path()
            )
        );
    }
}

#[test]
fn explicit_instance_is_origin_bound_and_never_falls_back() {
    let env = Environment::checked(
        "https://local.example/api/v1",
        "https://local.example",
        true,
    )
    .unwrap();
    assert!(
        Environment::checked("http://local.example/api/v1", "http://local.example", true)
            .is_err()
    );
    assert!(
        Environment::checked(
            "https://local.example/api/v1",
            "https://other.example",
            true
        )
        .is_err()
    );
    assert!(
        Environment::checked("https://puppyone.ai/api/v1", "https://puppyone.ai", true)
            .is_err()
    );
    let roundtrip: Environment =
        serde_json::from_slice(&serde_json::to_vec(&env).unwrap()).unwrap();
    assert_eq!(env, roundtrip);
    let path = std::env::temp_dir().join(format!("puppy-{}.json", uuid::Uuid::new_v4()));
    let sources = |name: &str| {
        (name == "PUPPYONE_DEPLOYMENT_FILE").then(|| path.to_string_lossy().to_string())
    };
    assert!(Environment::from_sources(None, sources).is_err());
    std::fs::write(&path, br#"{"schemaVersion":1,"apiBase":"https://local.example/api/v1","webOrigin":"https://local.example"}"#).unwrap();
    assert_eq!(Environment::from_sources(None, sources).unwrap(), env);
    std::fs::remove_file(path).unwrap();
}
