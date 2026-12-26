use std::path::{Path, PathBuf};

/// `hostServiceStateDir`: the host's own state, beside the App's.
pub fn state_dir(app_data: &Path) -> PathBuf {
    app_data.join("host-service")
}
