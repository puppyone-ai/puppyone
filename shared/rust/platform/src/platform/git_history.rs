//! Commit history for the History timeline: the product's `readGitHistory`
//! (`--name-status` and `--numstat` passes merged per commit). Dates are the
//! author dates in the local zone, so the timeline groups by local day.
use super::{git::git_read as git, git_diff::Status};
use std::{path::Path, sync::atomic::AtomicBool};
mod records;

/// `GIT_HISTORY_LIMIT`.
pub const LIMIT: usize = 100;

/// `GitCommitChange`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitChange {
    pub path: String,
    pub old_path: Option<String>,
    pub status: Status,
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
}

/// `GitCommitSummary`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitSummary {
    pub id: String,
    pub parents: Vec<String>,
    pub author_name: String,
    pub author_email: String,
    /// ISO 8601 in the local zone (`2026-10-24T09:05:00+08:00`).
    pub created_at: Option<String>,
    pub message: String,
    pub changes: Vec<CommitChange>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    pub commits: Vec<CommitSummary>,
    /// The checked-out commit (`HEAD` badge).
    pub head: Option<String>,
}

const FORMAT: &str = "--format=%x00%H%x00%P%x00%an%x00%ae%x00%ad%x00%s%x00";

pub fn history(root: &Path, cancel: &AtomicBool) -> Result<History, String> {
    super::git::coordinator::wait_for_reads(root, cancel)?;
    let head = match git(
        root,
        &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
        None,
        cancel,
    ) {
        Ok(bytes) => String::from_utf8(bytes)
            .map_err(|_| "Invalid Git history HEAD")?
            .trim()
            .to_owned(),
        Err(cause) => {
            // Only an existing repository with a symbolic HEAD whose exact
            // branch has no ref is unborn. Corruption and read/cancel failures
            // must reach the owner's retry state instead of inventing emptiness.
            let symbolic = git(root, &["symbolic-ref", "--quiet", "HEAD"], None, cancel)
                .map_err(|_| cause.clone())?;
            let symbolic = std::str::from_utf8(&symbolic)
                .map_err(|_| cause.clone())?
                .trim();
            if !symbolic.starts_with("refs/heads/") {
                return Err(cause);
            }
            let refs = git(
                root,
                &["for-each-ref", "--format=%(refname)", symbolic],
                None,
                cancel,
            )?;
            if std::str::from_utf8(&refs)
                .map_err(|_| "Invalid Git history refs")?
                .lines()
                .any(|name| name == symbolic)
            {
                return Err(cause);
            }
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err("Git history read cancelled".into());
            }
            return Ok(History::default());
        }
    };
    read_at(root, &head, cancel)
}
fn read_at(root: &Path, head: &str, cancel: &AtomicBool) -> Result<History, String> {
    let limit = LIMIT.to_string();
    // Both passes and the HEAD badge refer to the same immutable commit even
    // if a concurrent local Git command advances or checks out the branch.
    let read = |kind: &str| -> Result<String, String> {
        let bytes = git(
            root,
            &[
                "log",
                "--topo-order",
                "-n",
                &limit,
                "-z",
                "--no-show-signature",
                "--no-ext-diff",
                "--no-textconv",
                "--date=iso-strict-local",
                FORMAT,
                kind,
                head,
                "--",
            ],
            None,
            cancel,
        )?;
        String::from_utf8(bytes)
            .map_err(|_| "Git history contains non-UTF-8 metadata or paths".into())
    };
    let status = read("--name-status")?;
    let numstat = read("--numstat")?;
    let commits = records::parse(&status, &numstat)?;
    if commits.is_empty() {
        return Err("Git history omitted its captured HEAD".into());
    }
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err("Git history read cancelled".into());
    }
    Ok(History {
        commits,
        head: Some(head.into()),
    })
}

#[cfg(test)]
#[path = "../../../../../tests/regression/source-control/integration/po_platform/git_history.rs"]
mod integration_tests;
