//! `requireGitRepository` + the Git import source (`project-entry-service.mjs`,
//! `project-import/service.mjs`): a GitHub or GitLab repository cloned into a
//! fresh staging folder beside its destination, then renamed into place.
//! An existing destination is never touched; a cancelled or failed clone
//! leaves nothing behind.
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

mod publication;
pub use publication::Publication;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    GitHub,
    GitLab,
}
impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
        }
    }
    fn for_host(host: &str) -> Option<Self> {
        match host.to_ascii_lowercase().as_str() {
            "github.com" => Some(Self::GitHub),
            "gitlab.com" => Some(Self::GitLab),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    pub url: String,
    pub provider: Provider,
    pub name: String,
    pub namespace: String,
}

fn portable(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}
fn result(url: &str, provider: Provider, segments: &[&str]) -> Option<Repository> {
    let count_ok = match provider {
        Provider::GitHub => segments.len() == 2,
        Provider::GitLab => segments.len() >= 2,
    };
    if !count_ok || !segments.iter().all(|s| portable(s)) {
        return None;
    }
    let last = segments.last()?;
    let name = strip_git_suffix(last);
    (portable(name) && super::templates::require_project_name(name).is_ok()).then(|| Repository {
        url: url.to_owned(),
        provider,
        name: name.to_owned(),
        namespace: segments[..segments.len() - 1].join("/"),
    })
}
fn strip_git_suffix(value: &str) -> &str {
    value
        .get(value.len().saturating_sub(4)..)
        .filter(|suffix| suffix.eq_ignore_ascii_case(".git"))
        .map_or(value, |_| &value[..value.len() - 4])
}
/// Provider recognition for the field's immediate hint. Full URL validation
/// follows on submit; a provider name inside a different host/path is not a host.
pub fn detect(value: &str) -> Option<Provider> {
    let value = value.trim().to_ascii_lowercase();
    let value = ["https://", "http://", "ssh://", "git://"]
        .iter()
        .find_map(|prefix| value.strip_prefix(prefix))
        .unwrap_or(&value);
    let value = value.strip_prefix("git@").unwrap_or(value);
    let (host, _) = value.split_once(['/', ':'])?;
    Provider::for_host(host)
}
/// Typed entry points cannot accept a third provider, and cannot change host.
pub fn parse_for(value: &str, provider: Provider) -> Option<Repository> {
    parse(value).filter(|repository| repository.provider == provider)
}
/// `requireGitRepository`: HTTPS or SSH (`git@host:` or `ssh://git@host/`),
/// no credentials, port, query or fragment; GitHub `owner/name`, GitLab
/// `group/…/name`.
pub fn parse(value: &str) -> Option<Repository> {
    let url = value.trim();
    if url.is_empty() || url.starts_with('-') || url.chars().any(char::is_control) {
        return None;
    }
    static SCP: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^git@(github\.com|gitlab\.com):([A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)+?)(?:\.git)?/?$").unwrap()
    });
    if let Some(parts) = SCP.captures(url) {
        let provider = Provider::for_host(&parts[1])?;
        let segments: Vec<&str> = parts[2].split('/').collect();
        return result(url, provider, &segments);
    }
    let parsed = url::Url::parse(url).ok()?;
    let provider = Provider::for_host(parsed.host_str()?)?;
    let credentials_ok = match parsed.scheme() {
        "https" => parsed.username().is_empty() && parsed.password().is_none(),
        "ssh" => parsed.password().is_none() && matches!(parsed.username(), "" | "git"),
        _ => return None,
    };
    if !credentials_ok
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return None;
    }
    let segments: Vec<&str> = parsed.path().split('/').filter(|s| !s.is_empty()).collect();
    result(url, provider, &segments)
}

/// Clone `repository` into `parent/<name>`; `cancel` stops it.
pub fn clone_into(
    parent: &Path,
    repository: &Repository,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    clone_into_with(parent, repository, cancel, super::git::clone_repository)
}

/// UI-owned clone: cancellation and publication share one atomic boundary.
pub fn clone_with_publication(
    parent: &Path,
    repository: &Repository,
    publication: &Publication,
) -> Result<PathBuf, String> {
    clone_into_using(
        parent,
        repository,
        publication.cancellation(),
        super::git::clone_repository,
        Some(publication),
    )
}

/// Override only Git's transport in tests; staging, cancellation, publication,
/// destination checks and error handling remain the production coordinator.
#[cfg(any(test, feature = "test-support"))]
pub fn clone_with_test_transport(
    parent: &Path,
    repository: &Repository,
    publication: &Publication,
    transport: impl FnOnce(&Path, &str, &AtomicBool) -> Result<(), String>,
) -> Result<PathBuf, String> {
    clone_into_using(
        parent,
        repository,
        publication.cancellation(),
        transport,
        Some(publication),
    )
}

fn clone_into_with(
    parent: &Path,
    repository: &Repository,
    cancel: &AtomicBool,
    clone: impl FnOnce(&Path, &str, &AtomicBool) -> Result<(), String>,
) -> Result<PathBuf, String> {
    clone_into_using(parent, repository, cancel, clone, None)
}

fn clone_into_using(
    parent: &Path,
    repository: &Repository,
    cancel: &AtomicBool,
    clone: impl FnOnce(&Path, &str, &AtomicBool) -> Result<(), String>,
    publication: Option<&Publication>,
) -> Result<PathBuf, String> {
    let check_cancel = || {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            Err("Repository cloning was cancelled.".to_owned())
        } else {
            Ok(())
        }
    };
    check_cancel()?;
    super::templates::require_project_name(&repository.name)?;
    let target = parent.join(&repository.name);
    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(format!(
            "A file or folder named “{}” already exists in that location.",
            repository.name
        ));
    }
    let staging = tempfile::Builder::new()
        .prefix(&format!(".puppyone-import-{}-", repository.name))
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    clone(staging.path(), &repository.url, cancel).map_err(|error| {
        let diagnostic = error.to_ascii_lowercase();
        if ["authentication failed", "could not read username", "permission denied (publickey)", "terminal prompts disabled"]
            .iter().any(|message| diagnostic.contains(message))
        {
            return format!("{} authentication failed. Use an SSH URL with a configured key or sign in with your Git credential helper.", repository.provider.label());
        }
        let line = error
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("Clone failed");
        line.trim().chars().take(300).collect::<String>()
    })?;
    check_cancel()?;
    let publish = || {
        super::templates::publish(staging.path(), &target).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                format!(
                    "A file or folder named “{}” already exists in that location.",
                    repository.name
                )
            } else {
                error.to_string()
            }
        })
    };
    match publication {
        Some(publication) => publication.commit(publish)?,
        None => publish()?,
    }
    // Ownership moves only after the exclusive publication succeeds. On any
    // failure the TempDir still owns and removes only our staged directory.
    let _ = staging.keep();
    Ok(target)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/platform/integration/po_platform/repository_import.rs"]
mod integration_tests;
