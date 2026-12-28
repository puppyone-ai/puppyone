//! `cloud-publish-git.mjs` + `cloud-publish-git-credentials.mjs`: the Git side
//! of a first publication through the stock `git` CLI.
//!
//! - One canonical remote named `puppyone`, created only by this operation.
//! - The secret reaches Git only through the system's secure credential
//!   helper, installed URL-scoped in the repository's local config with an
//!   ownership marker and a snapshot of what it replaced, so cleanup restores
//!   exactly the previous values. Every network command resets the inherited
//!   helper chain on the command line for that URL.
//! - The push sends one immutable commit to `refs/heads/main` with
//!   `--force-with-lease=refs/heads/main:` (the destination must be absent).
use super::{
    Code, PublishError,
    journal::{CredentialConfig, Record, commit_id},
    transfer::{ProgressReader, Transfer, strip_progress_output},
};
use base64::Engine as _;
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub const REMOTE: &str = "puppyone";
pub const DESTINATION_REF: &str = "refs/heads/main";
const LOCAL_TIMEOUT: Duration = Duration::from_secs(30);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(60);
/// `CLOUD_INITIAL_PUSH_TIMEOUT_MS`.
const PUSH_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// A single push may carry at most 2 GiB.
pub const PUSH_LIMIT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const LFS_PREAMBLE: &str = "version https://git-lfs.github.com/spec/v1";

/// What `git remote` says about `puppyone`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remote {
    Missing,
    Exact(String),
    Conflict,
}

/// Identity of a repository worktree (`resolveGitRepositoryIdentity`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    pub top_level: PathBuf,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub head: Option<String>,
    pub branch: Option<String>,
    pub commits: u64,
    pub dirty: bool,
}

/// The Git operations the coordinator needs.
pub trait GitOps: Send + Sync {
    fn identity(&self, root: &Path) -> Result<Identity, PublishError>;
    fn status(&self, root: &Path) -> Result<Status, PublishError>;
    fn remote(&self, root: &Path) -> Result<Remote, PublishError>;
    fn source_commit(&self, root: &Path, branch: &str) -> Result<String, PublishError>;
    fn preflight(&self, root: &Path, commit: &str) -> Result<(), PublishError>;
    fn commit_exists(&self, root: &Path, commit: &str) -> bool;
    fn prepare_credential_config(
        &self,
        root: &Path,
        url: &str,
        operation: &str,
    ) -> Result<CredentialConfig, PublishError>;
    /// Stores the credential and creates the remote when missing; `Ok(true)`
    /// when it was created now.
    fn configure_remote(
        &self,
        root: &Path,
        record: &Record,
        secret: &str,
    ) -> Result<bool, PublishError>;
    /// Sends the attempt's commit, reporting Git's own progress to
    /// `on_transfer` as it goes.
    fn push(
        &self,
        root: &Path,
        record: &Record,
        secret: &str,
        on_transfer: &(dyn Fn(Transfer) + Sync),
    ) -> Result<(), PublishError>;
    /// `readInitialPushReceipt`: Cloud's record of the current attempt — its
    /// commit when committed onto an absent `main`, an error when rejected,
    /// `None` when it says nothing.
    fn receipt(&self, record: &Record, secret: &str) -> Result<Option<String>, PublishError>;
    /// `refs/heads/main` on the canonical URL (`None`: absent).
    fn remote_main(
        &self,
        root: &Path,
        record: &Record,
        secret: &str,
    ) -> Result<Option<String>, PublishError>;
    fn finalize(&self, root: &Path, record: &Record) -> Result<(), PublishError>;
    fn cleanup(&self, root: &Path, record: &Record) -> Result<(), PublishError>;
}

/// The stock `git` CLI. `helper` overrides the secure helper (tests).
pub struct Cli {
    pub helper: Option<String>,
}

