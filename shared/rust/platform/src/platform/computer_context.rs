//! Own a private, replaceable index of one turn's Computer CLI leases.
//! It contains no user credentials, tokens or tool arguments.
use super::{environment, fs, process::COMPUTER_CONTEXT_ENV};
use po_contracts::agent::contract::session_port::ComputerReferences;
use serde_json::Value;
use std::{io, path::Path};

pub const INDEX: &str = "selection.json";
pub const PREFIX: &str = "po-chat-";

pub struct ChatSession(tempfile::TempDir);

impl ChatSession {
    pub fn new() -> io::Result<Self> {
        let session = Self(
            tempfile::Builder::new()
                .prefix(PREFIX)
                .rand_bytes(20)
                .tempdir()?,
        );
        fs::set_private_dir_permissions(session.0.path())?;
        Ok(session)
    }

    pub fn directory(&self) -> &Path {
        self.0.path()
    }

    pub fn open(readiness: &mut Value) -> io::Result<Self> {
        let session = Self::new()?;
        let dir = session
            .directory()
            .to_str()
            .ok_or(io::ErrorKind::InvalidData)?;
        let mut env = readiness
            .get("environment")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let path = env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
            .and_then(|(_, v)| v.as_str())
            .map(std::ffi::OsString::from)
            .unwrap_or_else(environment::search_path);
        let path = environment::computer_cli_path(&path)
            .and_then(|p| p.into_string().ok())
            .ok_or(io::ErrorKind::NotFound)?;
        env.retain(|k, _| {
            !k.eq_ignore_ascii_case("PATH") && !k.eq_ignore_ascii_case(COMPUTER_CONTEXT_ENV)
        });
        env.insert("PATH".into(), Value::String(path));
        env.insert(COMPUTER_CONTEXT_ENV.into(), Value::String(dir.into()));
        readiness["environment"] = Value::Object(env);
        Ok(session)
    }

    pub fn clear(&self) -> io::Result<()> {
        match std::fs::remove_file(self.0.path().join(INDEX)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    pub fn bind(&self, selection: &ComputerReferences) -> io::Result<()> {
        self.clear()?;
        if !selection.valid()
            || selection
                .entries()
                .iter()
                .any(|r| Path::new(&r.endpoint).parent() != self.0.path().parent())
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut file = tempfile::NamedTempFile::new_in(self.0.path())?;
        serde_json::to_writer(&mut file, selection)?;
        file.persist_noclobber(self.0.path().join(INDEX))?;
        Ok(())
    }
}
