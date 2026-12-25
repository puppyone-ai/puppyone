//! Bounded raw reads and create-only publication. All operations are relative
//! to an admitted parent, including files explicitly picked in the native UI.
use super::{
    Dir, Error, ErrorKind, OpenOptions, Path, PathBuf, Result, Uuid, Workspace, Write, io,
};
use crate::platform::fs;
use crate::workspace::hosts::{files::revision, protocol::MAX_FILE_BYTES};

pub(in crate::workspace) fn picked(path: &Path) -> Result<(Dir, &Path)> {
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

pub(in crate::workspace) fn read(parent: &Dir, leaf: &Path) -> Result<Vec<u8>> {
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

pub(in crate::workspace) fn create(parent: &Dir, leaf: &Path, bytes: &[u8]) -> Result<()> {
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

/// Claim the directory entry without replacing anything. Revalidate the
/// claimed file as well: a concurrent replacement at the original path must
/// survive. If recovery collides, leave the claimed file beside it.
pub(in crate::workspace) fn remove_matching(
    parent: &Dir,
    leaf: &Path,
    expected: &str,
    check: impl Fn() -> std::result::Result<(), &'static str>,
) -> std::result::Result<(), &'static str> {
    let id = fs::dir_entry_identity(parent, leaf).ok_or("not_found")?;
    let verify = |name: &Path| {
        let meta = parent.symlink_metadata(name).map_err(|_| "conflict")?;
        if !meta.is_file()
            || fs::cap_is_redirect(&meta)
            || fs::cap_has_multiple_links(&meta)
            || meta.permissions().readonly()
            || revision(&read(parent, name).map_err(|_| "conflict")?) != expected
            || fs::dir_entry_identity(parent, name) != Some(id)
        {
            return Err("conflict");
        }
        check()
    };
    verify(leaf)?;
    let claimed = PathBuf::from(format!("PuppyOne-recovered-{}", Uuid::new_v4()));
    fs::exclusive_rename(parent, leaf, parent, &claimed).map_err(|_| "conflict")?;
    let result = verify(&claimed).and_then(|()| {
        parent
            .remove_file(&claimed)
            .map_err(|_| "file_operation_failed")
    });
    if result.is_err() {
        fs::exclusive_rename(parent, &claimed, parent, leaf)
            .map_err(|_| "file_operation_failed")?;
    }
    result
}