fn git(
    root: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    timeout: Duration,
) -> Result<String, String> {
    crate::platform::process::run(
        crate::platform::git::git_executable(),
        args,
        root,
        input,
        timeout,
        &AtomicBool::new(false),
    )
    .map(|out| String::from_utf8_lossy(&out).into_owned())
}
fn local(root: &Path, args: &[&str]) -> Result<String, String> {
    git(root, args, None, LOCAL_TIMEOUT)
}
fn values(out: Result<String, String>) -> Vec<String> {
    out.map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// `credentialScope`.
struct Scope {
    helper: String,
    marker: String,
    snapshot: String,
    use_http_path: String,
}
fn scope(url: &str) -> Result<Scope, PublishError> {
    let parsed = url::Url::parse(url).map_err(|_| config_conflict("URL is invalid"))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(config_conflict("URL is invalid"));
    }
    let prefix = format!("credential.{parsed}");
    Ok(Scope {
        helper: format!("{prefix}.helper"),
        marker: format!("{prefix}.puppyonemanaged"),
        snapshot: format!("{prefix}.puppyonesnapshot"),
        use_http_path: format!("{prefix}.useHttpPath"),
    })
}
fn config_conflict(detail: &str) -> PublishError {
    PublishError::new(
        Code::RemoteConfigFailed,
        format!("PuppyOne credential configuration: {detail}."),
        false,
    )
}
/// `isKnownSecureCredentialHelper`: never a `!` shell command or a path.
pub fn secure_helper(value: &str) -> bool {
    matches!(
        value.trim().to_lowercase().as_str(),
        "osxkeychain"
            | "manager"
            | "manager-core"
            | "git-credential-manager"
            | "git-credential-manager-core"
            | "libsecret"
            | "secretservice"
            | "pass"
    )
}
fn encode(config: &CredentialConfig) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(serde_json::to_vec(config).unwrap_or_default())
}
/// `secureCredentialCommandArgs`: command-line config outranks the local
/// file, and the empty helper resets the inherited chain for this URL.
pub(super) fn secure_args(
    url: &str,
    config: &CredentialConfig,
    args: &[&str],
) -> Result<Vec<String>, PublishError> {
    let scope = scope(url)?;
    let mut all = vec![
        "-c".to_owned(),
        format!("{}=", scope.helper),
        "-c".to_owned(),
        format!("{}={}", scope.helper, config.helper),
        "-c".to_owned(),
        format!("{}=true", scope.use_http_path),
    ];
    all.extend(args.iter().map(|a| (*a).to_owned()));
    Ok(all)
}
fn credential_input(url: &str, username: &str, password: Option<&str>) -> String {
    let parsed = url::Url::parse(url).ok();
    let (protocol, host, path) = parsed
        .map(|u| {
            let host = match u.port() {
                Some(port) => format!("{}:{port}", u.host_str().unwrap_or_default()),
                None => u.host_str().unwrap_or_default().to_owned(),
            };
            (
                u.scheme().to_owned(),
                host,
                u.path().trim_start_matches('/').to_owned(),
            )
        })
        .unwrap_or_default();
    let mut text = format!("protocol={protocol}\nhost={host}\npath={path}\nusername={username}\n");
    if let Some(password) = password {
        text.push_str(&format!("password={password}\n"));
    }
    text.push('\n');
    text
}
#[derive(Debug, PartialEq, Eq)]
struct Scoped {
    helpers: Vec<String>,
    use_http_path: Vec<String>,
    markers: Vec<String>,
    snapshots: Vec<String>,
}
fn read_scoped(root: &Path, scope: &Scope) -> Scoped {
    let get = |key: &str| values(local(root, &["config", "--local", "--get-all", key]));
    Scoped {
        helpers: get(&scope.helper),
        use_http_path: get(&scope.use_http_path),
        markers: get(&scope.marker),
        snapshots: get(&scope.snapshot),
    }
}
fn replace(root: &Path, key: &str, new: &[String]) -> Result<(), PublishError> {
    if local(root, &["config", "--local", "--unset-all", key]).is_ok() {
        wrote();
    }
    for value in new {
        local(root, &["config", "--local", "--add", key, value])
            .map_err(|_| config_conflict("unable to write the local config"))?;
        wrote();
    }
    Ok(())
}
#[cfg(test)]
thread_local! {
    /// Tests: the process stops after this many more successful config writes.
    pub(super) static CRASH_AFTER_WRITES: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}
