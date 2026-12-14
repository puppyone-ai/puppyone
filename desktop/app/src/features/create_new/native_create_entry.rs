//! Native creation port: immutable request, one result, capability-scoped I/O.
use super::create_entry_menu_registry::Entry;
use crate::{model::Node, workspace::Workspace};
use std::{path::PathBuf, sync::Arc};
pub type Created = Result<(PathBuf, Result<Vec<Node>, String>), String>;
pub fn create(
    workspace: Arc<Workspace>,
    parent: PathBuf,
    name: String,
    kind: Entry,
) -> async_channel::Receiver<Created> {
    let (tx, rx) = async_channel::bounded(1);
    crate::localization::spawn(move || {
        let result = workspace
            .create_entry(&parent, &name, kind == Entry::Folder, kind.initial_text())
            .map(|path| (path, workspace.list(&parent).map_err(|e| e.to_string())))
            .map_err(|e| e.to_string());
        let _ = tx.send_blocking(result);
    });
    rx
}

/// `Untitled.md`, else `Untitled 2.md`, `Untitled 3.md`, …: the first name
/// `taken` does not hold, compared without case as most file systems do.
pub fn untitled_name(kind: Entry, taken: &[String]) -> String {
    let taken: std::collections::HashSet<String> = taken.iter().map(|n| n.to_lowercase()).collect();
    let ext = kind.extension();
    (1..)
        .map(|n| match n {
            1 => format!("Untitled{ext}"),
            n => format!("Untitled {n}{ext}"),
        })
        .find(|name| !taken.contains(&name.to_lowercase()))
        .unwrap_or_default()
}

/// Makes the next free `Untitled` file of `kind` in `parent`. Someone else
/// may take that name first, so a refused name moves on to the next one.
#[cfg(test)]
pub fn create_untitled(
    workspace: Arc<Workspace>,
    parent: PathBuf,
    kind: Entry,
) -> async_channel::Receiver<Created> {
    create_untitled_in(workspace, parent, kind, None)
}

/// Makes the next free `Untitled` file of `kind` in `parent`, optionally using
/// the Explorer's already-loaded sibling listing (`known_children`) to avoid
/// redundant remote directory round-trips.
///
/// Only `ErrorKind::AlreadyExists` advances to the next `Untitled N` name;
/// network, permission, or lease failures return immediately without retrying
/// three times.
pub fn create_untitled_in(
    workspace: Arc<Workspace>,
    parent: PathBuf,
    kind: Entry,
    known_children: Option<Vec<Node>>,
) -> async_channel::Receiver<Created> {
    let (tx, rx) = async_channel::bounded(1);
    crate::localization::spawn(move || {
        let mut seeded = known_children.is_some();
        let mut existing = known_children;
        let mut taken: Vec<String> = match &existing {
            Some(nodes) => nodes.iter().map(|n| n.name.clone()).collect(),
            None => workspace
                .list(&parent)
                .map(|nodes| nodes.into_iter().map(|n| n.name).collect())
                .unwrap_or_default(),
        };
        let remote = workspace.local_root().is_none();
        let text = kind.initial_text();
        let mut result = Err(String::new());
        for _ in 0..4 {
            let name = untitled_name(kind, &taken);
            match workspace.create_entry(&parent, &name, false, text) {
                Ok(path) => {
                    let listing = if remote && let Some(mut nodes) = existing.take() {
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .ok()
                            .and_then(|d| i64::try_from(d.as_millis()).ok());
                        nodes.retain(|n| n.path != path);
                        nodes.push(Node {
                            name,
                            folder: false,
                            path: path.clone(),
                            size: Some(text.len() as u64),
                            modified_ms: now_ms,
                            ..Default::default()
                        });
                        nodes.sort_by(|a, b| {
                            b.folder
                                .cmp(&a.folder)
                                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                                .then_with(|| a.name.cmp(&b.name))
                        });
                        Ok(nodes)
                    } else {
                        workspace.list(&parent).map_err(|e| e.to_string())
                    };
                    result = Ok((path, listing));
                    break;
                }
                Err(e) if e.kind == crate::workspace::ErrorKind::AlreadyExists => {
                    result = Err(e.to_string());
                    if std::mem::replace(&mut seeded, false)
                        && let Ok(fresh) = workspace.list(&parent)
                    {
                        taken = fresh.iter().map(|n| n.name.clone()).collect();
                        existing = Some(fresh);
                    }
                    if !taken.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                        taken.push(name);
                    }
                }
                Err(e) => {
                    result = Err(e.to_string());
                    break;
                }
            }
        }
        let _ = tx.send_blocking(result);
    });
    rx
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workspace/integration/po_app/create_new/native_create_entry.rs"]
mod integration_tests;
