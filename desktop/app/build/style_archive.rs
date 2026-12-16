//! Deterministic, regular-file-only archives for distribution and test fixtures.
use std::{fs, io, path::Path};
use tar::{Builder, Header};

pub(super) fn collect<W: io::Write>(
    archive: &mut Builder<W>,
    root: &Path,
    path: &Path,
) -> io::Result<()> {
    let source = root.join(path);
    let meta = source.symlink_metadata()?;
    if meta.is_dir() {
        let mut names = fs::read_dir(source)?
            .map(|entry| entry.map(|e| e.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        for name in names {
            if name.to_string_lossy().starts_with('.') || name == "target" {
                continue;
            }
            collect(archive, root, &path.join(name))?;
        }
    } else if meta.is_file() {
        add(archive, path, &fs::read(source)?)?;
    }
    Ok(())
}

pub(super) fn add<W: io::Write>(
    archive: &mut Builder<W>,
    path: &Path,
    bytes: &[u8],
) -> io::Result<()> {
    let mut header = Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    archive.append_data(&mut header, path, bytes)
}
