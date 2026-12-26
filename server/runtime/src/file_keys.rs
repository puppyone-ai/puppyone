//! Device keys in private files, for a Server without a system keychain (a
//! headless Linux cloud computer).
//!
//! One file per key under the Server's state, readable by this user only,
//! named by the key's item in hex so no item can name a path. A write goes
//! to a private staging file first and is renamed over the old one.
use crate::workspace::hosts::identity::KeyStore;
use crate::workspace::hosts::service::Keys;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Keys kept as private files in one folder.
pub struct FileKeys {
    dir: PathBuf,
}

impl FileKeys {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The Server service's key source over `dir`.
    pub fn shared(dir: impl Into<PathBuf>) -> Keys {
        let dir: PathBuf = dir.into();
        Arc::new(move || Box::new(FileKeys::new(dir.clone())) as Box<dyn KeyStore>)
    }

    fn file(&self, item: &str) -> PathBuf {
        let name: String = item.bytes().map(|byte| format!("{byte:02x}")).collect();
        self.dir.join(format!("{name}.key"))
    }
}

impl KeyStore for FileKeys {
    fn put(&self, item: &str, secret: &[u8]) -> Result<(), String> {
        crate::platform::fs::create_private_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let path = self.file(item);
        let staging = path.with_extension("key.tmp");
        let _ = std::fs::remove_file(&staging);
        let mut file =
            crate::platform::fs::open_private_create_new(&staging).map_err(|e| e.to_string())?;
        file.write_all(secret).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        std::fs::rename(&staging, &path).map_err(|e| e.to_string())
    }

    fn get(&self, item: &str) -> Result<Option<Vec<u8>>, String> {
        match std::fs::read(self.file(item)) {
            Ok(secret) => Ok(Some(secret)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn delete(&self, item: &str) -> Result<(), String> {
        match std::fs::remove_file(self.file(item)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// Where a headless Server keeps its device keys under `app_data`.
pub fn key_dir(app_data: &Path) -> PathBuf {
    crate::workspace::hosts::process::state_dir(app_data).join("keys")
}

#[cfg(test)]
#[path = "../../../tests/regression/agent/integration/puppyone_server/runtime/file_keys_tests.rs"]
mod integration_tests;
