use super::*;
use crate::platform::build_identity::Channel;

#[test]
fn release_marker_distinguishes_signed_release_from_unsigned_dev_builds() {
    assert_eq!(signature_for_marker(None), Signature::Unsigned);
    assert_eq!(signature_for_marker(Some("")), Signature::Unsigned);
    assert_eq!(signature_for_marker(Some("dev")), Signature::Unsigned);
    assert_eq!(
        signature_for_marker(Some("release:stable:0.4.5")),
        Signature::Release
    );
}

#[test]
fn unsigned_running_linux_build_reports_disabled_reason() {
    let config = Configuration {
        channel: Channel::Stable,
        current_version: "0.4.5".into(),
        feed: Some(
            url::Url::parse("https://updates.puppyone.ai/desktop/stable/linux/latest").unwrap(),
        ),
        update_channel: Some("stable"),
        force_dev: false,
    };
    let (backend, reason) = open(&config, true);
    if option_env!("PUPPYONE_LINUX_RELEASE_MARKER").is_none() {
        assert!(backend.is_none());
        assert!(
            reason
                .as_deref()
                .is_some_and(|r| r.contains("not a signed release build")),
            "{reason:?}"
        );
    }
}

#[test]
fn appimage_swap_stages_sibling_atomically_and_preserves_executable_bits() {
    let cache_dir = tempfile::tempdir().unwrap();
    let install_dir = tempfile::tempdir().unwrap();
    let installed = install_dir.path().join("PuppyOne.AppImage");
    std::fs::write(&installed, b"old-appimage").unwrap();
    let downloaded = cache_dir.path().join("downloaded.AppImage");
    std::fs::write(&downloaded, b"new-appimage").unwrap();

    let mut backend = Backend {
        appimage: installed.clone(),
        staging: cache_dir.path().join("staging"),
        staged: None,
    };
    backend.prepare(&downloaded, "0.5.0").unwrap();
    assert!(backend.install_on_exit(false));
    assert_eq!(std::fs::read(&installed).unwrap(), b"new-appimage");
    let mode = std::fs::metadata(&installed).unwrap().permissions().mode();
    assert_ne!(mode & 0o111, 0, "installed AppImage must be executable");
    assert!(!installed.with_extension("AppImage.bak").exists());
}
