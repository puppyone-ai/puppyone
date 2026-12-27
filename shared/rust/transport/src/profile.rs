use std::path::{Path, PathBuf};

/// `hostServiceStateDir`: the Server's own state, beside the App's.
pub fn state_dir(app_data: &Path) -> PathBuf {
    app_data.join("host-service")
}

/// Native release capability, enabled by this workspace's .cargo/config.toml.
/// Deployment may narrow availability. It never opts a user into local sharing.
pub const AVAILABLE: bool = build_flag_on(option_env!("PUPPYONE_HOST_DEVICES_ENABLED"));

/// Only `1` turns the build flag on (`0`, `false` or an empty value do not).
const fn build_flag_on(value: Option<&str>) -> bool {
    match value {
        Some(text) => {
            let bytes = text.as_bytes();
            bytes.len() == 1 && bytes[0] == b'1'
        }
        None => false,
    }
}

/// Exclusive ownership of a local profile role. During concurrent subprocess
/// launches a fork can briefly retain a duplicate of the descriptor. Release
/// the lock at handoff even if that duplicate has not reached exec yet.
#[must_use]
pub struct ProfileLease(std::fs::File, Option<std::fs::File>);

impl Drop for ProfileLease {
    fn drop(&mut self) {
        let _ = self.0.unlock();
        if let Some(owner) = &self.1 {
            let _ = owner.unlock();
        }
    }
}

/// The OS releases this lock on exit, including after a crash. Keep the
/// handle alive through socket cleanup. A concurrent launcher simply attaches.
pub fn claim_server(root: &Path) -> std::io::Result<Option<ProfileLease>> {
    claim_profile(root, &crate::platform::paths::server_identity_root(root))
}

fn claim_profile(root: &Path, identity_root: &Path) -> std::io::Result<Option<ProfileLease>> {
    // Preserve the physical lock for old binaries. The logical lease spans
    // a profile switch, before any new engine or IPC listener can start.
    let Some(owner) = lock_file(identity_root, "host-profile.lock")? else {
        return Ok(None);
    };
    Ok(lock_file(&state_dir(root), "host-process.lock")?
        .map(|file| ProfileLease(file, Some(owner))))
}

/// Only an elected desktop owns a generation. Keep the lock through the
/// final heartbeat so an old process cannot close a successor's presence.
#[must_use]
pub struct ReporterLease {
    _lock: ProfileLease,
    generation: u64,
}

impl ReporterLease {
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// Allocate while holding the cross-process lock. Reusing an old generation
/// after an I/O error could delete newer sessions with a complete snapshot.
pub fn claim_reporter(dir: &Path) -> std::io::Result<Option<ReporterLease>> {
    let Some(file) = lock_file(dir, "status-reporter.lock")? else {
        return Ok(None);
    };
    let lock = ProfileLease(file, None);
    let path = dir.join("status-generation.txt");
    let current = match std::fs::read_to_string(&path) {
        Ok(s) => s
            .trim()
            .parse::<u64>()
            .map_err(|_| std::io::Error::other("Invalid publisher generation"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e),
    };
    let generation = current
        .checked_add(1)
        .ok_or_else(|| std::io::Error::other("Publisher generation exhausted"))?;
    crate::identity::save_private(&path, format!("{generation}\n").as_bytes())
        .map_err(std::io::Error::other)?;
    Ok(Some(ReporterLease {
        _lock: lock,
        generation,
    }))
}

fn lock_file(dir: &Path, name: &str) -> std::io::Result<Option<std::fs::File>> {
    crate::platform::fs::create_private_dir_all(dir)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(name))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_transport/profile.rs"]
mod unit_tests;

/// Preflight before publishing an upgrade, checked again under the registry
/// lock. Removed directories, redirects, home and volume roots are ineligible.
pub fn eligible_owner_path(root: &Path) -> bool {
    root.is_absolute()
        && root.parent().is_some()
        && !super::agent_session::is_home_directory(root)
        && std::fs::symlink_metadata(root)
            .is_ok_and(|m| m.is_dir() && !crate::platform::fs::is_redirect(&m))
        && crate::platform::paths::canonical_user_path(root).is_ok_and(|p| p == root)
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/integration/po_transport/profile.rs"]
mod integration_tests;