/// A config write landed: a crash boundary.
fn wrote() {
    #[cfg(test)]
    CRASH_AFTER_WRITES.with(|left| match left.get() {
        Some(1) => {
            left.set(None);
            std::panic::panic_any(ConfigCrash);
        }
        Some(n) => left.set(Some(n - 1)),
        None => {}
    });
}
#[cfg(test)]
pub(super) struct ConfigCrash;
/// `MAX_CONFIG_VALUES`, `MAX_CONFIG_VALUE_BYTES`, `MAX_ENCODED_SNAPSHOT_LENGTH`:
/// the scope a snapshot preserves must fit the durable metadata.
fn bounded(config: &CredentialConfig) -> Result<(), PublishError> {
    let fits = |values: &[String]| values.len() <= 64 && values.iter().all(|v| v.len() <= 4096);
    if !fits(&config.previous_helpers)
        || !fits(&config.previous_use_http_path)
        || encode(config).len() > 64 * 1024
    {
        return Err(config_conflict(
            "the existing scoped credential config is too large to preserve",
        ));
    }
    Ok(())
}
/// `assertManaged`: the URL scope is still exactly what this operation
/// installed; a concurrent local change fails closed.
pub(super) fn assert_managed(
    root: &Path,
    config: &CredentialConfig,
    operation: &str,
) -> Result<(), PublishError> {
    let scope = scope(&config.scope_url)?;
    let expected = Scoped {
        helpers: vec![String::new(), config.helper.clone()],
        use_http_path: vec!["true".into()],
        markers: vec![operation.to_owned()],
        snapshots: vec![encode(config)],
    };
    if read_scoped(root, &scope) != expected {
        return Err(config_conflict(
            "managed credential configuration changed during the Git operation",
        ));
    }
    Ok(())
}
impl Cli {
    pub(super) fn install(
        &self,
        root: &Path,
        config: &CredentialConfig,
        operation: &str,
    ) -> Result<(), PublishError> {
        let scope = scope(&config.scope_url)?;
        // Ownership metadata first: a crash between writes stays recoverable.
        replace(root, &scope.snapshot, &[encode(config)])?;
        replace(root, &scope.marker, &[operation.to_owned()])?;
        replace(root, &scope.use_http_path, &["true".to_owned()])?;
        replace(root, &scope.helper, &[String::new(), config.helper.clone()])
    }
    pub(super) fn restore(
        &self,
        root: &Path,
        config: &CredentialConfig,
    ) -> Result<(), PublishError> {
        let scope = scope(&config.scope_url)?;
        replace(root, &scope.helper, &config.previous_helpers)?;
        replace(root, &scope.use_http_path, &config.previous_use_http_path)?;
        replace(root, &scope.marker, &[])?;
        replace(root, &scope.snapshot, &[])
    }
    /// `approve`: store, then read back the same secret (`credential fill`).
    pub(super) fn approve(
        &self,
        root: &Path,
        record: &Record,
        secret: &str,
    ) -> Result<(), PublishError> {
        let (url, config, user) = complete(record)?;
        self.install(root, config, &record.operation_id)?;
        let args = secure_args(url, config, &["credential", "approve"])?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        git(
            root,
            &args,
            Some(credential_input(url, user, Some(secret)).as_bytes()),
            LOCAL_TIMEOUT,
        )
        .map_err(|_| self.rollback(root, record, "storing the Git credential"))?;
        let fill = secure_args(url, config, &["credential", "fill"])?;
        let fill: Vec<&str> = fill.iter().map(String::as_str).collect();
        let returned = git(
            root,
            &fill,
            Some(credential_input(url, user, None).as_bytes()),
            LOCAL_TIMEOUT,
        )
        .map_err(|_| self.rollback(root, record, "reading back the Git credential"))?;
        let password = returned
            .lines()
            .take_while(|l| !l.is_empty())
            .find_map(|l| l.strip_prefix("password="));
        if password != Some(secret) {
            return Err(self.rollback(root, record, "verifying the secure Git credential helper"));
        }
        Ok(())
    }
    fn reject(&self, root: &Path, record: &Record) {
        if let Ok((url, config, user)) = complete(record)
            && let Ok(args) = secure_args(url, config, &["credential", "reject"])
        {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let _ = git(
                root,
                &args,
                Some(credential_input(url, user, None).as_bytes()),
                LOCAL_TIMEOUT,
            );
        }
    }
    fn rollback(&self, root: &Path, record: &Record, stage: &str) -> PublishError {
        self.reject(root, record);
        if let Some(config) = &record.credential_config_snapshot {
            let _ = self.restore(root, config);
        }
        PublishError::new(
            Code::RemoteConfigFailed,
            format!("Unable to finish {stage}."),
            true,
        )
    }
    fn secure(&self, record: &Record, args: &[&str]) -> Result<Vec<String>, PublishError> {
        let (url, config, _) = complete(record)?;
        secure_args(url, config, args)
    }
}
fn complete(record: &Record) -> Result<(&str, &CredentialConfig, &str), PublishError> {
    match (
        record.canonical_remote_url.as_deref(),
        record.credential_config_snapshot.as_ref(),
        record.credential_username.as_deref(),
        record.project_id.as_deref(),
        record.credential_id.as_deref(),
    ) {
        (Some(url), Some(config), Some(user), Some(_), Some(_)) => Ok((url, config, user)),
        _ => Err(PublishError::new(
            Code::CredentialFailed,
            "Pending credential state is incomplete.",
            false,
        )),
    }
}
/// `contracts/cloud-git-acceptance-v1.json`, byte for byte as Cloud and the
/// product pin it: what a first push may contain and how Cloud says no.
pub const ACCEPTANCE_CONTRACT: &str =
    include_str!("../../../../../contracts/cloud-git-acceptance-v1.json");
