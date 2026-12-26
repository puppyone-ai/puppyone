use crate::platform::fs;
use cap_std::fs::Dir;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Claim the directory entry without replacing anything. Revalidate the
/// claimed file as well: a concurrent replacement at the original path must
/// survive. If recovery collides, leave the claimed file beside it.
pub fn remove_matching(
    parent: &Dir,
    leaf: &Path,
    matches_revision: impl Fn(&Path) -> bool,
    check: impl Fn() -> std::result::Result<(), &'static str>,
) -> std::result::Result<(), &'static str> {
    let id = fs::dir_entry_identity(parent, leaf).ok_or("not_found")?;
    let verify = |name: &Path| {
        let meta = parent.symlink_metadata(name).map_err(|_| "conflict")?;
        if !meta.is_file()
            || fs::cap_is_redirect(&meta)
            || fs::cap_has_multiple_links(&meta)
            || meta.permissions().readonly()
            || !matches_revision(name)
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
