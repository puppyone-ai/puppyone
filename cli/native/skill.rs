//! The Agent sees a stable entry. The guide always travels with this executable.
use po_platform::platform::{paths, process};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

const GUIDE: &str = include_str!("guide.md");
const CHAT_ONLY: &str = "Personal computer access is disabled in this build.
Use only the current Chat scope. Run `puppyone ls --json` once and use
a listed ID or pinned alias. An @mention limits scope and grants nothing.
If unavailable, denied or pending approval, stop.
Example for a confirmed selection:
`puppyone -c Studio apps ls --available --json`. Read apps skill ID before
using `puppyone -c Studio run ID -- ARGS`. Never bypass a denied App.
Phones are host resources. Pinned aliases supply no phone directory
or control grant. Stop here for phone requests without a verified binding. Computer Use requires the
Cua Driver CLI (`cua-driver`) on the owning computer, never MCP.
iPhone Mirroring requires that Mac. Android requires verified ADB access or an
authorized mirror. Never substitute the current desktop.
Never sign in, change scope, substitute a machine, or retry an unknown outcome.
";
const ENTRY: &str = include_str!("../skills/puppyone/SKILL.md");
const SETUP: &str = include_str!("../skills/puppyone/references/setup.md");
const OWNER: &str = ".puppyone-native";
const SEEN: &str = ".puppyone-skill-v1";

pub(super) fn guide(out: &mut impl Write, version: &str) -> io::Result<()> {
    writeln!(out, "[puppyone:skill] usage guide v{version}")?;
    let text = if po_client::server_access::AVAILABLE {
        GUIDE
    } else {
        CHAT_ONLY
    };
    out.write_all(text.as_bytes())?;
    writeln!(out, "[puppyone:skill] end of guide v{version}")
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Mode {
    Ensure,
    Install,
    All,
    Uninstall,
}

impl Mode {
    pub(super) fn parse(args: &[String]) -> Option<Self> {
        match args {
            [s] if s == "ensure" => Some(Self::Ensure),
            [s] if s == "install" => Some(Self::Install),
            [s, flag] if s == "install" && flag == "--all" => Some(Self::All),
            [s] if s == "uninstall" => Some(Self::Uninstall),
            _ => None,
        }
    }
}

pub(super) fn manage(mode: Mode) -> io::Result<()> {
    if [process::MANAGED_AGENT_ENV, process::COMPUTER_CONTEXT_ENV]
        .iter()
        .any(|k| std::env::var_os(k).is_some())
    {
        return Err(io::Error::other(
            "Cannot change Agent settings in a managed session.",
        ));
    }
    let home = paths::home_dir();
    if !home.is_absolute() || home.parent().is_none() {
        return Err(io::Error::other("Cannot determine the user home."));
    }
    let mut error = None;
    for agent in [".agents", ".claude"] {
        let base = home.join(agent);
        if agent == ".claude" && mode != Mode::All && !base.try_exists()? {
            continue;
        }
        match register(&base, mode) {
            Ok(status) => println!("{agent}/skills/puppyone: {status}"),
            Err(e) => error = Some(io::Error::new(e.kind(), format!("{agent}: {e}"))),
        }
    }
    error.map_or(Ok(()), Err)
}

// Refuse symlinks, directory junctions and foreign files, including dangling links.
fn ordinary(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.is_symlink()
}

fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn digest(entry: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "puppyone-native-v1\n{:x}\n",
        Sha256::digest([entry, b"\0", SETUP.as_bytes()].concat())
    )
}

