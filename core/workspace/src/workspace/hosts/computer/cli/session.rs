//! A local adapter owns a private, replaceable index of the current turn's
//! leases. No login credentials, tokens or tool arguments live in the index.
use super::{ComputerShell, Target, fs, invoke};
use crate::agent::contract::session_port::ComputerReferences;
use crate::platform::{
    environment,
    process::{COMPUTER_CONTEXT_ENV, MANAGED_AGENT_ENV},
};
use crate::workspace::hosts::remote::Device;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::{self, Read, Write},
    path::Path,
};

const INDEX: &str = "selection.json";
const PREFIX: &str = "po-chat-";
const UNAVAILABLE: &str = "No active Computer CLI context. No command was sent.";

pub struct ChatSession(tempfile::TempDir);

impl ChatSession {
    pub(super) fn new() -> io::Result<Self> {
        let session = Self(
            tempfile::Builder::new()
                .prefix(PREFIX)
                .rand_bytes(20)
                .tempdir()?,
        );
        fs::set_private_dir_permissions(session.0.path())?;
        Ok(session)
    }

    pub(super) fn directory(&self) -> &Path {
        self.0.path()
    }

    pub fn open(readiness: &mut Value) -> io::Result<Self> {
        let session = Self::new()?;
        let dir = session
            .directory()
            .to_str()
            .ok_or(io::ErrorKind::InvalidData)?;
        let mut env = readiness
            .get("environment")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let path = env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
            .and_then(|(_, v)| v.as_str())
            .map(std::ffi::OsString::from)
            .unwrap_or_else(environment::search_path);
        let path = environment::computer_cli_path(&path)
            .and_then(|p| p.into_string().ok())
            .ok_or(io::ErrorKind::NotFound)?;
        env.retain(|k, _| {
            !k.eq_ignore_ascii_case("PATH") && !k.eq_ignore_ascii_case(COMPUTER_CONTEXT_ENV)
        });
        env.insert("PATH".into(), Value::String(path));
        env.insert(COMPUTER_CONTEXT_ENV.into(), Value::String(dir.into()));
        readiness["environment"] = Value::Object(env);
        Ok(session)
    }

