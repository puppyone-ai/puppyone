//! The CLI steward: the Cloud pins each Agent CLI's version (the version
//! manifest, `agent-compute/catalog.json`); the steward turns that manifest
//! into an install plan for this computer and carries it out.
//!
//! Only products installed in this Host are planned (a manifest entry may
//! name one by any of its aliases: the Cloud says `copilot`, the product is
//! `github-copilot`). An entry must be pinned to one exact version with a
//! SHA-512 integrity; anything else is skipped with its reason. Installing
//! is the procedure the Cloud's worker used: `npm pack` the pinned package
//! into a staging folder, check the tarball's integrity, then
//! `npm install --global --prefix` that tarball (never the registry name).
//!
//! A cloud computer's Host ([`tend`]) does this each time it starts, under
//! the Agent user's home (`~/.local`, whose `bin` every product already
//! searches); each installed CLI leaves a receipt naming its version, so a
//! CLI already at the pinned version is not installed again.
use crate::agent::contract::provider_catalog::ProviderSpec;
use base64::Engine as _;
use serde::Deserialize;
use sha2::Digest as _;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The manifest schema this steward reads.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// The Cloud's pinned CLI versions.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct CliManifest {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: Option<String>,
    pub agents: BTreeMap<String, ManifestEntry>,
}

/// One CLI in the manifest (the fields the steward reads).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct ManifestEntry {
    #[serde(default)]
    pub package: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub integrity: Option<String>,
    #[serde(default)]
    pub binary: Option<String>,
}

/// Why the manifest cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub enum StewardError {
    Malformed(String),
    UnsupportedSchema(u32),
}

impl std::fmt::Display for StewardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(reason) => write!(f, "the CLI manifest is malformed: {reason}"),
            Self::UnsupportedSchema(version) => {
                write!(f, "the CLI manifest's schema {version} is newer than this Host")
            }
        }
    }
}

impl std::error::Error for StewardError {}

/// Reads the manifest's JSON.
pub fn read_manifest(json: &str) -> Result<CliManifest, StewardError> {
    let manifest: CliManifest =
        serde_json::from_str(json).map_err(|e| StewardError::Malformed(e.to_string()))?;
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        return Err(StewardError::UnsupportedSchema(manifest.schema_version));
    }
    Ok(manifest)
}

/// Where CLIs are installed on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallLayout {
    /// `npm --prefix`: binaries land in `<prefix>/bin`.
    pub prefix: PathBuf,
    /// Where tarballs are packed before they are checked.
    pub staging: PathBuf,
}

impl InstallLayout {
    /// The Agent user's own prefix, `<home>/.local`.
    pub fn under_home(home: &Path) -> Self {
        let prefix = home.join(".local");
        Self {
            staging: prefix.join("share/puppyone/staging"),
            prefix,
        }
    }

    /// One receipt per installed product (`<product>.json`).
    fn receipts(&self) -> PathBuf {
        self.prefix.join("share/puppyone/agents")
    }
}

/// The version of `product`'s CLI the steward installed here, if any.
pub fn installed_version(layout: &InstallLayout, product: &str) -> Option<String> {
    if !is_plain_name(product) {
        return None;
    }
    let receipt = std::fs::read(layout.receipts().join(format!("{product}.json"))).ok()?;
    let receipt: serde_json::Value = serde_json::from_slice(&receipt).ok()?;
    receipt
        .get("version")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(str::to_string)
}

fn write_receipt(layout: &InstallLayout, step: &InstallStep) -> Result<(), String> {
    let dir = layout.receipts();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let receipt = serde_json::json!({
        "id": step.manifest_id,
        "product": step.product,
        "package": step.package,
        "version": step.version,
        "integrity": step.integrity,
    });
    let path = dir.join(format!("{}.json", step.product));
    let staging = dir.join(format!(".{}.json.tmp", step.product));
    std::fs::write(&staging, format!("{receipt:#}\n")).map_err(|e| e.to_string())?;
    std::fs::rename(&staging, &path).map_err(|e| e.to_string())
}

