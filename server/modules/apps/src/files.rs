//! A private file root is an explicit owner grant, never a host path from argv.
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use po_contracts::apps::{Error, Invocation};
use po_platform::platform::fs::{open_nofollow_read, single_link_file};
use po_server_ports::apps::Entry;
use std::{
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;

const DENIED: Error = Error::PermissionDenied;
const BAD: Error = Error::InvalidRequest;
const LIMIT: usize = 4 * 1024 * 1024;
pub const OPS: &[&str] = &["read", "list", "stat", "write", "mkdir", "remove"];
pub fn operation(req: &Invocation) -> Option<&'static str> {
    match req.args.first()?.as_str() {
        "cat" | "read" => Some("read"),
        "ls" | "list" => Some("list"),
        "stat" => Some("stat"),
        "write" => Some("write"),
        "mkdir" => Some("mkdir"),
        "rm" | "remove" => Some("remove"),
        _ => None,
    }
}
fn resolve(dir: &Dir, raw: &str) -> Result<PathBuf, Error> {
    let name = raw.strip_prefix('/').unwrap_or(raw);
    if name.contains(['\\', ':']) || name.starts_with('/') || raw.is_empty() {
        return Err(DENIED);
    }
    if name.is_empty() || name == "." {
        return Ok(".".into());
    }
    let mut rel = PathBuf::new();
    for comp in Path::new(name).components() {
        let Component::Normal(part) = comp else {
            return Err(DENIED);
        };
        rel.push(part);
        match dir.symlink_metadata(&rel) {
            Ok(m) if !m.is_file() && !m.is_dir() => return Err(DENIED),
            Ok(m) if m.is_file() && !single_link_file(&m) => return Err(DENIED),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(DENIED),
            _ => {}
        }
    }
    if rel.as_os_str().is_empty() {
        return Err(DENIED);
    }
    Ok(rel)
}
pub fn prepare(req: &Invocation, root: &Path) -> Result<Entry, Error> {
    let op = operation(req).ok_or(Error::UnsupportedOperation)?;
    if req.workdir.is_some() || !req.env.is_empty() || (op == "write") != req.interactive {
        return Err(BAD);
    }
    let path = match req.args.as_slice() {
        [_, s] => s.as_str(),
        [_] if op == "list" => "/",
        _ => return Err(BAD),
    };
    let dir = Dir::open_ambient_dir(root, ambient_authority()).map_err(|_| DENIED)?;
    let rel = resolve(&dir, path)?;
    Ok(Entry::Builtin(Box::new(move |input| {
        let failed = |_| Error::Unavailable;
        let mut output = Vec::new();
        match op {
            "list" => {
                let mut names = vec![];
                let mut total = 0;
                for item in dir.read_dir(rel).map_err(failed)? {
                    let name = item
                        .map_err(failed)?
                        .file_name()
                        .into_string()
                        .map_err(|_| BAD)?;
                    total += name.len() + 1;
                    if total > LIMIT || names.len() >= 16384 || name.chars().any(char::is_control) {
                        return Err(BAD);
                    }
                    names.push(name);
                }
                names.sort();
                for name in names {
                    writeln!(output, "{name}").map_err(failed)?;
                }
            }
            "stat" => {
                let m = dir.symlink_metadata(rel).map_err(failed)?;
                output = serde_json::json!({"directory":m.is_dir(),"size":m.len()})
                    .to_string()
                    .into_bytes()
            }
            "read" => {
                if !dir.symlink_metadata(&rel).map_err(failed)?.is_file() {
                    return Err(DENIED);
                }
                let file = open_nofollow_read(&dir, &rel).map_err(failed)?;
                if !single_link_file(&file.metadata().map_err(failed)?) {
                    return Err(DENIED);
                }
                file.take((LIMIT + 1) as u64)
                    .read_to_end(&mut output)
                    .map_err(failed)?;
                if output.len() > LIMIT {
                    return Err(BAD);
                }
            }
            "write" => {
                let temp = rel.with_file_name(format!(".po-{}", Uuid::new_v4()));
                let mut f = dir
                    .open_with(&temp, OpenOptions::new().create_new(true).write(true))
                    .map_err(failed)?;
                let result = f.write_all(&input).and_then(|_| f.sync_all());
                drop(f);
                if result.and_then(|_| dir.rename(&temp, &dir, &rel)).is_err() {
                    let _ = dir.remove_file(temp);
                    return Err(Error::Unavailable);
                }
            }
            "mkdir" => dir.create_dir(rel).map_err(failed)?,
            "remove" => dir.remove_file(rel).map_err(failed)?,
            _ => return Err(BAD),
        }
        Ok(output)
    })))
}
