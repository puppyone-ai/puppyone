use std::path::{Path, PathBuf};

/// `hostServiceStateDir`: the Server's own state, beside the App's.
pub fn state_dir(app_data: &Path) -> PathBuf {
    app_data.join("host-service")
}

/// `HOST_DEVICES_AVAILABLE` (`shared/host-contract/rollout.mjs`, v0.4.4
/// a0eff5ea4): the release gate the window and PuppyOne Server share. Off by
/// default; enable at build time with exactly `PUPPYONE_HOST_DEVICES_ENABLED=1` so a
/// saved experiment choice cannot bypass it in default builds.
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

/// Returns a strictly monotonic generation counter persisted under `dir`, so
/// every PuppyOne Window restart increments `generation` even when in-memory
/// session `revision` counters restart from 0.
pub fn next_status_generation(dir: &Path) -> u64 {
    let path = dir.join("status-generation.txt");
    let current = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let next = current.saturating_add(1).max(1);
    let _ = std::fs::create_dir_all(dir);
    let _ = crate::identity::save_private(&path, format!("{next}\n").as_bytes());
    next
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