    pub fn clear(&self) -> io::Result<()> {
        match std::fs::remove_file(self.0.path().join(INDEX)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    pub fn bind(&self, selection: &ComputerReferences) -> io::Result<()> {
        self.clear()?;
        if !selection.valid()
            || selection
                .entries()
                .iter()
                .any(|r| Path::new(&r.endpoint).parent() != self.0.path().parent())
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut file = tempfile::NamedTempFile::new_in(self.0.path())?;
        serde_json::to_writer(&mut file, selection)?;
        file.persist_noclobber(self.0.path().join(INDEX))?;
        Ok(())
    }
}

pub struct Managed(Option<ComputerReferences>);

/// Never restore an interactive login for a managed process, even if the
/// provider filtered one of the environment variables or the session ended.
pub fn managed() -> Option<Result<Managed, String>> {
    let dir = std::env::var_os(COMPUTER_CONTEXT_ENV);
    if dir.is_none() && std::env::var_os(MANAGED_AGENT_ENV).is_none() {
        return None;
    }
    Some(
        dir.as_deref()
            .and_then(|dir| Managed::load(Path::new(dir)).ok())
            .ok_or_else(|| UNAVAILABLE.into()),
    )
}

impl Managed {
    pub(super) fn load(dir: &Path) -> io::Result<Self> {
        if !dir.is_absolute()
            || !dir
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| s.strip_prefix(PREFIX))
                .is_some_and(|s| s.len() == 20 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
            || !dir.symlink_metadata()?.is_dir()
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let file = match std::fs::File::open(dir.join(INDEX)) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self(None)),
            Err(e) => return Err(e),
        };
        let refs: ComputerReferences = serde_json::from_reader(file.take(super::MAX_FRAME as u64))?;
        if !refs.valid()
            || refs
                .entries()
                .iter()
                .any(|r| Path::new(&r.endpoint).parent() != dir.parent())
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self(Some(refs)))
    }

    pub async fn execute(
        &self,
        computer: &str,
        script: &str,
        out: &mut (impl Write + Send),
        err: &mut (impl Write + Send),
    ) -> Result<u32, String> {
        let reference = self
            .0
            .as_ref()
            .and_then(|r| r.find(computer))
            .ok_or("Computer not selected for this chat. No command was sent.")?;
        let args = ["execute".into(), computer.into(), script.into()];
        invoke(Path::new(&reference.endpoint), &args, out, err)
            .await
            .map(|status| status as u32)
            .map_err(|e| e.to_string())
    }

    pub async fn list(&self) -> Result<Vec<Listing>, String> {
        let Some(refs) = &self.0 else {
            return Ok(vec![]);
        };
        let mut rows = Vec::new();
        for r in refs.entries() {
            let mut buf = Vec::new();
            let mut err = Vec::new();
            let path = Path::new(&r.endpoint);
            if matches!(path.try_exists(), Ok(false)) {
                continue;
            }
            let status = invoke(path, &["ls".into()], &mut buf, &mut err)
                .await
                .map_err(|e| e.to_string())?;
            if status == 0 {
                let row: Listing = serde_json::from_slice(&buf).map_err(|_| UNAVAILABLE)?;
                if row.name != r.alias {
                    return Err(UNAVAILABLE.into());
                }
                rows.push(row);
            }
        }
        Ok(rows)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Listing {
    pub name: String,
    pub os: String,
    pub shell: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl Listing {
    pub(super) fn selected(name: &str, platform: &str, shell: ComputerShell) -> Self {
        let os = match platform {
            "win32" | "windows" => "Windows",
            "darwin" | "macos" => "macOS",
            "linux" => "Linux",
            _ => "Unknown",
        };
        let shell = match shell {
            ComputerShell::Project => "sh",
            ComputerShell::PowerShell => "PowerShell",
            ComputerShell::Posix if os == "macOS" => "zsh",
            ComputerShell::Posix => "sh",
            ComputerShell::Multiple => "varies",
        };
        Self {
            name: name.into(),
            os: os.into(),
            shell: shell.into(),
            status: "selected".into(),
            id: None,
        }
    }

    pub fn device(d: &Device) -> Self {
        let mut scopes = Target::device(d)
            .into_iter()
            .chain(d.folders.iter().filter_map(|f| Target::resolve(d, &f.id)))
            .map(|t| t.shell);
        let first = scopes.next();
        let shell = first
            .filter(|s| scopes.all(|other| other == *s))
            .unwrap_or(ComputerShell::Multiple);
        let mut row = Self::selected(&d.name, &d.platform, shell);
        row.id = Some(d.id.clone());
        row.status = if d.inbound_paused == Some(true) || d.state == "paused" {
            "paused"
        } else if !d.online || d.state != "active" {
            "offline"
        } else {
            "online"
        }
        .into();
        if first.is_none() {
            row.shell = "-".into();
        }
        row
    }
}

pub fn write_list(rows: &[Listing], json: bool, out: &mut impl Write) -> Result<(), String> {
    if json {
        serde_json::to_writer(&mut *out, rows).map_err(|e| e.to_string())?;
        return writeln!(out).map_err(|e| e.to_string());
    }
    let clean = |s: &str| {
        s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
    };
    let show_ids = rows.iter().any(|r| r.id.is_some());
    writeln!(
        out,
        "{:<22} {:<10} {:<12} {:<10}{}",
        "NAME",
        "OS",
        "SHELL",
        "STATUS",
        if show_ids { " ID" } else { "" }
    )
    .map_err(|e| e.to_string())?;
    for r in rows {
        writeln!(
            out,
            "{:<22} {:<10} {:<12} {:<10}{}",
            clean(&r.name),
            r.os,
            r.shell,
            r.status,
            r.id.as_ref()
                .map(|id| format!(" {}", clean(id)))
                .unwrap_or_default()
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