/// `CLOUD_GIT_LIMIT_CODES`: Cloud appends `(puppyone-refusal=<code>)` to the
/// reason of a push a fixed budget refused; the same content can never
/// pass, so it is a size refusal, not a retry.
pub const LIMIT_CODES: [&str; 9] = [
    "git_graph_limit",
    "git_object_count_limit",
    "git_pack_too_large",
    "git_processing_disk_limit",
    "git_processing_metadata_limit",
    "git_processing_output_limit",
    "git_published_object_count_limit",
    "git_single_object_limit",
    "git_stored_pack_too_large",
];
/// `pushRefusalCode`: the contract code Cloud named for this refusal.
pub fn refusal_code(diagnostic: &str) -> Option<&str> {
    static CODE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\(puppyone-refusal=([a-z][a-z0-9_]{0,79})\)").unwrap()
    });
    CODE.captures(diagnostic)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
}
/// `isPushPackLimitFailure`: the single-push size, in any server's words.
pub fn pack_limit_failure(diagnostic: &str) -> bool {
    static PACK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)Git pack exceeds the \d+-byte limit|pack exceeds maximum allowed size|HTTP (?:code )?413\b|returned error: 413\b|Git request body (?:is|exceeds)",
        )
        .unwrap()
    });
    PACK.is_match(diagnostic)
}
/// `isPushLimitFailure`: a contract code first; a code this release does
/// not know, or a server before the codes, falls back to the words — the
/// native Version Engine's first, then the `incoming … budget` forms.
pub fn push_limit_failure(diagnostic: &str) -> bool {
    static PROCESSING: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)Git (?:pack )?(?:single-object|graph|object count|temporary disk|output|metadata) budget exceeded",
            r"|published object count budget exceeded",
            r"|completed Git pack exceeds the storage processing budget",
            r"|incoming (?:pack (?:expansion|byte)|expanded pack) budget exceeded",
        ))
        .unwrap()
    });
    if refusal_code(diagnostic).is_some_and(|code| LIMIT_CODES.contains(&code)) {
        return true;
    }
    pack_limit_failure(diagnostic) || PROCESSING.is_match(diagnostic)
}
/// A failed first push, settled by what Cloud says: the attempt's receipt
/// first (a lost response resolves without asking for the ref), then one
/// bounded read of Cloud main. Landed: `Ok`. Another commit on main: a
/// conflict. Otherwise a limit refusal, then Cloud's rejection of this
/// attempt, win over the disconnect Git may append (`stderr` holds Git's
/// diagnostic without its progress).
pub(super) fn settle_failed_push(
    stderr: &str,
    commit: &str,
    receipt: Result<Option<String>, PublishError>,
    remote_main: impl FnOnce() -> Option<String>,
) -> Result<(), PublishError> {
    let (landed, rejection) = match receipt {
        Ok(landed) => (landed, None),
        Err(rejection) => (None, Some(rejection)),
    };
    let head = landed.or_else(remote_main);
    if head.as_deref() == Some(commit) {
        return Ok(());
    }
    if head.is_some() {
        return Err(PublishError::new(
            Code::RemoteRefConflict,
            "Cloud main changed while the initial push was in flight.",
            false,
        ));
    }
    if push_limit_failure(stderr) {
        return Err(push_failure(stderr));
    }
    Err(rejection.unwrap_or_else(|| push_failure(stderr)))
}
/// What a failed first push is, once Cloud main is known not to hold its
/// commit: an explicit refusal wins over the disconnect Git may append.
pub(super) fn push_failure(stderr: &str) -> PublishError {
    if push_limit_failure(stderr) {
        return PublishError::new(
            Code::PushLimitExceeded,
            if pack_limit_failure(stderr) {
                "This upload exceeds the allowed size. A single Cloud push can be at most 2 GiB. Reduce the upload size before trying again."
            } else {
                "This upload exceeds a Cloud processing limit. Reduce its size before trying again."
            },
            true,
        );
    }
    if uncertain_push_failure(stderr) {
        return PublishError::new(
            Code::PushUncertain,
            "The connection was interrupted. Retry to check the result and send again if needed.",
            true,
        );
    }
    PublishError::new(
        Code::PushFailed,
        "Cloud did not accept the upload. Retry after correcting the cause.",
        true,
    )
}
/// `isUncertainPushFailure`: transport loss after the request may have
/// arrived.
pub fn uncertain_push_failure(stderr: &str) -> bool {
    let text = stderr.to_lowercase();
    [
        "the remote end hung up",
        "connection reset",
        "timed out",
        "timeout",
        "early eof",
        "broken pipe",
        "rpc failed",
        "cancelled",
        "could not read from remote",
        "http/2 stream",
        "ssl_error",
        "502",
        "503",
        "504",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

impl GitOps for Cli {
    fn identity(&self, root: &Path) -> Result<Identity, PublishError> {
        let required = || {
            PublishError::new(
                Code::RepositoryRequired,
                "Current workspace is not a Git repository.",
                false,
            )
        };
        let out = local(
            root,
            &[
                "rev-parse",
                "--absolute-git-dir",
                "--git-common-dir",
                "--show-toplevel",
            ],
        )
        .map_err(|_| required())?;
        let mut lines = out.lines();
        let (Some(git_dir), Some(common), Some(top)) = (lines.next(), lines.next(), lines.next())
        else {
            return Err(required());
        };
        let common = PathBuf::from(common);
        let common = if common.is_absolute() {
            common
        } else {
            root.join(common)
        };
        Ok(Identity {
            git_dir: PathBuf::from(git_dir),
            common_dir: crate::platform::paths::canonical_user_path_or_self(&common),
            top_level: PathBuf::from(top),
        })
    }
    fn status(&self, root: &Path) -> Result<Status, PublishError> {
        let head = local(root, &["rev-parse", "--verify", "--quiet", "HEAD"])
            .ok()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| commit_id(s));
        let branch = local(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let commits = head
            .as_ref()
            .and_then(|_| local(root, &["rev-list", "--count", "HEAD"]).ok())
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        let dirty = local(
            root,
            &["status", "--porcelain=v1", "--untracked-files=normal"],
        )
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
        Ok(Status {
            head,
            branch,
            commits,
            dirty,
        })
    }
    fn remote(&self, root: &Path) -> Result<Remote, PublishError> {
        let names = values(local(root, &["remote"]));
        let collisions: Vec<&String> = names
            .iter()
            .filter(|n| n.eq_ignore_ascii_case(REMOTE))
            .collect();
        if collisions.is_empty() {
            return Ok(Remote::Missing);
        }
        if collisions.len() != 1 || collisions[0] != REMOTE {
            return Ok(Remote::Conflict);
        }
        let fetch = values(local(root, &["remote", "get-url", "--all", REMOTE]));
        let push = values(local(
            root,
            &["remote", "get-url", "--push", "--all", REMOTE],
        ));
        Ok(
            if fetch.len() == 1 && push.len() == 1 && fetch[0] == push[0] {
                Remote::Exact(fetch[0].clone())
            } else {
                Remote::Conflict
            },
        )
    }
    fn source_commit(&self, root: &Path, branch: &str) -> Result<String, PublishError> {
        let missing = || {
            PublishError::new(
                Code::SourceMissing,
                format!("Source branch '{branch}' is unavailable."),
                false,
            )
        };
        let commit = local(
            root,
            &[
                "rev-parse",
                "--verify",
                &format!("refs/heads/{branch}^{{commit}}"),
            ],
        )
        .map_err(|_| missing())?
        .trim()
        .to_lowercase();
        if commit_id(&commit) {
            Ok(commit)
        } else {
            Err(missing())
        }
    }
    /// `assertVersionEnginePreflight`: content the Cloud repository cannot
    /// represent, checked before any Cloud mutation so that a refusal never
    /// leaves an empty Project behind. The native Version Engine accepts
    /// any commit graph, merge tips included; only Git LFS pointers stay
    /// unsupported, and the pack must fit the single-push limit.
    fn preflight(&self, root: &Path, commit: &str) -> Result<(), PublishError> {
        local(root, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).map_err(|_| {
            PublishError::new(
                Code::CommitRequired,
                "Unable to inspect the expected Git commit.",
                false,
            )
        })?;
        let pattern = format!("^{}$", regex_escape(LFS_PREAMBLE));
        let matches = match local(
            root,
            &[
                "grep",
                "-z",
                "-l",
                "--full-name",
                "-e",
                &pattern,
                commit,
                "--",
            ],
        ) {
            Ok(matches) => Some(matches),
            // `git grep` exits 1, silently, when nothing matches.
            Err(stderr) if stderr.is_empty() => None,
            Err(_) => {
                return Err(PublishError::new(
                    Code::LfsUnsupported,
                    "Unable to complete the Git LFS preflight.",
                    false,
                ));
            }
        };
        if let Some(matches) = matches {
            for entry in matches.split('\0').filter(|e| !e.is_empty()) {
                let path = entry.strip_prefix(&format!("{commit}:")).unwrap_or(entry);
                let spec = format!("{commit}:{path}");
                let size: u64 = local(root, &["cat-file", "-s", &spec])
                    .ok()
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(u64::MAX);
                if size > 512 {
                    continue;
                }
                let body = local(root, &["cat-file", "blob", &spec]).unwrap_or_default();
                if lfs_pointer(&body) {
                    return Err(PublishError::new(
                        Code::LfsUnsupported,
                        "Git LFS pointer files are not supported by the Puppyone Cloud repository engine.",
                        false,
                    ));
                }
            }
        }
        // The whole history is one pack; estimate it from the object sizes.
        let objects = local(root, &["rev-list", "--objects", "--disk-usage", commit])
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok());
        if objects.is_some_and(|bytes| bytes > PUSH_LIMIT_BYTES) {
            return Err(PublishError::new(
                Code::PushLimitExceeded,
                "This project is larger than a single Cloud upload allows (2 GB).",
                true,
            ));
        }
        Ok(())
    }
    fn commit_exists(&self, root: &Path, commit: &str) -> bool {
        commit_id(commit)
            && local(root, &["cat-file", "-e", &format!("{commit}^{{commit}}")]).is_ok()
    }
    fn prepare_credential_config(
        &self,
        root: &Path,
        url: &str,
        _operation: &str,
    ) -> Result<CredentialConfig, PublishError> {
        let scope = scope(url)?;
        let current = read_scoped(root, &scope);
        if !current.markers.is_empty() || !current.snapshots.is_empty() {
            return Err(config_conflict(
                "a managed scope already exists for this URL",
            ));
        }
        let helper = match &self.helper {
            Some(helper) => helper.clone(),
            None => {
                let matched = values(local(
                    root,
                    &["config", "--get-urlmatch", "credential.helper", url],
                ));
                let general = values(local(root, &["config", "--get-all", "credential.helper"]));
                matched
                    .into_iter()
                    .chain(general)
                    .find(|h| secure_helper(h))
                    .map(|h| h.trim().to_lowercase())
                    .or_else(|| {
                        crate::platform::conventions::Conventions::current()
                            .default_git_credential_helper
                            .map(str::to_owned)
                    })
                    .ok_or_else(|| {
                        PublishError::new(
                            Code::RemoteConfigFailed,
                            "No secure Git credential helper is configured. Install Git Credential Manager or libsecret.",
                            false,
                        )
                    })?
            }
        };
        let config = CredentialConfig {
            version: 1,
            scope_url: url::Url::parse(url)
                .map(|u| u.to_string())
                .unwrap_or_default(),
            helper,
            previous_helpers: current.helpers,
            previous_use_http_path: current.use_http_path,
        };
        bounded(&config)?;
        Ok(config)
    }
    fn configure_remote(
        &self,
        root: &Path,
        record: &Record,
        secret: &str,
    ) -> Result<bool, PublishError> {
        let (url, _, _) = complete(record)?;
        if !self.commit_exists(root, &record.attempt.commit_oid) {
            return Err(PublishError::new(
                Code::CommitRequired,
                "The selected push commit is no longer available locally.",
                false,
            ));
        }
        let remote = self.remote(root)?;
        let ours = record.remote_add_intent && remote == Remote::Exact(url.to_owned());
        if remote != Remote::Missing && !ours {
            return Err(PublishError::new(
                Code::RemoteConflict,
                "A Git remote named 'puppyone' already exists with a different canonical URL.",
                false,
            ));
        }
        self.approve(root, record, secret)?;
        let created = remote == Remote::Missing;
        if created {
            local(root, &["remote", "add", REMOTE, url])
                .map_err(|_| self.rollback(root, record, "creating the local Cloud remote"))?;
        }
        if self.remote(root)? != Remote::Exact(url.to_owned()) {
            return Err(PublishError::new(
                Code::RemoteConflict,
                "Canonical PuppyOne Git remote changed during publish.",
                false,
            ));
        }
        let (_, config, _) = complete(record)?;
        assert_managed(root, config, &record.operation_id)?;
        Ok(created)
    }
    fn push(
        &self,
        root: &Path,
        record: &Record,
        secret: &str,
        on_transfer: &(dyn Fn(Transfer) + Sync),
    ) -> Result<(), PublishError> {
        let (url, _, _) = complete(record)?;
        if self.remote(root)? != Remote::Exact(url.to_owned()) {
            return Err(PublishError::new(
                Code::RemoteConflict,
                "Canonical PuppyOne Git remote changed during publish.",
                false,
            ));
        }
        self.approve(root, record, secret)?;
        let header = format!(
            "http.{url}.extraHeader=X-PuppyOne-Initial-Attempt: {}",
            record.attempt.attempt_id
        );
        let lease = format!("--force-with-lease={DESTINATION_REF}:");
        let refspec = format!("{}:{DESTINATION_REF}", record.attempt.commit_oid);
        let args = self.secure(
            record,
            // Git writes its progress without a terminal only when asked.
            &[
                "-c",
                &header,
                "push",
                "--porcelain",
                "--progress",
                &lease,
                url,
                &refspec,
            ],
        )?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let (_, config, _) = complete(record)?;
        let mut reader = ProgressReader::new(on_transfer, Instant::now);
        let pushed = crate::platform::process::run_observed(
            crate::platform::git::git_executable(),
            &args,
            root,
            None,
            PUSH_TIMEOUT,
            &AtomicBool::new(false),
            crate::platform::process::OutputOptions {
                // Progress redraws are most of what a long push prints.
                limits: crate::platform::process::OutputLimits {
                    stdout: 8 * 1024 * 1024,
                    stderr: 4 * 1024 * 1024,
                },
                environment: &[],
            },
            Some(&mut |chunk: &[u8]| reader.write(chunk)),
        );
        match pushed {
            Ok(_) => assert_managed(root, config, &record.operation_id),
            Err(stderr) => {
                settle_failed_push(
                    &strip_progress_output(&stderr),
                    &record.attempt.commit_oid,
                    self.receipt(record, secret),
                    || self.remote_main(root, record, secret).ok().flatten(),
                )?;
                assert_managed(root, config, &record.operation_id)
            }
        }
    }
    fn receipt(&self, record: &Record, secret: &str) -> Result<Option<String>, PublishError> {
        super::receipt::initial_push_receipt(&super::receipt::Http, record, secret)
    }
    fn remote_main(
        &self,
        root: &Path,
        record: &Record,
        secret: &str,
    ) -> Result<Option<String>, PublishError> {
        let (url, _, _) = complete(record)?;
        let _ = secret;
        let args = self.secure(record, &["ls-remote", "--refs", url, DESTINATION_REF])?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = git(root, &args, None, NETWORK_TIMEOUT).map_err(|_| {
            PublishError::new(Code::PushUncertain, "Unable to read Cloud main.", true)
        })?;
        let lines: Vec<&str> = out
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        match lines.as_slice() {
            [] => Ok(None),
            [line] => {
                let mut parts = line.split_whitespace();
                match (parts.next(), parts.next()) {
                    (Some(oid), Some(DESTINATION_REF)) if commit_id(oid) => {
                        Ok(Some(oid.to_lowercase()))
                    }
                    _ => Err(PublishError::new(
                        Code::PushFailed,
                        "Cloud main ref response is invalid.",
                        false,
                    )),
                }
            }
            _ => Err(PublishError::new(
                Code::PushFailed,
                "Cloud main ref response is ambiguous.",
                false,
            )),
        }
    }
    /// `finalizeUpstreamAndStatus`: the tracking ref and upstream of the
    /// source branch.
    fn finalize(&self, root: &Path, record: &Record) -> Result<(), PublishError> {
        if let Ok((_, config, _)) = complete(record) {
            assert_managed(root, config, &record.operation_id)?;
        }
        let failed = || {
            PublishError::new(
                Code::LocalFinalizeFailed,
                "Unable to finish the local setup.",
                true,
            )
        };
        local(
            root,
            &[
                "update-ref",
                &format!("refs/remotes/{REMOTE}/main"),
                &record.attempt.commit_oid,
            ],
        )
        .map_err(|_| failed())?;
        local(
            root,
            &[
                "branch",
                &format!("--set-upstream-to={REMOTE}/main"),
                &record.selected_source_branch,
            ],
        )
        .map_err(|_| failed())?;
        Ok(())
    }
    /// `cleanupAfterServerAbandon`: forget the credential, restore the
    /// helper config and remove the remote this operation created.
    fn cleanup(&self, root: &Path, record: &Record) -> Result<(), PublishError> {
        if let Some(config) = &record.credential_config_snapshot {
            self.reject(root, record);
            self.restore(root, config)?;
        }
        if (record.remote_add_intent || record.remote_created_by_operation)
            && let Some(url) = &record.canonical_remote_url
            && self.remote(root)? == Remote::Exact(url.clone())
        {
            local(root, &["remote", "remove", REMOTE]).map_err(|_| {
                PublishError::new(
                    Code::CleanupFailed,
                    "Unable to remove the local Cloud remote.",
                    true,
                )
            })?;
        }
        Ok(())
    }
}
/// A Git LFS pointer, not a file that merely starts like one: the
/// preamble, a SHA-256 oid and a size.
fn lfs_pointer(body: &str) -> bool {
    static FIELDS: std::sync::LazyLock<(regex::Regex, regex::Regex)> =
        std::sync::LazyLock::new(|| {
            (
                regex::Regex::new(r"(?i)\noid sha256:[0-9a-f]{64}\n").unwrap(),
                regex::Regex::new(r"\nsize \d+(?:\n|$)").unwrap(),
            )
        });
    let body = format!("\n{body}");
    body.starts_with(&format!("\n{LFS_PREAMBLE}\n"))
        && FIELDS.0.is_match(&body)
        && FIELDS.1.is_match(&body)
}
fn regex_escape(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            if ".*+?^${}()|[]\\".contains(c) {
                vec!['\\', c]
            } else {
                vec![c]
            }
        })
        .collect()
}

