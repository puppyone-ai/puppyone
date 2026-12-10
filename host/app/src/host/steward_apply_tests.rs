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
