//! Executable lookup shared by native Agent and PTY hosts.
use std::path::PathBuf;

/// Read one bounded REG_SZ or REG_EXPAND_SZ without launching a shell.
/// Keep %variables% intact so the caller can expand its own environment.
#[cfg(windows)]
pub fn windows_registry_string(path: &str, name: &str) -> Option<String> {
    use windows::{
        Win32::System::Registry::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ,
            RRF_RT_REG_SZ, RegGetValueW,
        },
        core::PCWSTR,
    };
    let (root, path) = path.split_once('\\')?;
    let hive = match root {
        "HKCU" => HKEY_CURRENT_USER,
        "HKLM" => HKEY_LOCAL_MACHINE,
        _ => return None,
    };
    if path.contains('\0') || name.contains('\0') {
        return None;
    }
    let key: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut data = vec![0u16; 32 * 1024];
    let mut bytes = std::mem::size_of_val(data.as_slice()) as u32;
    // SAFETY: both names are NUL-terminated and the output slice owns exactly
    // 'bytes' writable bytes. A larger or non-string value is rejected.
    unsafe {
        RegGetValueW(
            hive,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    }
    .ok()
    .ok()?;
    let units = data.get(..bytes as usize / 2)?;
    let value = String::from_utf16(units.strip_suffix(&[0]).unwrap_or(units)).ok()?;
    (!value.contains('\0')).then_some(value)
}

#[cfg(not(windows))]
pub fn windows_registry_string(_path: &str, _name: &str) -> Option<String> {
    None
}

/// This computer's friendly hostname (without `.local` suffix), capped at 120 chars.
pub fn hostname() -> String {
    #[cfg(unix)]
    {
        let mut buffer = [0u8; 256];
        // SAFETY: `gethostname` writes up to `buffer.len()` bytes into `buffer`.
        if unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } == 0 {
            let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
            let name = String::from_utf8_lossy(&buffer[..end]).into_owned();
            let name = name.trim_end_matches(".local").to_owned();
            if !name.is_empty() {
                return name.chars().take(120).collect();
            }
        }
    }
    #[cfg(windows)]
    {
        if let Ok(name) = std::env::var("COMPUTERNAME") {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return trimmed.chars().take(120).collect();
            }
        }
    }
    "Computer".into()
}

pub fn search_dirs() -> Vec<PathBuf> {
    let mut dirs =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    let home = super::paths::home_dir();
    if !home.as_os_str().is_empty() {
        dirs.extend([
            home.join(".local/bin"),
            home.join(".cargo/bin"),
            home.join(".bun/bin"),
        ]);
        for rel in po_contracts::agent::contract::provider_catalog::all_extra_home_paths() {
            dirs.push(home.join(rel));
        }
        if let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) {
            let mut versions = entries
                .flatten()
                .map(|e| e.path().join("bin"))
                .collect::<Vec<_>>();
            versions.sort();
            versions.reverse();
            dirs.extend(versions);
        }
    }
    #[cfg(unix)]
    dirs.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ]);
    dirs
}
pub fn search_path() -> std::ffi::OsString {
    std::env::join_paths(search_dirs()).unwrap_or_default()
}
/// Preferred OS languages, most preferred first (BCP 47 tags as reported).
/// Delegates to [`super::locale::system_languages`] so OS detection stays
/// centralized in the three-OS `locale` capability module.
pub fn system_languages() -> &'static [String] {
    super::locale::system_languages()
}

/// Make the sibling shipped with this build available only to child shells.
/// Do not edit login profiles or resolve the binary in a project directory.
pub fn computer_cli_path(path: &std::ffi::OsStr) -> Option<std::ffi::OsString> {
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?;
    if cfg!(debug_assertions) && dir.file_name()? == "deps" {
        dir = dir.parent()?;
    }
    if !dir
        .join(format!("puppyone{}", std::env::consts::EXE_SUFFIX))
        .is_file()
    {
        return None;
    }
    std::env::join_paths(
        std::iter::once(dir.to_owned())
            .chain(std::env::split_paths(path).filter(|p| !p.as_os_str().is_empty() && p != dir)),
    )
    .ok()
}
