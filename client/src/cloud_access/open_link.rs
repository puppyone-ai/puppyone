//! The app's own link to a Cloud project (and, from a chat app's "Open in
//! PuppyOne", to one of its hosted Agent conversations):
//! `<scheme>://cloud/projects/{project_id}[?session={session_id}]`. A link
//! only names what to open; whether the person may see it is the Cloud's
//! answer to the ordinary opening.

/// What a well-formed link names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectLink {
    pub project: String,
    /// The hosted Agent conversation to show; `None` when the link names no
    /// usable one (a malformed id is the same as none).
    pub session: Option<String>,
}

/// Whether `url` is this scheme's Cloud link at all (well formed or not): a
/// malformed one is still ours to ignore, not another handler's.
pub fn is_project_link(url: &str, scheme: &str) -> bool {
    url.strip_prefix(scheme)
        .and_then(|rest| rest.strip_prefix("://cloud/"))
        .is_some()
}

/// `<scheme>://cloud/projects/{project_id}?session={session_id}`. Ids follow
/// the rules of the Cloud client's own path segments, so nothing that would
/// need escaping reaches a request. `None` for any other host, path or id.
pub fn parse(url: &str, scheme: &str) -> Option<ProjectLink> {
    if url.len() > 2048 {
        return None;
    }
    let url = url::Url::parse(url.trim()).ok()?;
    if url.scheme() != scheme
        || url.host_str() != Some("cloud")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let project = url.path().strip_prefix("/projects/")?;
    if !super::model::identifier(project) {
        return None;
    }
    let mut sessions = url.query_pairs().filter(|(key, _)| key == "session");
    let session = sessions
        .next()
        .filter(|_| sessions.next().is_none())
        .map(|(_, value)| value.into_owned())
        .filter(|value| super::services::segment(value).is_ok());
    Some(ProjectLink {
        project: project.to_owned(),
        session,
    })
}

#[cfg(test)]
#[path = "../../../tests/regression/cloud/unit/po_client/cloud_access/open_link.rs"]
mod unit_tests;
