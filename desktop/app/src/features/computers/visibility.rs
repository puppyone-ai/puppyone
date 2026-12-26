//! Local sidebar preferences never change discovery, credentials or grants.
//! A marker per DeviceId avoids overwriting another window's preferences.
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Visibility {
    dir: Option<PathBuf>,
    hidden: HashSet<Uuid>,
}

impl Visibility {
    pub fn load(profile: &Path, api: &str, user: &str) -> Self {
        let scope = serde_json::json!([api.trim_end_matches('/'), user]).to_string();
        let dir = profile
            .join("sidebar-hidden")
            .join(blake3::hash(scope.as_bytes()).to_hex().as_str());
        let hidden = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect();
        Self {
            dir: Some(dir),
            hidden,
        }
    }

    pub fn hidden(&self, id: &str) -> bool {
        Uuid::parse_str(id).is_ok_and(|id| self.hidden.contains(&id))
    }

    pub fn set(&mut self, id: &str, hidden: bool) -> io::Result<()> {
        let id = Uuid::parse_str(id).map_err(io::Error::other)?;
        if let Some(dir) = &self.dir {
            let path = dir.join(id.to_string());
            if hidden {
                fs::create_dir_all(dir)?;
                match fs::File::create_new(path) {
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    result => {
                        result?;
                    }
                }
            } else if let Err(e) = fs::remove_file(path)
                && e.kind() != io::ErrorKind::NotFound
            {
                return Err(e);
            }
        }
        if hidden {
            self.hidden.insert(id);
        } else {
            self.hidden.remove(&id);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_app/computers/visibility.rs"]
mod integration_tests;
