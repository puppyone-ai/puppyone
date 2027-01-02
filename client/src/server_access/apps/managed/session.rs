//! A local adapter owns a private, replaceable index of the current turn's
//! leases. No login credentials, tokens or tool arguments live in the index.
use super::invoke;
use crate::agent::contract::session_port::ComputerReference;
use crate::agent::contract::session_port::ComputerReferences;
use crate::application::computers::Device;
use crate::platform::process::{COMPUTER_CONTEXT_ENV, MANAGED_AGENT_ENV};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    path::Path,
};

pub use crate::platform::computer_context::ChatSession;
use crate::platform::computer_context::{INDEX, PREFIX};
const UNAVAILABLE: &str = "No active PuppyOne CLI context. No command was sent.";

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
            .filter(|ctx|ctx.0.is_some())
            .ok_or_else(|| "no_computer_scope: No active computer directory. Check the local private Chat scope and account status. No command was sent.".into()),
    )
}

impl Managed {
    #[cfg(feature = "test-support")]
    pub fn from_lease(lease: &super::Lease) -> Self {
        Self(Some(ComputerReferences::One(lease.reference.clone())))
    }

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

    fn directory(&self) -> Option<&ComputerReference> {
        self.0.as_ref()?.entries().first().filter(|r| r.directory)
    }

    pub async fn apps(
        &self,
        computer: &str,
    ) -> Result<crate::server_access::apps::Session, String> {
        let reference = self
            .0
            .as_ref()
            .and_then(|r| r.find(computer))
            .or_else(|| self.directory())
            .ok_or("not_allowed: Computer not selected for this chat.")?;
        let args = ["apps".into(), computer.into()];
        let (mut stream, data) = super::prepare_invocation(Path::new(&reference.endpoint), &args)
            .await
            .map_err(|e| super::InvocationError::Local(e).to_string())?;
        let mut reason = Vec::new();
        let status = super::exchange(&mut stream, &data, &mut Vec::new(), &mut reason)
            .await
            .map_err(|_| UNAVAILABLE)?;
        if status != 0 {
            if reference.directory && !reason.is_empty() {
                return Err(String::from_utf8_lossy(&reason).into_owned());
            }
            return Err("not_allowed: Apps unavailable for this selection.".into());
        }
        Ok(crate::server_access::apps::Session::ipc(stream))
    }

    pub async fn inspect(&self, alias: &str) -> Result<Listing, String> {
        if self.directory().is_some() {
            let mut rows = self.list().await?.into_iter().filter(|r| {
                if uuid::Uuid::try_parse(alias).is_ok() {
                    r.id.as_deref()
                        .is_some_and(|id| id.eq_ignore_ascii_case(alias))
                } else {
                    r.name == alias
                }
            });
            let row = rows
                .next()
                .ok_or("computer_not_found: Check the name or ID.")?;
            if rows.next().is_some() {
                return Err("computer_ambiguous: Specify the computer ID.".into());
            }
            return Ok(row);
        }
        self.list_selected(Some(alias))
            .await?
            .pop()
            .ok_or_else(|| "Computer not selected for this chat.".into())
    }

    pub async fn list(&self) -> Result<Vec<Listing>, String> {
        if let Some(entry) = self.directory() {
            let (mut buf, mut err) = (Vec::new(), Vec::new());
            let status = invoke(
                Path::new(&entry.endpoint),
                &["ls".into()],
                &mut buf,
                &mut err,
            )
            .await
            .map_err(|_| UNAVAILABLE)?;
            if status != 0 {
                return Err(if err.is_empty() {
                    UNAVAILABLE.into()
                } else {
                    String::from_utf8_lossy(&err).into_owned()
                });
            }
            return directory_rows(&buf);
        }
        self.list_selected(None).await
    }

    async fn list_selected(&self, alias: Option<&str>) -> Result<Vec<Listing>, String> {
        let Some(refs) = &self.0 else {
            return Ok(vec![]);
        };
        let mut rows = Vec::new();
        for r in refs.entries() {
            if alias.is_some_and(|name| name != r.alias) {
                continue;
            }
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

// Only the new authenticated directory endpoint returns attachments. Legacy
// one-target IPC still cannot inject a directory through a selected alias.
fn directory_rows(data: &[u8]) -> Result<Vec<Listing>, String> {
    #[derive(Deserialize)]
    struct Row {
        #[serde(flatten)]
        listing: Listing,
        attachments: Option<Vec<po_contracts::attached_devices::Attachment>>,
    }
    let rows: Vec<Row> = serde_json::from_slice(data).map_err(|_| UNAVAILABLE)?;
    rows.into_iter()
        .map(|mut r| {
            if r.listing.id.is_none() {
                return Err(UNAVAILABLE.into());
            }
            r.listing.attachments = r.attachments;
            Ok(r.listing)
        })
        .collect()
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Listing {
    pub name: String,
    pub os: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Only an owner catalog can supply attachments. A per-turn IPC response
    /// cannot inject directory data into the selected-chat listing.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<po_contracts::attached_devices::Attachment>>,
}

impl Listing {
    pub(super) fn selected(name: &str, platform: &str) -> Self {
        let os = match platform {
            "win32" | "windows" => "Windows",
            "darwin" | "macos" => "macOS",
            "linux" => "Linux",
            _ => "Unknown",
        };
        Self {
            name: name.into(),
            os: os.into(),
            kind: "personal".into(),
            status: "selected".into(),
            id: None,
            attachments: None,
        }
    }

    pub fn device(d: &Device) -> Self {
        let mut row = Self::selected(&d.name, &d.platform);
        if d.managed_by.is_some() || d.id.starts_with("vm:") {
            row.kind = "cloud".into();
        }
        row.id = Some(d.id.clone());
        row.attachments = d.attachments.clone();
        row.status = if d.inbound_paused == Some(true) || d.state == "paused" {
            "paused"
        } else if !d.online || d.state != "active" {
            "offline"
        } else {
            "online"
        }
        .into();
        row
    }
}

pub fn write_list(rows: &[Listing], json: bool, out: &mut impl Write) -> Result<(), String> {
    if json {
        let mut data = serde_json::to_value(rows).map_err(|e| e.to_string())?;
        for row in data.as_array_mut().unwrap() {
            if let Some(devices) = row.get("attachments").cloned() {
                row["resources"] = serde_json::json!({"devices":devices});
            }
        }
        serde_json::to_writer(&mut *out, &data).map_err(|e| e.to_string())?;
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
        "TYPE",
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
            r.kind,
            r.status,
            r.id.as_ref()
                .map(|id| format!(" {}", clean(id)))
                .unwrap_or_default()
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
