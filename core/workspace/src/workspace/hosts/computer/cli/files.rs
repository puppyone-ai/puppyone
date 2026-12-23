//! The model selects a label within the pinned turn. Local paths, credentials
//! and unrestricted Desktop connections never enter this interface.
use super::{Hosts, MAX_FRAME, Target};
use crate::workspace::hosts::{
    lines::HostError,
    protocol::{Entry, Request, relative_path},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;

pub(super) async fn request(
    hosts: &Hosts,
    reads: &[(String, Target)],
    op: &str,
    args: &[String],
) -> Result<Vec<u8>, String> {
    const BAD: &str = "Select one shared folder and use a relative path.";
    const LIMIT: &str = "Result too large. Select a smaller folder or file.";
    if reads.is_empty() {
        return Err("No readable folder in this selection. No connection attempted.".into());
    }
    let failure = |e: HostError| {
        format!(
            "Files request failed ({}). Check sharing and version support. Do not retry via shell.",
            e.code
        )
    };
    let data = match (op, args) {
        ("folders", []) => {
            let devices = hosts.catalog().await.map_err(failure)?;
            if reads
                .iter()
                .any(|(_, t)| !devices.iter().any(|d| t.matches(d, &t.folder)))
            {
                return Err("Selection changed. Select the computer again.".into());
            }
            json!({"folders":reads.iter().map(|(name,_)|name).collect::<Vec<_>>()})
        }
        ("ls", [folder]) | ("ls" | "read", [folder, _]) => {
            let mut matches = reads.iter().filter(|(name, _)| name == folder);
            let (_, target) = matches.next().ok_or(BAD)?;
            if matches.next().is_some() {
                return Err(BAD.into());
            }
            let path = relative_path(args.get(1).map_or("", String::as_str), op == "ls")?;
            if op == "ls" {
                let reply = hosts
                    .computer_read(target, Request::List { path })
                    .await
                    .map_err(failure)?;
                let rows: Vec<Entry> = serde_json::from_value(reply["entries"].clone())
                    .map_err(|_| "Invalid listing")?;
                let truncated = rows.len() > 512 || reply["incomplete"] == true;
                let entries: Vec<_> = rows
                    .iter()
                    .take(512)
                    .map(|e| json!({"name":e.name,"kind":e.kind}))
                    .collect();
                json!({"entries":entries,"incomplete":truncated})
            } else {
                let reply = hosts
                    .computer_read(target, Request::Read { path })
                    .await
                    .map_err(failure)?;
                let encoded = reply["content_base64"].as_str().ok_or("Invalid file")?;
                if encoded.len() > MAX_FRAME {
                    return Err(LIMIT.into());
                }
                let bytes = STANDARD.decode(encoded).map_err(|_| "Invalid file")?;
                let text =
                    std::str::from_utf8(&bytes).map_err(|_| "Only UTF-8 text is supported.")?;
                json!({"text":text})
            }
        }
        _ => return Err(BAD.into()),
    };
    let bytes = serde_json::to_vec(&data).map_err(|_| "Invalid response")?;
    if bytes.len() > MAX_FRAME {
        return Err(LIMIT.into());
    }
    Ok(bytes)
}
