//! `publishPreparation`: what a folder needs before it can be sent, none of
//! which needs an account — version history, a first snapshot and a branch
//! to send. Each step reads the repository first, so a prepared folder is
//! left alone and preparing it twice costs nothing.
use super::Code;
use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

/// A local step, in the order a folder needs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    EnablingVersionControl,
    CreatingSnapshot,
    CreatingBranch,
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    crate::platform::process::run(
        crate::platform::git::git_executable(),
        args,
        root,
        None,
        Duration::from_secs(120),
        &AtomicBool::new(false),
    )
    .map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// `prepareWorkspaceForPublish`. `author` (the account's email) signs the
/// first snapshot; without one Git's own identity does, and when that is
/// missing too the snapshot is still required. A failure is the step that
/// is still missing.
pub fn prepare(root: &Path, author: Option<&str>, step: &mut dyn FnMut(Step)) -> Result<(), Code> {
    let repository =
        git(root, &["rev-parse", "--is-inside-work-tree"]).is_ok_and(|out| out.trim() == "true");
    if !repository {
        step(Step::EnablingVersionControl);
        git(root, &["init"]).map_err(|_| Code::RepositoryRequired)?;
    }
    if git(root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).is_err() {
        step(Step::CreatingSnapshot);
        git(root, &["add", "--all"]).map_err(|_| Code::CommitRequired)?;
        let author = author.map(str::trim).filter(|a| !a.is_empty());
        let identity = author.map(|a| (format!("user.name={a}"), format!("user.email={a}")));
        let mut args = Vec::new();
        if let Some((name, email)) = &identity {
            args.extend(["-c", name.as_str(), "-c", email.as_str()]);
        }
        args.extend([
            "commit",
            "--allow-empty",
            "--no-verify",
            "-m",
            "Initial snapshot",
        ]);
        git(root, &args).map_err(|_| Code::CommitRequired)?;
    }
    let named = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .ok()
        .is_some_and(|branch| super::valid_branch(branch.trim()));
    if !named {
        step(Step::CreatingBranch);
        let existing = git(
            root,
            &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
        )
        .map_err(|_| Code::BranchRequired)?;
        let name = branch_name(&existing.lines().collect::<Vec<_>>());
        git(root, &["switch", "-c", &name]).map_err(|_| Code::BranchRequired)?;
    }
    Ok(())
}

/// `isIdentityDeferredPreparation`: what is left needs someone to sign it,
/// not a repair.
pub fn waits_for_identity(code: Code) -> bool {
    matches!(code, Code::CommitRequired | Code::BranchRequired)
}

/// `resolveCloudPublishBranchName`: never a name a local branch has.
pub fn branch_name(existing: &[&str]) -> String {
    for candidate in ["main", "puppyone-publish"] {
        if !existing.contains(&candidate) {
            return candidate.into();
        }
    }
    (2..)
        .map(|n| format!("puppyone-publish-{n}"))
        .find(|name| !existing.contains(&name.as_str()))
        .expect("an unused suffix")
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_client/cloud_access/projects/publication/preparation.rs"]
mod integration_tests;
