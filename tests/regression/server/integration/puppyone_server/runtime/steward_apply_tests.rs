use super::*;
use std::cell::RefCell;

/// `npm` in memory: `pack` writes the given tarball into the staging
/// folder and names it; `install` is recorded.
struct FakeNpm {
    tarballs: BTreeMap<String, Vec<u8>>,
    ran: RefCell<Vec<Vec<String>>>,
}

impl Runner for FakeNpm {
    fn run(&self, command: &[String]) -> Result<String, String> {
        self.ran.borrow_mut().push(command.to_vec());
        match command.get(1).map(String::as_str) {
            Some("pack") => {
                let pinned = &command[2];
                let staging = PathBuf::from(&command[4]);
                let bytes = self
                    .tarballs
                    .get(pinned)
                    .ok_or_else(|| format!("404 {pinned}"))?;
                let name = format!("{}.tgz", pinned.replace(['@', '/'], "-"));
                std::fs::write(staging.join(&name), bytes).map_err(|e| e.to_string())?;
                Ok(format!("{name}\n"))
            }
            Some("install") => Ok(String::new()),
            _ => Err("unexpected".into()),
        }
    }
}

fn integrity(bytes: &[u8]) -> String {
    format!(
        "sha512-{}",
        base64::engine::general_purpose::STANDARD.encode(sha2::Sha512::digest(bytes))
    )
}

/// A tarball whose bytes match is installed from the staging folder; one
/// that does not is never installed, and the other CLI still is. Nothing
/// is left in the staging folder.
#[test]
fn only_a_tarball_that_matches_its_integrity_is_installed() {
    let temp = tempfile::tempdir().unwrap();
    let layout = InstallLayout {
        prefix: temp.path().join("prefix"),
        staging: temp.path().join("stage"),
    };
    let manifest = read_manifest(&format!(
        r#"{{"schemaVersion": 1, "agents": {{
            "claude": {{"package": "@anthropic-ai/claude-code", "version": "2.1.337", "integrity": "{}", "binary": "claude"}},
            "codex": {{"package": "@openai/codex", "version": "0.174.0", "integrity": "{}", "binary": "codex"}}
        }}}}"#,
        integrity(b"the real claude"),
        integrity(b"the real codex"),
    ))
    .unwrap();
    let plan = plan(&manifest, &cloud_products(), |_| None, &layout);
    let npm = FakeNpm {
        tarballs: [
            ("@anthropic-ai/claude-code@2.1.337".to_string(), b"tampered".to_vec()),
            ("@openai/codex@0.174.0".to_string(), b"the real codex".to_vec()),
        ]
        .into(),
        ran: RefCell::default(),
    };
    let outcomes = apply(&plan, &layout, &npm);
    assert_eq!(
        outcomes,
        [
            Outcome::Failed {
                product: "claude".into(),
                reason: "Integrity mismatch for @anthropic-ai/claude-code@2.1.337".into(),
            },
            Outcome::Installed {
                product: "codex".into(),
                version: "0.174.0".into(),
            },
        ]
    );
    let installs: Vec<Vec<String>> = npm
        .ran
        .borrow()
        .iter()
        .filter(|command| command[1] == "install")
        .cloned()
        .collect();
    assert_eq!(installs.len(), 1);
    assert_eq!(
        installs[0].last().unwrap(),
        &layout
            .staging
            .join("-openai-codex-0.174.0.tgz")
            .to_string_lossy()
            .into_owned()
    );
    assert!(!layout.staging.exists());
}

fn manifest_json() -> String {
    format!(
        r#"{{"schemaVersion": 1, "agents": {{
            "codex": {{"package": "@openai/codex", "version": "0.174.0", "integrity": "{}", "binary": "codex"}}
        }}}}"#,
        integrity(b"the real codex"),
    )
}

fn codex_npm() -> FakeNpm {
    FakeNpm {
        tarballs: [(
            "@openai/codex@0.174.0".to_string(),
            b"the real codex".to_vec(),
        )]
        .into(),
        ran: RefCell::default(),
    }
}

/// An installed CLI leaves a receipt naming its version, so the next start
/// of the Server plans nothing for it; a new pinned version is installed again.
#[test]
fn an_installed_cli_is_remembered_and_not_installed_again() {
    let temp = tempfile::tempdir().unwrap();
    let layout = InstallLayout::under_home(temp.path());
    assert_eq!(layout.prefix, temp.path().join(".local"));
    let manifest = read_manifest(&manifest_json()).unwrap();
    let first = plan(
        &manifest,
        &cloud_products(),
        |product| installed_version(&layout, product),
        &layout,
    );
    assert_eq!(first.steps.len(), 1);
    assert_eq!(installed_version(&layout, "codex"), None);
    apply(&first, &layout, &codex_npm());
    assert_eq!(
        installed_version(&layout, "codex").as_deref(),
        Some("0.174.0")
    );

    let again = plan(
        &manifest,
        &cloud_products(),
        |product| installed_version(&layout, product),
        &layout,
    );
    assert!(again.steps.is_empty());
    assert_eq!(
        again.skipped,
        [Skipped {
            manifest_id: "codex".into(),
            reason: Skip::Current("0.174.0".into()),
        }]
    );
}

/// The Server tends its CLIs from the manifest file it was given: the pinned
/// CLIs are installed under the Agent user's home; a missing or unreadable
/// manifest installs nothing and says why.
#[test]
fn the_server_tends_the_clis_its_manifest_file_pins() {
    let temp = tempfile::tempdir().unwrap();
    let layout = InstallLayout::under_home(&temp.path().join("home"));
    let manifest = temp.path().join("catalog.json");
    assert!(tend(&manifest, &layout, &codex_npm()).is_err());
    std::fs::write(&manifest, manifest_json()).unwrap();
    assert_eq!(
        tend(&manifest, &layout, &codex_npm()).unwrap(),
        [Outcome::Installed {
            product: "codex".into(),
            version: "0.174.0".into(),
        }]
    );
    assert_eq!(tend(&manifest, &layout, &codex_npm()).unwrap(), []);
}
