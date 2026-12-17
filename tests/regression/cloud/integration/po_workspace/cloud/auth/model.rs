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
