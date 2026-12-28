//! Bounded raw reads and create-only publication. All operations are relative
//! to an admitted parent, including files explicitly picked in the native UI.
use super::{
    Dir, Error, ErrorKind, OpenOptions, Path, PathBuf, Result, Uuid, Workspace, Write, io,
};
use crate::platform::fs;
use crate::server_access::protocol::{MAX_FILE_BYTES, revision};

pub(in crate::application::workspace) fn picked(path: &Path) -> Result<(Dir, &Path)> {
    if !path.is_absolute() {
        return Err(Error::from("Expected an absolute picker path"));
    }
    let name = path.file_name().ok_or_else(Error::unsupported)?;
    let parent = path.parent().ok_or_else(Error::unsupported)?;
    Ok((
        Dir::open_ambient_dir(parent, cap_std::ambient_authority()).map_err(io)?,
        Path::new(name),
    ))
}

pub(in crate::application::workspace) fn read(parent: &Dir, leaf: &Path) -> Result<Vec<u8>> {
    let meta = parent.symlink_metadata(leaf).map_err(io)?;
    if !meta.is_file() || fs::cap_is_redirect(&meta) {
        return Err(Error::unsupported());
    }
    let (bytes, opened) = Workspace::read_bounded(parent, leaf, MAX_FILE_BYTES)?;
    if bytes.len() as u64 != opened.len() || fs::cap_is_redirect(&opened) {
        return Err(Error::from("File changed during transfer"));
    }
    Ok(bytes)
}

pub(in crate::application::workspace) fn create(
    parent: &Dir,
    leaf: &Path,
    bytes: &[u8],
) -> Result<()> {
    let temp = PathBuf::from(format!(".puppyone-transfer-{}.tmp", Uuid::new_v4()));
    let mut file = parent
        .open_with(&temp, OpenOptions::new().create_new(true).write(true))
        .map_err(io)?;
    let identity = fs::file_identity(&file);
    let result = (|| {
        file.write_all(bytes).map_err(io)?;
        file.sync_all().map_err(io)?;
        drop(file);
        if identity.is_none()
            || fs::dir_entry_identity(parent, &temp) != identity
            || read(parent, &temp)? != bytes
        {
            return Err(Error::from("Staged file changed"));
        }
        fs::exclusive_rename(parent, &temp, parent, leaf).map_err(io)?;
        if fs::dir_entry_identity(parent, leaf) != identity || super::sync_dir(parent).is_err() {
            return Err(Error::new(
                ErrorKind::OutcomeUnknown,
                "Cannot verify saved file",
            ));
        }
        Ok(())
    })();
    if result.is_err() && identity.is_some() && fs::dir_entry_identity(parent, &temp) == identity {
        let _ = parent.remove_file(&temp);
    }
    result
}

pub(in crate::application::workspace) fn remove_matching(
    parent: &Dir,
    leaf: &Path,
    expected: &str,
    check: impl Fn() -> std::result::Result<(), &'static str>,
) -> std::result::Result<(), &'static str> {
    fs::transfer::remove_matching(
        parent, leaf, |name| read(parent, name).is_ok_and(|bytes| revision(&bytes) == expected), check,
    )
}
