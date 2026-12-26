//! Cross-platform standard application directories and lexical path arithmetic.
//!
//! Directory layout per OS:
//! - macOS: `~/Library/Application Support/PuppyOne GPUI` (unchanged for upgrade compatibility)
//! - iOS: the app container's `Library/Application Support/PuppyOne` (keep existing profiles)
//! - Windows: `%LOCALAPPDATA%\PuppyOne GPUI` (Electron user data in `%APPDATA%`)
//! - Linux: `$XDG_DATA_HOME/puppyone-gpui` / `$XDG_CONFIG_HOME/puppyone-gpui` / `$XDG_CACHE_HOME/puppyone-gpui`
//!
//! `PUPPYONE_RUST_DATA_DIR` overrides the UI profile. Test runners also isolate the Server.
use super::build_identity::Channel;
use std::path::{Component, MAIN_SEPARATOR_STR, Path, PathBuf};

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod imp;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod imp;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod imp;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod imp {
    use super::Channel;
    use std::path::{Path, PathBuf};

    #[cfg(target_os = "ios")]
    pub(super) fn data_dir() -> PathBuf {
        static PROFILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        PROFILE.get_or_init(|| super::ios_data_dir(&super::home_dir())).clone()
    }
    #[cfg(not(target_os = "ios"))]
    pub(super) fn data_dir() -> PathBuf {
        super::home_dir().join(".puppyone-gpui")
    }
    pub(super) fn config_dir() -> PathBuf {
        data_dir()
    }
    pub(super) fn cache_dir() -> PathBuf {
        data_dir().join("cache")
    }
    pub(super) fn logs_dir() -> PathBuf {
        data_dir().join("logs")
    }
    pub(super) fn electron_user_data_under(base: &Path, channel: Channel) -> PathBuf {
        super::pick_electron_dir(base, channel)
    }
    pub(super) fn electron_user_data(channel: Channel) -> Option<PathBuf> {
        Some(electron_user_data_under(&super::home_dir(), channel))
    }
}

/// New iOS profiles belong in Library, not directly in the sandbox root. Never
/// abandon a previous registration or tombstone if the old profile is locked.
/// An environment override would also change the saved sign-in's Keychain key.
#[cfg(any(target_os = "ios", test))]
fn ios_data_dir(home: &Path) -> PathBuf {
    let legacy = home.join(".puppyone-gpui");
    match std::fs::symlink_metadata(&legacy) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            home.join("Library/Application Support/PuppyOne")
        }
        _ => legacy,
    }
}