fn unchanged(target: &Path) -> io::Result<bool> {
    let refs = target.join("references");
    if !metadata(&refs)?.is_some_and(|m| ordinary(&m) && m.is_dir())
        || fs::read_dir(target)?.count() != 3
        || fs::read_dir(&refs)?.count() != 1
    {
        return Ok(false);
    }
    // Preserve earlier bootstraps. Only their exact files and receipts
    // qualify for uninstall, even if a customized entry has a matching marker.
    const PREVIOUS: &[(u64, &str)] = &[
        (
            1798,
            "puppyone-native-v1\n141e37aed3c31343cd83dbeb34eeba5a01fe5ee8d252eec1c547a76d60e71177\n",
        ), // 1.0.0
        (
            2172,
            "puppyone-native-v1\n2e96b1a01f6a59813cdc267f1f38fd78891dc0c794cf5d6616274a40c407e33c\n",
        ), // 1.1.0
    ];
    let entry = target.join("SKILL.md");
    if !metadata(&entry)?.is_some_and(|m| {
        ordinary(&m)
            && m.is_file()
            && (m.len() == ENTRY.len() as u64 || PREVIOUS.iter().any(|(len, _)| *len == m.len()))
    }) {
        return Ok(false);
    }
    let body = fs::read(entry)?;
    let receipt = digest(&body);
    if body != ENTRY.as_bytes() && !PREVIOUS.contains(&(body.len() as u64, receipt.as_str())) {
        return Ok(false);
    }
    for (name, body) in [(OWNER, receipt.as_str()), ("references/setup.md", SETUP)] {
        let path = target.join(name);
        if !metadata(&path)?
            .is_some_and(|m| ordinary(&m) && m.is_file() && m.len() == body.len() as u64)
            || fs::read(&path)? != body.as_bytes()
        {
            return Ok(false);
        }
    }
    Ok(true)
}

// Keep the per-host receipt outside the entry. Deleting an entry opts that
// host out of automatic reinstallation. A manual install can restore it.
fn register(base: &Path, mode: Mode) -> io::Result<&'static str> {
    let skills = base.join("skills");
    let receipt = base.join(SEEN);
    let target = skills.join("puppyone");
    for dir in [base, &skills] {
        match metadata(dir)? {
            Some(m) if !ordinary(&m) || !m.is_dir() => {
                return Ok("skipped (linked or non-directory path)");
            }
            None if mode == Mode::Uninstall => return Ok("absent"),
            None if dir == skills && mode == Mode::Ensure && metadata(&receipt)?.is_some() => {
                return Ok("disabled");
            }
            None => fs::create_dir(dir)?,
            _ => {}
        }
    }
    let seen = metadata(&receipt)?.is_some();
    if mode == Mode::Ensure && seen {
        return Ok("already registered or disabled");
    }
    let status = if let Some(m) = metadata(&target)? {
        if !ordinary(&m) || !m.is_dir() || !unchanged(&target)? {
            return Ok("skipped (existing or customized entry)");
        }
        if mode == Mode::Uninstall {
            for file in ["SKILL.md", "references/setup.md", OWNER] {
                fs::remove_file(target.join(file))?;
            }
            fs::remove_dir(target.join("references"))?;
            fs::remove_dir(&target)?;
            "removed"
        } else {
            "unchanged"
        }
    } else if mode == Mode::Uninstall {
        return Ok("absent");
    } else {
        // Claim a new directory exclusively. Publish SKILL.md last, atomically.
        fs::create_dir(&target)?;
        fs::create_dir(target.join("references"))?;
        fs::File::create_new(target.join("references/setup.md"))?.write_all(SETUP.as_bytes())?;
        fs::File::create_new(target.join(OWNER))?.write_all(digest(ENTRY.as_bytes()).as_bytes())?;
        let mut entry = tempfile::NamedTempFile::new_in(&target)?;
        entry.write_all(ENTRY.as_bytes())?;
        entry
            .persist_noclobber(target.join("SKILL.md"))
            .map_err(|e| e.error)?;
        "installed"
    };
    if !seen {
        fs::File::create_new(receipt)?;
    }
    Ok(status)
}

#[cfg(test)]
#[path = "../../tests/regression/computers/integration/po_app/computer_skill.rs"]
mod integration_tests;
