//! Local VM desktop capability (`code-layout.md`): registry of workspaces
//! Computer Mode presents as on-device computers, plus strict three-OS `imp`
//! dispatch for local desktop VM engines (Lima/VZ on macOS, Lima/QEMU on Linux,
//! explicit `Unsupported` on Windows until WSL2/Hyper-V backend lands).
use crate::platform::{paths, unsupported::Availability};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, SystemTime},
};

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod imp;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod imp;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod imp;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
#[path = "unsupported.rs"]
mod imp;

mod guest;
pub use guest::install_guest_server;

/// `LocalComputerStatus`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    #[default]
    Asleep,
    Provisioning,
    Stopped,
    Error,
}

/// `LocalComputerEngine`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Lima,
    #[default]
    Managed,
}

/// `LocalComputerRecord`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub name: String,
    pub workspace_path: String,
    pub instance_name: String,
    pub engine: Engine,
    pub status: Status,
    pub desktop_ready: bool,
    pub vnc_port: Option<u16>,
    pub status_detail: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl Record {
    /// Asleep or stopped: nothing runs, its files stay readable.
    pub fn asleep(&self) -> bool {
        matches!(self.status, Status::Asleep | Status::Stopped)
    }
}

/// Runtime capability availability for local VM desktops on this OS.
pub fn availability() -> Availability {
    imp::availability()
}

/// `LocalComputerRuntimeInfo`: whether this computer can give a computer a
/// desktop (`limactl` found) or only manages its workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Runtime {
    pub limactl: Option<PathBuf>,
}

impl Runtime {
    pub fn available(&self) -> bool {
        self.limactl.is_some()
    }

    pub fn engine(&self) -> Engine {
        if self.available() {
            Engine::Lima
        } else {
            Engine::Managed
        }
    }

    /// Detects a local VM runtime for the current platform via `imp`.
    pub fn detect() -> Self {
        imp::detect_runtime()
    }
}

/// Where the registry lives.
pub fn directory() -> PathBuf {
    super::data_dir().join("local-computers")
}

/// `normalizeComputerWorkspacePath`: one path, without verbatim prefix or
/// trailing separators.
pub fn normalize_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.len() <= 1 {
        return trimmed.to_owned();
    }
    let cleaned = paths::strip_verbatim(Path::new(trimmed));
    let raw = cleaned.to_string_lossy();
    raw.trim_end_matches(['/', '\\']).to_owned()
}

/// `local-computer-store`: `registry.v1.json`, written whole and atomically.
#[derive(Debug)]
pub struct Registry {
    path: PathBuf,
    computers: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRegistry {
    version: u32,
    #[serde(default)]
    computers: Vec<serde_json::Value>,
}

const VERSION: u32 = 1;

impl Registry {
    /// The registry in `dir`, empty when it is missing or unreadable.
    pub fn open(dir: &Path) -> Self {
        let path = dir.join("registry.v1.json");
        let computers = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<StoredRegistry>(&bytes).ok())
            .map(|stored| normalize(stored.computers))
            .unwrap_or_default();
        Self { path, computers }
    }

    pub fn computers(&self) -> &[Record] {
        &self.computers
    }

    pub fn get(&self, id: &str) -> Option<&Record> {
        self.computers.iter().find(|c| c.id == id)
    }

    /// `findLocalComputerForPath`.
    pub fn for_path(&self, path: &str) -> Option<&Record> {
        let target = paths::canonical_identity_key(Path::new(path));
        if target.is_empty() {
            return None;
        }
        self.computers
            .iter()
            .find(|c| paths::canonical_identity_key(Path::new(&c.workspace_path)) == target)
    }

    /// `register`: the computer of `workspace` (canonical), created or named
    /// again; it starts running or asleep.
    pub fn register(
        &mut self,
        workspace: &Path,
        name: Option<&str>,
        engine: Engine,
        start_now: bool,
    ) -> std::io::Result<Record> {
        let workspace_path = normalize_path(&workspace.to_string_lossy());
        let now = timestamp(SystemTime::now());
        let existing = self.for_path(&workspace_path).cloned();
        let id = existing
            .as_ref()
            .map(|c| c.id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .or_else(|| existing.as_ref().map(|c| c.name.clone()))
            .unwrap_or_else(|| base_name(&workspace_path, &id));
        let record = Record {
            instance_name: existing
                .as_ref()
                .map(|c| c.instance_name.clone())
                .unwrap_or_else(|| instance_name(&id)),
            engine: existing.as_ref().map_or(engine, |c| c.engine),
            status: if start_now {
                Status::Running
            } else {
                Status::Asleep
            },
            desktop_ready: existing.as_ref().is_some_and(|c| c.desktop_ready),
            vnc_port: existing.as_ref().and_then(|c| c.vnc_port),
            status_detail: None,
            created_at: existing
                .as_ref()
                .map_or_else(|| now.clone(), |c| c.created_at.clone()),
            updated_at: now,
            id,
            name,
            workspace_path,
        };
        match self.computers.iter_mut().find(|c| c.id == record.id) {
            Some(slot) => *slot = record.clone(),
            None => self.computers.push(record.clone()),
        }
        self.save()?;
        Ok(record)
    }

    /// Changes the computer `id`, stamps it, and saves.
    pub fn update(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut Record),
    ) -> std::io::Result<Option<Record>> {
        let Some(record) = self.computers.iter_mut().find(|c| c.id == id) else {
            return Ok(None);
        };
        change(record);
        record.updated_at = timestamp(SystemTime::now());
        let record = record.clone();
        self.save()?;
        Ok(Some(record))
    }