/// The native product's data directory, separate from the Electron product's
/// (`PUPPYONE_RUST_DATA_DIR` isolates tests and captures).
pub fn data_dir() -> PathBuf {
    std::env::var_os("PUPPYONE_RUST_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(imp::data_dir)
}

/// Disposable clients and mobile builds do not offer the OS user's home.
pub fn isolated_server() -> bool {
    cfg!(any(test, target_os = "android", target_os = "ios"))
        || std::env::var_os("PUPPYONE_ISOLATED_HOST").as_deref() == Some(std::ffi::OsStr::new("1"))
        || ["PUPPYONE_LAB", "PUPPYONE_SCREENSHOT"]
            .iter()
            .any(|key| std::env::var_os(key).is_some())
}

/// The personal Server keeps the original OS user root across UI channels.
/// A UI profile can move without moving the engine, its IPC, keys or grants.
/// Explicit Server roots are for separate installations and disposable fixtures.
pub fn server_data_dir() -> PathBuf {
    if isolated_server() {
        return isolated_server_root(data_dir(), &imp::data_dir());
    }
    if let Some(root) = explicit_server_root() {
        return root;
    }
    // All clients, the daemon and the status signer must choose the same
    // socket, lock, keys, pause state and grants. Never split or copy them.
    static PERSONAL: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PERSONAL
        .get_or_init(|| personal_server_root(imp::data_dir()))
        .clone()
}

// An isolated run without a UI override must never acquire the personal
// engine lock, read personal grants or announce the user's normal profile.
fn isolated_server_root(ui: PathBuf, personal: &Path) -> PathBuf {
    if ui == personal || previous_profile(personal).as_ref() == Some(&ui) {
        return ui.join("isolated-host");
    }
    ui
}

/// Only the OS user's built-in personal profile announces itself on sign-in.
/// Explicit second installations and fixtures can still share by user action.
pub fn automatic_server_presence() -> bool {
    !isolated_server() && explicit_server_root().is_none()
}

fn explicit_server_root() -> Option<PathBuf> {
    std::env::var_os("PUPPYONE_HOST_DATA_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// Only the former built-in profile is eligible. A UI override may point
/// at a fixture, a different installation or an untrusted directory.
fn previous_profile(root: &Path) -> Option<PathBuf> {
    let previous = root.with_file_name(if cfg!(target_os = "linux") {
        "puppyone-gpui-qubits"
    } else {
        "PuppyOne GPUI Qubits"
    });
    let service = previous.join("host-service");
    for path in [&previous, &service] {
        let meta = std::fs::symlink_metadata(path).ok()?;
        if !meta.is_dir() || super::fs::is_redirect(&meta) {
            return None;
        }
    }
    let file = std::fs::symlink_metadata(service.join("host-device-identity.json")).ok()?;
    (file.is_file() && !super::fs::is_redirect(&file)).then_some(previous)
}

/// One opaque installation identity per OS user, independent of Cloud logins,
/// UI channels and device keys. Only a verified recovery can change the choice
/// between the two built-in Server roots. Never accept a path from the file.
#[derive(serde::Deserialize, serde::Serialize)]
struct PersonalMachine {
    id: uuid::Uuid,
    #[serde(default)]
    previous: bool,
}

/// The legacy built-in root and its replacement share a logical profile.
/// The same owner lock must cover both sides of an explicit recovery.
pub fn server_identity_root(root: &Path) -> PathBuf {
    let default = imp::data_dir();
    if !isolated_server()
        && explicit_server_root().is_none()
        && (root == default || previous_profile(&default).as_deref() == Some(root))
    {
        default
    } else {
        root.to_owned()
    }
}

fn read_machine(root: &Path) -> std::io::Result<PersonalMachine> {
    let path = root.join("host-machine.json");
    let meta = std::fs::symlink_metadata(&path)?;
    if !meta.is_file() || meta.len() > 256 || super::fs::is_redirect(&meta) {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let machine: PersonalMachine = serde_json::from_slice(&std::fs::read(path)?)?;
    if machine.id.is_nil() {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(machine)
}

fn machine_record(root: &Path, select_previous: Option<uuid::Uuid>) -> std::io::Result<uuid::Uuid> {
    use std::io::{ErrorKind, Write};
    super::fs::create_private_dir_all(root)?;
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("host-machine.lock"))?;
    lock.lock()?;
    let machine = match read_machine(root) {
        Ok(m) if select_previous.is_none() => return Ok(m.id),
        Ok(mut m) if select_previous == Some(m.id) && previous_profile(root).is_some() => {
            m.previous = true;
            m
        }
        Ok(_) => return Err(ErrorKind::InvalidInput.into()),
        Err(e) if e.kind() == ErrorKind::NotFound && select_previous.is_none() => PersonalMachine {
            id: uuid::Uuid::new_v4(),
            previous: false,
        },
        Err(e) => return Err(e),
    };
    let tmp = root.join(format!(".host-machine-{}.tmp", uuid::Uuid::new_v4()));
    let mut file = super::fs::open_private_create_new(&tmp)?;
    let result = (|| {
        file.write_all(&serde_json::to_vec(&machine)?)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, root.join("host-machine.json"))?;
        Ok(machine.id)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

/// Stable DeviceId of this Server profile. Shared with the account on registration.
/// The UUID is public metadata and cannot authorize an operation.
pub fn local_machine_id(host_root: &Path) -> std::io::Result<uuid::Uuid> {
    machine_record(&server_identity_root(host_root), None)
}

/// Read only the public profile identity. Discovery can exclude this computer
/// even when the Server is not running. Never create, migrate or repair it.
pub fn existing_server_machine(root: &Path) -> Option<uuid::Uuid> {
    read_machine(&server_identity_root(root))
        .ok()
        .map(|machine| machine.id)
}

/// Check the authenticated IPC peer against the selected profile.
pub fn verify_server_machine(root: &Path, id: uuid::Uuid) -> bool {
    existing_server_machine(root) == Some(id)
}

/// A completed, owner-confirmed recovery takes effect on next launch so the
/// engine, socket, grants and caller signer all move at the same boundary.
pub fn select_previous_server(current: &Path, id: uuid::Uuid) -> std::io::Result<()> {
    previous_server_profile(current).ok_or(std::io::ErrorKind::NotFound)?;
    machine_record(current, Some(id)).map(|_| ())
}

fn personal_server_root(root: PathBuf) -> PathBuf {
    if let Ok(machine) = read_machine(&root)
        && machine.previous
        && let Some(previous) = previous_profile(&root)
    {
        return previous;
    }
    // Without explicit recovery, existing state (including a pause or revocation)
    // always wins. Never fall back on a permissions or I/O error.
    if matches!(std::fs::symlink_metadata(root.join("host-service")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        && let Some(previous) = previous_profile(&root)
    {
        return previous;
    }
    root
}

/// Read-only evidence for an earlier registration on the same desktop.
pub fn previous_server_profile(current: &Path) -> Option<PathBuf> {
    if isolated_server() || explicit_server_root().is_some() || current != imp::data_dir() {
        return None;
    }
    previous_profile(current)
}

/// Per-user configuration directory.
pub fn config_dir() -> PathBuf {
    if let Some(override_dir) = std::env::var_os("PUPPYONE_RUST_DATA_DIR").filter(|v| !v.is_empty())
    {
        return PathBuf::from(override_dir);
    }
    imp::config_dir()
}

/// User-editable appearance projects live alongside the main profile. Never
/// rename the account, conversation or preference directories on upgrade.
pub fn appearance_dir() -> PathBuf {
    if let Some(root) = std::env::var_os("PUPPYONE_APPEARANCE_DIR").filter(|s| !s.is_empty()) {
        return root.into();
    }
    if std::env::var_os("PUPPYONE_RUST_DATA_DIR").is_some_and(|s| !s.is_empty()) {
        return config_dir();
    }
    config_dir().with_file_name(appearance_name())
}

fn appearance_name() -> &'static str {
    if cfg!(target_os = "linux") {
        "puppyone-appearance"
    } else {
        "PuppyOne Appearance"
    }
}

/// Keep build products separate from shareable sources and installed packages.
pub fn appearance_cache_dir() -> PathBuf {
    if std::env::var_os("PUPPYONE_RUST_DATA_DIR").is_some_and(|s| !s.is_empty()) {
        return cache_dir();
    }
    if cfg!(target_os = "windows") {
        data_dir().with_file_name(appearance_name()).join("Cache")
    } else {
        cache_dir().with_file_name(appearance_name())
    }
}

/// Per-user cache directory (update downloads, staging, transient caches).
pub fn cache_dir() -> PathBuf {
    if let Some(override_dir) = std::env::var_os("PUPPYONE_RUST_DATA_DIR").filter(|v| !v.is_empty())
    {
        return PathBuf::from(override_dir).join("cache");
    }
    imp::cache_dir()
}

/// Per-user logs directory.
pub fn logs_dir() -> PathBuf {
    imp::logs_dir()
}

/// The Electron product's userData directory for `channel`, or `PUPPYONE_ELECTRON_DATA_DIR`.
pub fn electron_user_data(channel: Channel) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("PUPPYONE_ELECTRON_DATA_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    imp::electron_user_data(channel)
}

/// Resolves the existing Electron userData directory under `home` for `channel`.
pub fn electron_user_data_for(home: &Path, channel: Channel) -> PathBuf {
    imp::electron_user_data_under(home, channel)
}

/// Picks the first existing Electron product directory name under `support_dir`
/// (preferring lowercase canonical names before legacy `"PuppyOne"`).
pub(crate) fn pick_electron_dir(support_dir: &Path, channel: Channel) -> PathBuf {
    let candidates: &[&str] = match channel {
        Channel::Internal => &["puppyone-internal", "puppyone", "PuppyOne"],
        Channel::Stable | Channel::Dev => &["puppyone", "PuppyOne"],
    };
    for name in candidates {
        let candidate = support_dir.join(name);
        if candidate.is_dir() {
            return candidate;
        }
    }
    support_dir.join(candidates[0])
}

/// The user's home directory, or an empty path.
pub fn home_dir() -> PathBuf {
    dirs::home_dir()
        .or_else(std::env::home_dir)
        .unwrap_or_default()
}

/// Alias matching the cross-platform capability catalog (`paths::home`).
pub fn home() -> PathBuf {
    home_dir()
}

/// The user's Documents directory (`FOLDERID_Documents` on Windows,
/// `~/Documents` on macOS/Linux, falling back to `<home>/Documents`).
pub fn documents_dir() -> Option<PathBuf> {
    dirs::document_dir().or_else(|| {
        let home = home_dir();
        (!home.as_os_str().is_empty()).then(|| home.join("Documents"))
    })
}

fn is_posix_rooted(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| s.starts_with('/') && !s.starts_with("//"))
}

fn normalize_posix(raw: &str) -> PathBuf {
    let mut parts: Vec<&str> = Vec::new();
    for segment in raw.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        PathBuf::from("/")
    } else {
        PathBuf::from(format!("/{}", parts.join("/")))
    }
}

/// The absolute `path` with `.` dropped and `..` folded (Node `path.normalize`):
/// drops `.` and folds `..` without walking above the root.
pub fn normalize(path: &Path) -> PathBuf {
    if is_posix_rooted(path)
        && let Some(raw) = path.to_str()
    {
        return normalize_posix(raw);
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if normalized.parent().is_some() {
                    normalized.pop();
                }
            }
            Component::Normal(segment) => normalized.push(segment),
        }
    }
    normalized
}

/// `input` made absolute against the process working directory (Node
/// `path.resolve(input)`).
pub fn absolute(input: impl AsRef<Path>) -> PathBuf {
    resolve(std::env::current_dir().unwrap_or_default(), input)
}

/// `input` made absolute against `base` (Node `path.resolve(base, input)`).
pub fn resolve(base: impl AsRef<Path>, input: impl AsRef<Path>) -> PathBuf {
    let input = input.as_ref();
    if is_posix_rooted(input)
        && let Some(raw) = input.to_str()
    {
        return normalize_posix(raw);
    }
    if input.is_absolute() {
        return normalize(input);
    }
    let base = base.as_ref();
    if is_posix_rooted(base)
        && let (Some(base_raw), Some(input_raw)) = (base.to_str(), input.to_str())
    {
        return normalize_posix(&format!("{base_raw}/{input_raw}"));
    }
    let base = if base.is_absolute() {
        base.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(base)
    };
    normalize(&base.join(input))
}

fn same_component(left: &Component<'_>, right: &Component<'_>) -> bool {
    if cfg!(windows) {
        left.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.as_os_str().to_string_lossy())
    } else {
        left == right
    }
}

/// The path from `from` to `to`: `""` for the same path, `..` segments to
/// leave `from`, and `to` itself across Windows drives (Node
/// `path.relative`).
pub fn relative(from: impl AsRef<Path>, to: impl AsRef<Path>) -> String {
    let from_ref = from.as_ref();
    let to_ref = to.as_ref();
    let both_posix = is_posix_rooted(from_ref) && is_posix_rooted(to_ref);
    let from = absolute(from_ref);
    let to = absolute(to_ref);
    let from: Vec<Component<'_>> = from.components().collect();
    let target: Vec<Component<'_>> = to.components().collect();
    let common = from
        .iter()
        .zip(&target)
        .take_while(|(left, right)| same_component(left, right))
        .count();
    if common == 0 {
        return to.to_string_lossy().into_owned();
    }
    let mut parts: Vec<String> = vec!["..".into(); from.len() - common];
    parts.extend(
        target[common..]
            .iter()
            .map(|component| component.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join(if both_posix { "/" } else { MAIN_SEPARATOR_STR })
}

/// Whether `value` is an absolute path (matching Node `path.isAbsolute`:
/// accepts native drive/UNC roots on Windows as well as POSIX `/` roots).
pub fn is_absolute(value: &str) -> bool {
    Path::new(value).is_absolute() || value.starts_with('/')
}

/// The last component of `value`, or `""`.
pub fn file_name(value: &str) -> String {
    Path::new(value)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Whether `target` is `root` or lies inside it, lexically (the product's
/// `isSameOrInside(root, filename)`).
pub fn is_same_or_inside(root: impl AsRef<Path>, target: impl AsRef<Path>) -> bool {
    let relative = relative(root, target);
    relative.is_empty() || (!relative.starts_with("..") && !is_absolute(&relative))
}

fn is_windows_reserved_stem(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Strips Windows extended-length verbatim prefixes (`\\?\C:\...` -> `C:\...`,
/// `\\?\UNC\server\share` -> `\\server\share`) whenever the resulting path is
/// safe for standard Win32 APIs and external shells (`cmd.exe`, PowerShell).
/// Preserves verbatim paths exceeding Win32 `MAX_PATH` or containing reserved
/// names / trailing dots or spaces.
pub fn strip_verbatim_win32_str(raw: &str) -> String {
    let Some(rest) = raw.strip_prefix(r"\\?\") else {
        return raw.to_owned();
    };
    let candidate = if let Some(unc) = rest
        .strip_prefix(r"UNC\")
        .or_else(|| rest.strip_prefix(r"unc\"))
    {
        format!(r"\\{unc}")
    } else {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            rest.to_owned()
        } else {
            return raw.to_owned();
        }
    };
    // Keep verbatim prefix if the simplified path exceeds MAX_PATH margin,
    // uses forward slashes, or contains path segments Win32 normalizes away.
    if candidate.encode_utf16().count() >= 248 || candidate.contains('/') {
        return raw.to_owned();
    }
    let after_root = if let Some(unc) = candidate.strip_prefix(r"\\") {
        unc
    } else {
        candidate
            .get(3..)
            .unwrap_or(candidate.get(2..).unwrap_or(""))
    };
    for segment in after_root.split('\\').filter(|s| !s.is_empty()) {
        if segment == "."
            || segment == ".."
            || segment.ends_with([' ', '.'])
            || is_windows_reserved_stem(segment)
        {
            return raw.to_owned();
        }
    }
    candidate
}

/// Strips Windows verbatim `\\?\` prefixes on Windows hosts when safe; passes
/// through unchanged on Unix hosts.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(raw) = path.to_str() {
            let simplified = strip_verbatim_win32_str(raw);
            if simplified != raw {
                return PathBuf::from(simplified);
            }
        }
    }
    path.to_path_buf()
}

/// Canonicalizes `path` against the filesystem and strips safe Windows `\\?\`
/// verbatim prefixes so user-facing paths, persisted project histories, and
/// external tool arguments stay clean across macOS, Windows, and Linux.
pub fn canonical_user_path(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|canonical| strip_verbatim(&canonical))
}

/// Best-effort [`canonical_user_path`] falling back to [`strip_verbatim`].
pub fn canonical_user_path_or_self(path: &Path) -> PathBuf {
    canonical_user_path(path).unwrap_or_else(|_| strip_verbatim(path))
}

/// Stable cross-platform deduplication key for comparing workspace paths
/// (e.g. `recent_projects` and local computer registries). Strips safe Windows
/// verbatim prefixes and folds ASCII case + separator flavor on Windows.
pub fn canonical_identity_key(path: &Path) -> String {
    let cleaned = strip_verbatim(path);
    let raw = cleaned.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    #[cfg(windows)]
    {
        let normalized = trimmed.replace('/', "\\");
        let without_trailing = if normalized.len() <= 3 && normalized.ends_with(":\\") {
            normalized
        } else {
            normalized.trim_end_matches('\\').to_owned()
        };
        without_trailing.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        if trimmed == "/" {
            "/".to_owned()
        } else {
            trimmed.trim_end_matches('/').to_owned()
        }
    }
}

/// Prepares a working directory for external child processes and PTY shells
/// (`cmd.exe`, PowerShell, Agent CLIs) so `\\?\` verbatim paths never trigger
/// "UNC paths are not supported" fallbacks to `C:\Windows`.
pub fn process_cwd(path: &Path) -> PathBuf {
    strip_verbatim(path)
}

/// POSIX and Windows path strings, whatever the host (Node `path.posix`
/// and `path.win32`).
pub mod flavor {
    /// `path.posix.isAbsolute(value)`.
    pub fn posix_is_absolute(value: &str) -> bool {
        value.starts_with('/')
    }

    /// `path.posix.basename(value)`.
    pub fn posix_basename(value: &str) -> &str {
        value.trim_end_matches('/').rsplit('/').next().unwrap_or("")
    }

    /// `path.win32.isAbsolute(value)`: a drive root, a UNC path or a rooted
    /// path.
    pub fn win32_is_absolute(value: &str) -> bool {
        let bytes = value.as_bytes();
        matches!(bytes.first(), Some(b'\\' | b'/'))
            || (bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'\\' | b'/'))
    }

    /// `path.win32.basename(value)`.
    pub fn win32_basename(value: &str) -> &str {
        value
            .trim_end_matches(['\\', '/'])
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
    }

    /// `path.win32.dirname(value)`.
    pub fn win32_dirname(value: &str) -> &str {
        let trimmed = value.trim_end_matches(['\\', '/']);
        match trimmed.rfind(['\\', '/']) {
            Some(0) => &trimmed[..1],
            Some(index) if index == 2 && trimmed.as_bytes()[1] == b':' => &trimmed[..3],
            Some(index) => &trimmed[..index],
            None => ".",
        }
    }

    /// `path.win32.join(...segments)` for an absolute first segment.
    pub fn win32_join(segments: &[&str]) -> String {
        let mut joined = String::new();
        for segment in segments.iter().filter(|s| !s.is_empty()) {
            let first = joined.is_empty();
            if !first && !joined.ends_with(['\\', '/']) {
                joined.push('\\');
            }
            let segment = if first {
                segment
            } else {
                segment.trim_start_matches(['\\', '/'])
            };
            joined.push_str(segment);
        }
        joined.replace('/', "\\")
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/paths/tests.rs"]
mod integration_tests;
