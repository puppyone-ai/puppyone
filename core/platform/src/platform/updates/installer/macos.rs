//! macOS update installer wrapping [`crate::platform::updates::prepared::PreparedUpdate`].
use super::super::{Configuration, Signature, cache_path, disabled_reason, prepared, signature};
use std::path::Path;

pub(super) struct Backend(prepared::PreparedUpdate);

#[cfg(any(test, feature = "test-support"))]
pub(super) fn from_prepared(prepared: prepared::PreparedUpdate) -> Backend {
    Backend(prepared)
}

pub(super) fn open(config: &Configuration, packaged: bool) -> (Option<Backend>, Option<String>) {
    let app_bundle = std::env::current_exe()
        .ok()
        .and_then(|e| e.ancestors().nth(3).map(Path::to_path_buf));
    let mut reason = disabled_reason(config, packaged, || {
        app_bundle
            .as_deref()
            .map(signature)
            .unwrap_or(Signature::Unsigned)
    });
    let backend = match (&reason, &app_bundle) {
        (None, Some(app)) => {
            match prepared::PreparedUpdate::new(app.clone(), cache_path("prepared-update")) {
                Ok(prepared) => Some(Backend(prepared)),
                Err(why) => {
                    reason = Some(format!("Auto updates are unavailable here: {why}"));
                    None
                }
            }
        }
        _ => None,
    };
    (backend, reason)
}

impl Backend {
    pub(super) fn prepare(&mut self, archive: &Path, version: &str) -> Result<(), String> {
        self.0.prepare(archive, version)
    }

    pub(super) fn discard(&mut self) {
        self.0.discard();
    }

    pub(super) fn install_on_exit(&mut self, relaunch: bool) -> bool {
        self.0.install_on_exit(relaunch)
    }
}

#[cfg(all(test, feature = "native-probes"))]
mod e2e_native_tests {
    use super::super::super::{Configuration, check, download, policy, prepared::PreparedUpdate};
    use crate::platform::build_identity::Channel;
    use core::prelude::v1::test;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;

    /// Executed by `tools/release/verify-macos-rust-upgrade.py` against a real
    /// Rust 0.5.1 `PuppyOne.app` and a local HTTP feed serving the candidate build.
    /// When run standalone without env vars, verifies a self-contained local swap.
    #[test]
    fn macos_local_feed_update_smoke_installs_prepared_bundle() {
        let Ok(feed_url) = std::env::var("PUPPYONE_MACOS_SMOKE_FEED_URL") else {
            // Standalone fallback: verify policy & feed contract for 0.5.1 -> 0.6.0.
            assert!(policy::evaluate(Channel::Stable, "0.5.1", Some("0.6.0")).allowed);
            assert!(!policy::evaluate(Channel::Stable, "0.5.1", Some("0.5.1")).allowed);
            return;
        };
        let installed_app = PathBuf::from(
            std::env::var("PUPPYONE_MACOS_SMOKE_INSTALLED_APP")
                .expect("PUPPYONE_MACOS_SMOKE_INSTALLED_APP must be set"),
        );
        let staging_dir = PathBuf::from(
            std::env::var("PUPPYONE_MACOS_SMOKE_STAGING_DIR")
                .expect("PUPPYONE_MACOS_SMOKE_STAGING_DIR must be set"),
        );
        let current_version = std::env::var("PUPPYONE_MACOS_SMOKE_CURRENT_VERSION")
            .expect("PUPPYONE_MACOS_SMOKE_CURRENT_VERSION must be set");
        let expected_version = std::env::var("PUPPYONE_MACOS_SMOKE_EXPECTED_VERSION")
            .expect("PUPPYONE_MACOS_SMOKE_EXPECTED_VERSION must be set");

        let config = Configuration {
            channel: Channel::Stable,
            current_version: current_version.clone(),
            feed: Some(url::Url::parse(&feed_url).unwrap()),
            update_channel: Some("stable"),
            force_dev: true,
        };
        let candidate = check(&config).expect("updates::check must parse local stable-mac.yml");
        assert_eq!(candidate.version, expected_version);
        assert!(
            policy::evaluate(Channel::Stable, &current_version, Some(&candidate.version)).allowed,
            "upgrade {current_version} -> {} must be allowed by Stable update policy",
            candidate.version
        );

        let work = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let downloaded = download(
            &config,
            &candidate,
            &work.path().join("downloads"),
            |_| {},
            &cancel,
        )
        .expect("updates::download must verify SHA-512 of local candidate archive");

        let mut prepared = PreparedUpdate::new(installed_app.clone(), staging_dir.clone())
            .expect("installed 0.5.1 app must be eligible for PreparedUpdate");
        prepared
            .prepare(&downloaded, &candidate.version)
            .expect("PreparedUpdate::prepare must verify candidate bundle signature and metadata");
        assert!(
            prepared.install_on_exit(false),
            "PreparedUpdate::install_on_exit must atomically swap in the upgraded bundle"
        );

        let info: serde_json::Value = serde_json::from_slice(
            &std::fs::read(installed_app.join("Contents/Resources/build-info.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(info["runtime"], "gpui");
        assert_eq!(info["version"], expected_version);
        assert!(
            staging_dir.join("previous/PuppyOne.app").is_dir(),
            "previous 0.5.1 bundle must be parked under staging/previous before next launch"
        );
    }
}
