//! Cross-platform standard application directories and lexical path arithmetic.
//!
//! Directory layout per OS:
//! - macOS: `~/Library/Application Support/PuppyOne GPUI` (unchanged for upgrade compatibility)
//! - Windows: `%LOCALAPPDATA%\PuppyOne GPUI` (Electron user data in `%APPDATA%`)
//! - Linux: `$XDG_DATA_HOME/puppyone-gpui` / `$XDG_CONFIG_HOME/puppyone-gpui` / `$XDG_CACHE_HOME/puppyone-gpui`
//!
//! Which of them a process uses is its [`profile`]: `PUPPYONE_RUST_DATA_DIR`
//! always wins (isolating tests and captures); a source build run from its
//! checkout (`cargo run`) keeps everything under a development profile of
//! its own, so it runs beside the installed app without touching its data;
//! a packaged or release-stamped build uses the directories above.
use super::build_identity::Channel;
use std::ffi::OsString;
use std::path::{Component, MAIN_SEPARATOR_STR, Path, PathBuf};
use std::sync::OnceLock;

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
    pub(super) fn development_profiles_dir() -> PathBuf {
        super::home_dir().join(".puppyone-gpui-dev")
    }
    pub(super) fn electron_user_data_under(base: &Path, channel: Channel) -> PathBuf {
        super::pick_electron_dir(base, channel)
    }
    pub(super) fn electron_user_data(channel: Channel) -> Option<PathBuf> {
        Some(electron_user_data_under(&super::home_dir(), channel))
    }
}

/// Names one directory for all of a process's local state.
pub const DATA_DIR_VARIABLE: &str = "PUPPYONE_RUST_DATA_DIR";
/// Pins a source build's development profile, e.g. across checkout moves
/// (1–32 lowercase letters, digits or hyphens). Packaged builds ignore it.
pub const DEVELOPMENT_PROFILE_VARIABLE: &str = "PUPPYONE_DESKTOP_DEV_PROFILE";

/// Where a process keeps its local state: data, configuration, caches,
/// logs, its single-instance lock and control sockets, and the account of
/// its saved sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Profile {
    /// A packaged or release-stamped build: the product's standard
    /// directories, exactly as installed users have them.
    Standard,
    /// `PUPPYONE_RUST_DATA_DIR`: one directory (tests, captures, tools).
    Custom(PathBuf),
    /// A source build run from its checkout: `<development profiles>/<id>`,
    /// where `id` is `PUPPYONE_DESKTOP_DEV_PROFILE` or `worktree-<hash>` of
    /// the checkout. It starts empty and never imports another profile.
    Development { id: String, root: PathBuf },
}

impl Profile {
    /// The one directory holding all of an isolated profile's state.
    pub fn isolated_root(&self) -> Option<&Path> {
        match self {
            Self::Standard => None,
            Self::Custom(root) | Self::Development { root, .. } => Some(root),
        }
    }
    fn data_dir(&self) -> PathBuf {
        self.isolated_root()
            .map_or_else(imp::data_dir, Path::to_path_buf)
    }
    fn config_dir(&self) -> PathBuf {
        self.isolated_root()
            .map_or_else(imp::config_dir, Path::to_path_buf)
    }
    fn cache_dir(&self) -> PathBuf {
        self.isolated_root()
            .map_or_else(imp::cache_dir, |root| root.join("cache"))
    }
    fn logs_dir(&self) -> PathBuf {
        self.isolated_root()
            .map_or_else(imp::logs_dir, |root| root.join("logs"))
    }
}

/// This process's profile (see [`Profile`]).
pub fn profile() -> Profile {
    select_profile(
        std::env::var_os(DATA_DIR_VARIABLE),
        super::build_identity::source_checkout(),
        || {
            let id = development_profile_id(
                std::env::var(DEVELOPMENT_PROFILE_VARIABLE).ok().as_deref(),
                checkout_profile_id_cached,
            )
            .unwrap_or_else(|_| checkout_profile_id_cached());
            let root = imp::development_profiles_dir().join(&id);
            (id, root)
        },
    )
}

fn select_profile(
    custom: Option<OsString>,
    source_checkout: bool,
    development: impl FnOnce() -> (String, PathBuf),
) -> Profile {
    if let Some(dir) = custom.filter(|v| !v.is_empty()) {
        return Profile::Custom(PathBuf::from(dir));
    }
    if !source_checkout {
        return Profile::Standard;
    }
    let (id, root) = development();
    Profile::Development { id, root }
}

