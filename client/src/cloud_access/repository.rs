//! `useCurrentRepositoryCloudContext` / `projectCloudContext.ts`: which Cloud
//! Project the open local checkout is associated with, resolved afresh from
//! its actual Git remotes and the current account. A resolved context is
//! ephemeral, never a stored folder binding; names never prove association.
//!
//! 1. Remotes: none → local-only; several identities → locator conflict.
//! 2. The locator's origin must be the configured API's (the legacy official
//!    HTTP form only as an in-memory hint) → otherwise wrong host.
//! 3. Without a session the location asks to sign in.
//! 4. `POST /projects/{id}/repository-context` for the exact target, with
//!    401 / 403 / 404 / retryable failures told apart.
use super::{
    Target, locator, recovery,
    workbench::{Refusal, authorize_target},
};
use crate::cloud_access::account::{Broker, Cancellation, Error as AuthError, model::Binding};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Context {
    LocalOnly,
    Resolving,
    Resolved {
        project: String,
        name: String,
        /// A Scope checkout's place in its Project: linked, never broadened
        /// into the whole Project.
        scope: Option<String>,
    },
    LocatorConflict,
    WrongHost {
        origin: String,
    },
    /// No session, or the session was refused (401).
    WrongAccount,
    NotAuthorized,
    NotFound {
        project: String,
    },
    TemporarilyUnavailable,
    /// The answer named another Project or Scope.
    Mismatch,
    Unresolvable,
}
/// `getProjectCloudLocationState`: what the Header location reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudState {
    Unavailable,
    Available,
    SignedOut,
    Resolving,
    Attention,
}
impl Context {
    pub fn cloud_state(&self, signed_in: bool) -> CloudState {
        match self {
            Self::Resolved { .. } => CloudState::Available,
            Self::Resolving => CloudState::Resolving,
            Self::LocalOnly => CloudState::Unavailable,
            Self::WrongAccount if !signed_in => CloudState::SignedOut,
            _ => CloudState::Attention,
        }
    }
    /// The resolved Project (`getResolvedCloudProjectId`).
    pub fn project(&self) -> Option<&str> {
        match self {
            Self::Resolved { project, .. } => Some(project),
            _ => None,
        }
    }
    /// The `cloud.message.*` explanation and its `{origin}` argument.
    pub fn message(&self) -> Option<(&'static str, Option<&str>)> {
        Some(match self {
            Self::LocalOnly | Self::Resolving | Self::Resolved { .. } => return None,
            Self::LocatorConflict => ("cloud.message.remote-locator-conflict", None),
            Self::WrongHost { origin } => ("cloud.message.remote-wrong-host", Some(origin)),
            Self::WrongAccount => ("cloud.message.remote-sign-in", None),
            Self::NotAuthorized => ("cloud.message.remote-not-authorized", None),
            Self::NotFound { .. } => ("cloud.message.remote-not-found", None),
            Self::TemporarilyUnavailable => ("cloud.message.remote-network-failed", None),
            Self::Mismatch => ("cloud.message.remote-response-mismatch", None),
            Self::Unresolvable => ("cloud.message.remote-unresolvable", None),
        })
    }
}

/// What the remotes alone decide, or the Project to authorize.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Precheck {
    Decided(Context),
    Authorize(Target),
}
/// Steps 1–3 without a request. `urls`: every fetch and push URL.
pub fn precheck<'a>(
    urls: impl IntoIterator<Item = &'a str> + Clone,
    api: Option<&str>,
    hosted_git_origin: Option<&str>,
    signed_in: bool,
) -> Precheck {
    let identities: std::collections::BTreeSet<_> = urls
        .clone()
        .into_iter()
        .filter_map(locator::parse_remote)
        .filter_map(|info| match info {
            locator::RemoteInfo::Project { origin, project } => Some((origin, project, None)),
            locator::RemoteInfo::Scope {
                origin,
                project,
                scope,
            } => Some((origin, project, Some(scope))),
            locator::RemoteInfo::AccessPoint { .. } => None,
        })
        .collect();
    if identities.len() > 1 {
        return Precheck::Decided(Context::LocatorConflict);
    }
    let Some(found) = locator::canonical_locator(urls) else {
        return Precheck::Decided(Context::LocalOnly);
    };
    if !locator::is_trusted_project_locator(&found.origin, api, hosted_git_origin) {
        return Precheck::Decided(Context::WrongHost {
            origin: found.origin,
        });
    }
    if !signed_in {
        return Precheck::Decided(Context::WrongAccount);
    }
    // A Scope checkout resolves as its exact Scope, keeping its owning
    // Project; it is never broadened into the whole Project.
    Precheck::Authorize(match found.scope {
        Some(scope_id) => Target::Scope {
            project_id: found.project,
            scope_id,
        },
        None => Target::ProjectRoot {
            project_id: found.project,
        },
    })
}

/// Step 4 on a worker. `Err` carries the failure for recovery decisions.
// The failure carries the partly resolved context back for the caller to show.
#[allow(clippy::result_large_err)]
pub(crate) fn authorize(
    broker: &Broker,
    binding: &Binding,
    target: &Target,
    cancel: &Cancellation,
) -> Result<Context, (Context, Option<AuthError>)> {
    let project = target.owner().unwrap_or_default().to_owned();
    match authorize_target(broker, binding, target, &cancel.child()) {
        Ok(context) => Ok(Context::Resolved {
            project: context.project.id,
            name: context.project.name,
            scope: match target {
                Target::Scope { .. } => context.scope_path,
                Target::ProjectRoot { .. } => None,
            },
        }),
        Err(refusal) => Err(refused(refusal, &project)),
    }
}
fn refused(refusal: Refusal, project: &str) -> (Context, Option<AuthError>) {
    let error = match refusal {
        Refusal::Auth(error) => error,
        Refusal::Invalid => return (Context::Mismatch, None),
        Refusal::Unreadable => return (Context::NotAuthorized, None),
    };
    let context = match error {
        // A new session resolves again under its own key.
        AuthError::SessionChanged | AuthError::Cancelled => Context::Resolving,
        AuthError::InvalidCredentials | AuthError::Http(401) => Context::WrongAccount,
        AuthError::Http(403) | AuthError::Service(403, _) => Context::NotAuthorized,
        AuthError::Http(404) | AuthError::Service(404, _) => Context::NotFound {
            project: project.to_owned(),
        },
        ref other if recovery::recoverable(other) || matches!(other, AuthError::Response(..)) => {
            Context::TemporarilyUnavailable
        }
        _ => Context::Unresolvable,
    };
    (context, Some(error))
}

#[cfg(test)]
#[path = "../../../tests/regression/cloud/unit/po_client/cloud_access/repository.rs"]
mod unit_tests;