/// Publication, reconciliation and cleanup share the local Git ref owner.
pub(super) fn repository_ownership(
    common: &Path,
) -> Result<crate::platform::git::coordinator::Lease<'static>, PublishError> {
    use crate::platform::git::coordinator::{GLOBAL, Key};
    let failure = |error: String| PublishError::new(Code::RepositoryRequired, error, true);
    let common =
        crate::platform::paths::canonical_user_path(common).map_err(|e| failure(e.to_string()))?;
    GLOBAL
        .acquire(&[Key::Repository(common)], &AtomicBool::new(false))
        .map_err(failure)
}

/// The remotes as a person reviewed them: each name with its fetch and
/// push URLs, in order.
pub(crate) type Reviewed = Vec<(String, String, String)>;
pub(crate) fn reviewed_remotes(root: &Path) -> Reviewed {
    let mut remotes: Reviewed = Vec::new();
    for line in local(root, &["remote", "-v"]).unwrap_or_default().lines() {
        let mut parts = line.split_whitespace();
        let (Some(name), Some(url), Some(kind)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let index = match remotes.iter().position(|(n, _, _)| n == name) {
            Some(index) => index,
            None => {
                remotes.push((name.to_owned(), String::new(), String::new()));
                remotes.len() - 1
            }
        };
        if kind == "(push)" {
            remotes[index].2 = url.to_owned();
        } else {
            remotes[index].1 = url.to_owned();
        }
    }
    remotes
}
/// `detachManaged` + removing the remote: the local half of replacing a
/// Cloud association whose Project no longer exists. Nothing happens unless
/// every remote is still as it was reviewed — `puppyone` at the reviewed
/// URL, the same push URLs, no other remote changed — checked again after
/// the credential is forgotten, before the remote goes.
pub(crate) fn detach(root: &Path, reviewed_url: &str, reviewed: &Reviewed) -> Result<(), PublishError> {
    let cli = Cli { helper: None };
    let _ownership = repository_ownership(&cli.identity(root)?.common_dir)?;
    let changed = || {
        PublishError::new(
            Code::RemoteConflict,
            "Git remotes changed after they were reviewed.",
            false,
        )
    };
    if cli.remote(root)? != Remote::Exact(reviewed_url.to_owned())
        || reviewed_remotes(root) != *reviewed
    {
        return Err(changed());
    }
    let scope = scope(reviewed_url)?;
    let current = read_scoped(root, &scope);
    if !current.markers.is_empty() || !current.snapshots.is_empty() {
        if current.snapshots.len() != 1 {
            return Err(config_conflict("managed metadata is ambiguous"));
        }
        let config: CredentialConfig = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(current.snapshots[0].as_bytes())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or_else(|| config_conflict("managed snapshot is corrupt"))?;
        if let Ok(args) = secure_args(reviewed_url, &config, &["credential", "reject"]) {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let _ = git(
                root,
                &args,
                Some(credential_input(reviewed_url, super::api::GIT_USERNAME, None).as_bytes()),
                LOCAL_TIMEOUT,
            );
        }
        cli.restore(root, &config)?;
    }
    if reviewed_remotes(root) != *reviewed {
        return Err(changed());
    }
    local(root, &["remote", "remove", REMOTE]).map_err(|_| {
        PublishError::new(
            Code::RemoteConfigFailed,
            "Unable to remove the Cloud remote.",
            true,
        )
    })?;
    Ok(())
}