/// Why a source build refuses to start: a `PUPPYONE_DESKTOP_DEV_PROFILE`
/// that is not a profile name. `None` for any other build.
pub fn development_profile_error() -> Option<String> {
    if !matches!(profile(), Profile::Development { .. }) {
        return None;
    }
    development_profile_id(
        std::env::var(DEVELOPMENT_PROFILE_VARIABLE).ok().as_deref(),
        checkout_profile_id_cached,
    )
    .err()
}

/// The profile named `explicit` (`PUPPYONE_DESKTOP_DEV_PROFILE`), or the
/// checkout's own ([`checkout_profile_id`]).
pub fn development_profile_id(
    explicit: Option<&str>,
    checkout: impl FnOnce() -> String,
) -> Result<String, String> {
    match explicit.filter(|v| !v.is_empty()) {
        Some(name) if valid_profile_name(name) => Ok(name.to_owned()),
        Some(_) => Err(format!(
            "{DEVELOPMENT_PROFILE_VARIABLE} must be 1–32 lowercase letters, digits or hyphens."
        )),
        None => Ok(checkout()),
    }
}

fn valid_profile_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=32).contains(&bytes.len())
        && bytes[0] != b'-'
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// `worktree-` and the first 12 hex digits of the SHA-256 of `checkout`'s
/// canonical path (symlinks resolved; case folded on Windows), as
/// `tools/open-with.py` computes it.
pub fn checkout_profile_id(checkout: &Path) -> String {
    use sha2::Digest as _;
    let canonical = canonical_user_path_or_self(checkout);
    #[cfg(windows)]
    let key = canonical.to_string_lossy().to_lowercase().into_bytes();
    #[cfg(not(windows))]
    let key = canonical.as_os_str().as_encoded_bytes().to_vec();
    let digest = sha2::Sha256::digest(&key);
    let hex: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    format!("worktree-{hex}")
}

fn checkout_profile_id_cached() -> String {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| checkout_profile_id(&source_checkout_root()))
        .clone()
}

/// The checkout this source build was compiled from: the repository root,
/// two levels above this crate's manifest (`core/platform`).
pub fn source_checkout_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(2)
        .unwrap_or(manifest)
        .to_path_buf()
}

/// The native product's data directory, separate from the Electron
/// product's (see [`profile`]).
pub fn data_dir() -> PathBuf {
    profile().data_dir()
}

/// Per-user configuration directory.
pub fn config_dir() -> PathBuf {
    profile().config_dir()
}

/// Per-user cache directory (update downloads, staging, transient caches).
pub fn cache_dir() -> PathBuf {
    profile().cache_dir()
}

/// Per-user logs directory.
pub fn logs_dir() -> PathBuf {
    profile().logs_dir()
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
    relative.is_empty() || (!leaves_base(&relative) && !is_absolute(&relative))
}

/// Whether a [`relative`] result climbs out of its base: `..` as a whole
/// first segment, never a name that merely begins with two dots
/// (`..notes`).
fn leaves_base(relative: &str) -> bool {
    relative == ".."
        || relative.starts_with("../")
        || relative.starts_with(&format!("..{MAIN_SEPARATOR_STR}"))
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
#[path = "tests.rs"]
mod integration_tests;

#[cfg(test)]
mod unit_tests {
    use super::*;

    /// `permits names beginning with two dots`; `does not treat a sibling
    /// with the same prefix as a descendant`.
    #[test]
    fn containment_compares_whole_segments() {
        assert!(is_same_or_inside("/workspace", "/workspace/..notes"));
        assert!(is_same_or_inside("/workspace", "/workspace/..notes/a.md"));
        assert!(is_same_or_inside("/workspace", "/workspace/a/..b"));
        assert!(!is_same_or_inside("/workspace", "/workspace/../outside.md"));
        assert!(!is_same_or_inside("/workspace", "/"));
        assert!(!is_same_or_inside("/workspace", "/workspace-other/file.md"));
        assert!(is_same_or_inside("/", "/notes/file.md"));
        assert!(leaves_base(".."));
        assert!(leaves_base("../x"));
        assert!(!leaves_base("..x"));
        assert!(!leaves_base("..."));
    }
}