    pub fn remove(&mut self, id: &str) -> std::io::Result<Option<Record>> {
        let Some(index) = self.computers.iter().position(|c| c.id == id) else {
            return Ok(None);
        };
        let record = self.computers.remove(index);
        self.save()?;
        Ok(Some(record))
    }

    fn save(&self) -> std::io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let body = serde_json::to_vec_pretty(&serde_json::json!({
            "version": VERSION,
            "computers": self.computers,
        }))?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        std::io::Write::write_all(&mut file, &body)?;
        std::io::Write::write_all(&mut file, b"\n")?;
        file.persist(&self.path).map_err(|e| e.error)?;
        Ok(())
    }
}

fn normalize(entries: Vec<serde_json::Value>) -> Vec<Record> {
    let mut seen = std::collections::HashSet::new();
    entries
        .into_iter()
        .filter_map(|entry| {
            let field = |key: &str| {
                entry
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            };
            let id = field("id")?;
            let workspace_path = normalize_path(&field("workspacePath")?);
            let status = entry
                .get("status")
                .and_then(|s| serde_json::from_value::<Status>(s.clone()).ok())
                .unwrap_or_default();
            let now = timestamp(SystemTime::now());
            Some(Record {
                name: field("name").unwrap_or_else(|| base_name(&workspace_path, &id)),
                instance_name: field("instanceName")
                    .unwrap_or_else(|| format!("p1-{}", id.chars().take(12).collect::<String>())),
                engine: entry
                    .get("engine")
                    .and_then(|e| serde_json::from_value(e.clone()).ok())
                    .unwrap_or_default(),
                status: if status == Status::Provisioning {
                    Status::Asleep
                } else {
                    status
                },
                desktop_ready: entry.get("desktopReady") == Some(&serde_json::Value::Bool(true)),
                vnc_port: entry
                    .get("vncPort")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|p| u16::try_from(p).ok())
                    .filter(|p| *p > 0),
                status_detail: field("statusDetail"),
                created_at: field("createdAt").unwrap_or_else(|| now.clone()),
                updated_at: field("updatedAt").unwrap_or(now),
                id,
                workspace_path,
            })
        })
        .filter(|record| {
            seen.insert(paths::canonical_identity_key(Path::new(
                &record.workspace_path,
            )))
        })
        .collect()
}

fn base_name(workspace_path: &str, id: &str) -> String {
    Path::new(workspace_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| id.to_owned())
}

fn instance_name(id: &str) -> String {
    format!(
        "p1-{}",
        id.chars()
            .filter(|c| *c != '-')
            .take(10)
            .collect::<String>()
    )
}