/// Installs what `manifest` (the Cloud's version manifest, a file) pins
/// and this computer lacks: what happened to each CLI it installed, or why
/// the manifest could not be read.
pub fn tend(
    manifest: &Path,
    layout: &InstallLayout,
    runner: &dyn Runner,
) -> Result<Vec<Outcome>, StewardError> {
    let json = std::fs::read_to_string(manifest)
        .map_err(|e| StewardError::Malformed(format!("{}: {e}", manifest.display())))?;
    let manifest = read_manifest(&json)?;
    let plan = plan(
        &manifest,
        &cloud_products(),
        |product| installed_version(layout, product),
        layout,
    );
    Ok(apply(&plan, layout, runner))
}

/// One CLI to install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallStep {
    /// The product's canonical id.
    pub product: String,
    /// The id the manifest used.
    pub manifest_id: String,
    pub package: String,
    pub version: String,
    pub integrity: String,
    pub binary: String,
    /// `npm pack <package>@<version>` into the staging folder.
    pub pack: Vec<String>,
}

impl InstallStep {
    /// `npm install` of the checked tarball into the prefix.
    pub fn install(&self, layout: &InstallLayout, tarball: &Path) -> Vec<String> {
        vec![
            "npm".into(),
            "install".into(),
            "--global".into(),
            "--no-audit".into(),
            "--no-fund".into(),
            "--prefix".into(),
            layout.prefix.to_string_lossy().into_owned(),
            tarball.to_string_lossy().into_owned(),
        ]
    }
}

/// Why a manifest entry is not installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    /// No installed product answers to this id.
    UnknownProduct,
    /// No exact version (a range, a tag, or nothing).
    NotPinned(Option<String>),
    /// No SHA-512 integrity to check the tarball against.
    NoIntegrity,
    /// No package or binary name.
    Incomplete,
    /// This version is already installed.
    Current(String),
}

/// A manifest entry the plan leaves out, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub manifest_id: String,
    pub reason: Skip,
}

/// What the steward will do on this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallPlan {
    pub steps: Vec<InstallStep>,
    pub skipped: Vec<Skipped>,
}

/// Plans `manifest` for the installed `products`; `installed` names the
/// version of a product's CLI already on this computer.
pub fn plan(
    manifest: &CliManifest,
    products: &[ProviderSpec],
    installed: impl Fn(&str) -> Option<String>,
    layout: &InstallLayout,
) -> InstallPlan {
    let mut plan = InstallPlan::default();
    for (manifest_id, entry) in &manifest.agents {
        let skip = |reason| Skipped {
            manifest_id: manifest_id.clone(),
            reason,
        };
        let Some(product) = products.iter().find(|spec| spec.matches_key(manifest_id)) else {
            plan.skipped.push(skip(Skip::UnknownProduct));
            continue;
        };
        let version = match entry.version.as_deref().map(str::trim) {
            Some(version) if is_exact_version(version) => version.to_string(),
            other => {
                plan.skipped.push(skip(Skip::NotPinned(other.map(str::to_string))));
                continue;
            }
        };
        let Some(integrity) = entry
            .integrity
            .as_deref()
            .map(str::trim)
            .filter(|integrity| sha512_digest(integrity).is_some())
        else {
            plan.skipped.push(skip(Skip::NoIntegrity));
            continue;
        };
        let (Some(package), Some(binary)) = (
            entry.package.as_deref().map(str::trim).filter(|p| !p.is_empty()),
            entry.binary.as_deref().map(str::trim).filter(|b| is_plain_name(b)),
        ) else {
            plan.skipped.push(skip(Skip::Incomplete));
            continue;
        };
        let product_id = product.id.0.to_string();
        if installed(&product_id).as_deref() == Some(version.as_str()) {
            plan.skipped.push(skip(Skip::Current(version)));
            continue;
        }
        let pinned = format!("{package}@{version}");
        plan.steps.push(InstallStep {
            product: product_id,
            manifest_id: manifest_id.clone(),
            package: package.to_string(),
            version,
            integrity: integrity.to_string(),
            binary: binary.to_string(),
            pack: vec![
                "npm".into(),
                "pack".into(),
                pinned,
                "--pack-destination".into(),
                layout.staging.to_string_lossy().into_owned(),
                "--silent".into(),
            ],
        });
    }
    plan
}

