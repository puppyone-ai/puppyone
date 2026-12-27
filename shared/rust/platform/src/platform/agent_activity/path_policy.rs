//! Port of `security/activity-path-policy.mjs`: a candidate becomes public
//! only as a path inside the session's canonical workspace root. Symlinks
//! are resolved first, so a link cannot reveal or claim a file outside it;
//! a write-like target that does not exist yet resolves through its nearest
//! existing ancestor.
use super::{Access, PublicTarget, bounded_path};
use std::path::{Component, Path, PathBuf};

pub fn resolve(path: &str, access: Access, cwd: &str, root: &Path) -> Option<PublicTarget> {
    let root_text = root.to_str()?;
    if !bounded_path(path) || !bounded_path(cwd) || !bounded_path(root_text) || !root.is_absolute()
    {
        return None;
    }
    let canonical_root = std::fs::canonicalize(root).ok()?;
    let candidate = Path::new(path);
    let absolute = if candidate.is_absolute() {
        normalize(candidate)
    } else {
        normalize(&Path::new(cwd).join(candidate))
    };
    let canonical = canonicalize_target(&absolute, access)?;
    let relative = canonical.strip_prefix(&canonical_root).ok()?;
    if relative.as_os_str().is_empty() {
        return None;
    }
    let parts: Vec<&str> = relative
        .components()
        .map(|c| match c {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let relative = parts.join("/");
    bounded_path(&relative).then_some(PublicTarget { relative, access })
}

fn canonicalize_target(absolute: &Path, access: Access) -> Option<PathBuf> {
    if let Ok(path) = std::fs::canonicalize(absolute) {
        return Some(path);
    }
    if !access.write_like() {
        return None;
    }
    let mut missing = Vec::new();
    let mut cursor = absolute.to_path_buf();
    loop {
        let name = cursor.file_name()?.to_owned();
        missing.push(name);
        cursor = cursor.parent()?.to_path_buf();
        if let Ok(parent) = std::fs::canonicalize(&cursor) {
            return Some(missing.iter().rev().fold(parent, |p, part| p.join(part)));
        }
    }
}

/// `path.normalize`: `.` and `..` resolved lexically.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/agent_activity/path_policy.rs"]
mod integration_tests;
