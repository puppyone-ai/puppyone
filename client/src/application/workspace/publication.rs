//! A local checkout can lose its Cloud link without modifying the Cloud project.
//! Capture the exact repository and reviewed remotes off the UI thread.
use crate::cloud_access::projects::publication::{
    Code, PublishError,
    git::{self, Cli, GitOps as _, Remote},
};
use crate::cloud_access::{
    account::{Broker, Cancellation, Error, model::Binding},
    repository::{self, Context, Precheck},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, PartialEq, Eq)]
pub struct ReviewedLink {
    root: PathBuf,
    url: String,
    remotes: git::Reviewed,
}

// Git URLs can carry credentials and must not enter diagnostics.
impl std::fmt::Debug for ReviewedLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewedLink").finish_non_exhaustive()
    }
}

impl ReviewedLink {
    pub fn read(root: &Path) -> Option<Self> {
        let Remote::Exact(url) = (Cli { helper: None }).remote(root).ok()? else {
            return None;
        };
        let remotes = git::reviewed_remotes(root);
        if !remotes
            .iter()
            .any(|(name, fetch, _)| name == git::REMOTE && fetch == &url)
        {
            return None;
        }
        Some(Self {
            root: root.to_path_buf(),
            url,
            remotes,
        })
    }

    pub fn matches(&self, current: &Path) -> bool {
        current == self.root
    }

    /// The UI must present this review for confirmation. The Git adapter
    /// checks the entire snapshot again while holding repository ownership.
    pub fn disconnect(&self, current: &Path) -> Result<(), PublishError> {
        if !self.matches(current) {
            return Err(PublishError::new(
                Code::RemoteConflict,
                "The open folder changed.",
                false,
            ));
        }
        git::detach(&self.root, &self.url, &self.remotes)
    }
}

/// Identify one remote against the active deployment before asking Cloud for
/// authority. Ambiguous, unrelated and signed-out repositories stay local.
#[allow(clippy::result_large_err)]
pub fn resolve_repository(
    urls: &[String],
    api: Option<&str>,
    hosted_git_origin: Option<&str>,
    account: Option<(Arc<Broker>, Binding)>,
    cancel: &Cancellation,
) -> Result<Context, (Context, Option<Error>)> {
    match repository::precheck(
        urls.iter().map(String::as_str),
        api,
        hosted_git_origin,
        account.is_some(),
    ) {
        Precheck::Decided(context) => Ok(context),
        Precheck::Authorize(target) => {
            let Some((broker, binding)) = account else {
                return Ok(Context::WrongAccount);
            };
            repository::authorize(&broker, &binding, &target, cancel)
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/workspace/integration/po_client/application/workspace/publication.rs"]
mod integration_tests;