/// The products this Host can install for the Cloud: the installed
/// products a cloud computer can run.
pub fn cloud_products() -> Vec<ProviderSpec> {
    po_providers::install();
    crate::agent::contract::provider_catalog::cloud_providers()
}

/// Whether `bytes` are what `integrity` (`sha512-<base64>`) promises.
pub fn verify_integrity(bytes: &[u8], integrity: &str) -> bool {
    let Some(expected) = sha512_digest(integrity) else {
        return false;
    };
    let actual = sha2::Sha512::digest(bytes);
    actual.as_slice() == expected.as_slice()
}

fn sha512_digest(integrity: &str) -> Option<Vec<u8>> {
    let encoded = integrity.trim().strip_prefix("sha512-")?;
    let digest = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
    (digest.len() == 64).then_some(digest)
}

/// `1.2.3`, `0.174.0`, `2.1.337-beta.1`: one exact version, never a range
/// or a tag.
fn is_exact_version(version: &str) -> bool {
    let (core, suffix) = match version.find(['-', '+']) {
        Some(at) => (&version[..at], Some(&version[at + 1..])),
        None => (version, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        && suffix.is_none_or(|suffix| {
            !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'+')
        })
}

/// A program name, not a path.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        && name != "."
        && name != ".."
}

/// Runs one command of the plan (`npm …`), returning its standard output.
pub trait Runner {
    fn run(&self, command: &[String]) -> Result<String, String>;
}

/// This computer's `npm`, run as the Host's own user.
pub struct Npm;

impl Runner for Npm {
    fn run(&self, command: &[String]) -> Result<String, String> {
        let (program, args) = command.split_first().ok_or("an empty command")?;
        let mut cmd = crate::platform::process::tool_command(program, args);
        let output = cmd
            .env("npm_config_update_notifier", "false")
            .env("npm_config_fund", "false")
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        let error = String::from_utf8_lossy(&output.stderr);
        let error = error.trim();
        let tail = &error[error.floor_char_boundary(error.len().saturating_sub(400))..];
        let step = args.first().map_or("", String::as_str);
        let status = output.status;
        Err(format!("{program} {step} failed ({status}): {tail}"))
    }
}

/// What happened to one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Installed { product: String, version: String },
    Failed { product: String, reason: String },
}

/// Carries out `plan`: each step is packed, checked and installed; a step
/// that fails leaves the others to run. The staging folder is emptied
/// after each step.
pub fn apply(plan: &InstallPlan, layout: &InstallLayout, runner: &dyn Runner) -> Vec<Outcome> {
    plan.steps
        .iter()
        .map(|step| {
            let outcome = install_one(step, layout, runner);
            let _ = std::fs::remove_dir_all(&layout.staging);
            match outcome.and_then(|()| write_receipt(layout, step)) {
                Ok(()) => Outcome::Installed {
                    product: step.product.clone(),
                    version: step.version.clone(),
                },
                Err(reason) => Outcome::Failed {
                    product: step.product.clone(),
                    reason,
                },
            }
        })
        .collect()
}

fn install_one(step: &InstallStep, layout: &InstallLayout, runner: &dyn Runner) -> Result<(), String> {
    std::fs::create_dir_all(&layout.staging).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&layout.prefix).map_err(|e| e.to_string())?;
    let packed = runner.run(&step.pack)?;
    let name = packed
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map(|line| Path::new(line).file_name().map(|n| n.to_owned()))
        .unwrap_or_default()
        .ok_or_else(|| format!("npm pack named no tarball for {}@{}", step.package, step.version))?;
    let tarball = layout.staging.join(name);
    let bytes = std::fs::read(&tarball).map_err(|e| e.to_string())?;
    if !verify_integrity(&bytes, &step.integrity) {
        return Err(format!(
            "Integrity mismatch for {}@{}",
            step.package, step.version
        ));
    }
    runner.run(&step.install(layout, &tarball)).map(|_| ())
}

#[cfg(test)]
#[path = "../../../../tests/regression/agent/unit/puppyone_host/host/steward_tests.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../tests/regression/agent/integration/puppyone_host/host/steward_apply_tests.rs"]
mod integration_tests;