fn timestamp(at: SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(at).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// `buildLimaConfigYaml`: two CPUs, 2 GiB, the workspace writable at
/// `/workspace`, and a desktop (Xvfb, fluxbox, x11vnc on `:5900`) forwarded
/// to `vnc_port` on loopback. VZ and VirtioFS on macOS, QEMU elsewhere.
pub fn lima_config(workspace: &Path, vnc_port: u16) -> String {
    let vm_type = imp::vm_type();
    let mount_type = imp::mount_type();
    let location = serde_json::to_string(&workspace.to_string_lossy()).unwrap_or_default();
    [
        format!(r#"vmType: "{vm_type}""#),
        format!(r#"mountType: "{mount_type}""#),
        // Import image URLs and checksums only. The full desktop template
        // also shares the Mac home, outside the selected workspace.
        "minimumLimaVersion: 2.0.0".into(),
        "base:".into(),
        "  - template:_images/ubuntu-24.04".into(),
        "containerd:".into(),
        "  system: false".into(),
        "  user: false".into(),
        "ssh:".into(),
        "  loadDotSSHPubKeys: false".into(),
        "cpus: 2".into(),
        r#"memory: "2GiB""#.into(),
        r#"disk: "16GiB""#.into(),
        "mounts:".into(),
        format!("  - location: {location}"),
        r#"    mountPoint: "/workspace""#.into(),
        "    writable: true".into(),
        "portForwards:".into(),
        "  - guestPort: 5900".into(),
        format!("    hostPort: {vnc_port}"),
        r#"    hostIP: "127.0.0.1""#.into(),
        // Only the explicit desktop is published. Never forward arbitrary
        // listeners a task starts in the Guest back to the host.
        "  - guestIP: 0.0.0.0".into(),
        "    proto: any".into(),
        "    ignore: true".into(),
        "provision:".into(),
        "  - mode: system".into(),
        "    script: |".into(),
        "      #!/bin/bash".into(),
        "      set -eux -o pipefail".into(),
        "      export DEBIAN_FRONTEND=noninteractive".into(),
        "      if ! command -v x11vnc >/dev/null 2>&1; then".into(),
        "        apt-get update && apt-get install -y --no-install-recommends xvfb fluxbox x11vnc xterm".into(),
        "      fi".into(),
        "      cat >/etc/systemd/system/p1-desktop.service <<'EOF'".into(),
        "      [Unit]".into(),
        "      Description=PuppyOne Computer Desktop".into(),
        "      After=network.target".into(),
        "      [Service]".into(),
        "      Type=simple".into(),
        "      User={{.User}}".into(),
        "      ExecStart=/bin/bash -lc 'Xvfb :99 -screen 0 1280x800x24 & sleep 1; DISPLAY=:99 fluxbox & exec x11vnc -display :99 -localhost -forever -shared -nopw -rfbport 5900'".into(),
        "      Restart=always".into(),
        "      [Install]".into(),
        "      WantedBy=multi-user.target".into(),
        "      EOF".into(),
        "      systemctl daemon-reload && systemctl enable --now p1-desktop.service".into(),
        "probes:".into(),
        "  - mode: readiness".into(),
        "    description: PuppyOne desktop RFB greeting".into(),
        "    script: |".into(),
        "      #!/bin/bash".into(),
        "      mountpoint -q /workspace && test -w /workspace || exit 1".into(),
        "      for try in {1..30}; do".into(),
        "        if read -r -t 2 line </dev/tcp/127.0.0.1/5900 && [[ $line == RFB\\ 003.* ]]; then exit 0; fi".into(),
        "        sleep 1".into(),
        "      done".into(),
        "      exit 1".into(),
        String::new(),
    ]
    .join("\n")
}

/// A free loopback port for a computer's screen.
pub fn free_port() -> std::io::Result<u16> {
    Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port())
}

/// How `limactl` runs (`execFileAsync`): replaced in tests.
pub trait Limactl: Send + Sync {
    fn run(&self, args: &[&str], timeout: Duration) -> Result<(), String>;

    fn run_private(&self, _: &[&str], _: &[u8], _: Duration) -> Result<(), String> {
        Err("Guest enrollment requires private standard input.".into())
    }
}

/// `limactl` at its path, bounded by `timeout`.
pub struct LimactlAt(pub PathBuf);
impl Limactl for LimactlAt {
    fn run_private(&self, args: &[&str], input: &[u8], timeout: Duration) -> Result<(), String> {
        let cancel = AtomicBool::new(false);
        super::process::run(&self.0, args, &std::env::temp_dir(), Some(input), timeout, &cancel)
            .map(|_| ())
            .map_err(|_| "Guest Server installation failed.".to_owned())
    }

    fn run(&self, args: &[&str], timeout: Duration) -> Result<(), String> {
        let cancel = AtomicBool::new(false);
        super::process::run(&self.0, args, &std::env::temp_dir(), None, timeout, &cancel)
            .map(|_| ())
    }
}

/// `runDesktopProvisioning`: writes the instance's config (its screen on
/// `vnc_port`) and starts it, which first provisions the desktop.
/// Allow image download and package installation to finish. Lima owns the
/// readiness deadline and can report its error before our process deadline.
pub fn provision(
    limactl: &dyn Limactl,
    record: &Record,
    vnc_port: u16,
    dir: &Path,
) -> Result<(), String> {
    let config_dir = dir.join("instances").join(&record.id);
    std::fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;
    let config = config_dir.join("lima.yaml");
    std::fs::write(
        &config,
        lima_config(Path::new(&record.workspace_path), vnc_port),
    )
    .map_err(|e| e.to_string())?;
    let name = format!("--name={}", record.instance_name);
    let config = config.to_string_lossy().into_owned();
    limactl.run(
        &["start", "--tty=false", "--timeout=20m", &name, &config],
        Duration::from_secs(21 * 60),
    )
}

/// Starts an instance whose desktop is provisioned.
pub fn start(limactl: &dyn Limactl, record: &Record) -> Result<(), String> {
    limactl.run(
        &["start", "--tty=false", "--timeout=4m", &record.instance_name],
        Duration::from_secs(5 * 60),
    )
}

/// `stopLimaInstanceIfNeeded`: stops the instance of a Lima computer with a
/// desktop; one already stopped or never made is fine.
pub fn stop(limactl: &dyn Limactl, record: &Record) {
    if record.engine == Engine::Lima && record.desktop_ready {
        let _ = limactl.run(
            &["stop", &record.instance_name],
            Duration::from_secs(120),
        );
    }
}

/// The detail kept when a desktop cannot start: its first 240 characters.
pub fn failure_detail(error: &str) -> String {
    error.chars().take(240).collect()
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/local_vm/mod.rs"]
mod integration_tests;

#[cfg(all(test, target_os = "macos", feature = "live-tests"))]
#[path = "../../../../../../tests/regression/platform/live/po_platform/local_vm.rs"]
mod e2e_live_tests;
