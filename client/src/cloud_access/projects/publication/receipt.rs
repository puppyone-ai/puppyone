//! `cloud-publish-receipt.mjs`: Cloud's own record of one push attempt. A
//! first push whose response was lost asks Cloud what became of that exact
//! attempt instead of guessing from the ref alone: committed means the
//! attempt's commit created `main`; rejected means Cloud refused that attempt
//! for good. Anything else (missing, denied, pending, a mismatch, a redirect)
//! says nothing either way.
use super::{Code, PublishError, journal::Record};
use base64::Engine as _;
use serde_json::Value;
use std::time::Duration;

/// `refs/heads/main`, as Cloud names refs in a receipt.
const MAIN: &str = "refs/heads/main";
/// The receipt read is one bounded request.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// Reads a receipt: the response's status and JSON body, or `None` when no
/// response came (a redirect is refused, never followed).
pub trait Fetch: Send + Sync {
    fn get(&self, url: &url::Url, authorization: &str) -> Option<(u16, Value)>;
}

/// `receiptUrl`: the attempt's receipt under the journaled canonical remote,
/// which must be exactly `/git/<project>.git` over HTTPS (HTTP only on
/// loopback), without credentials, query or fragment.
pub fn receipt_url(record: &Record) -> Option<url::Url> {
    let id = uuid(&record.attempt.attempt_id)?;
    let project = record.project_id.as_deref()?;
    let mut url = url::Url::parse(record.canonical_remote_url.as_deref()?).ok()?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != format!("/git/{project}.git")
        || !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
    {
        return None;
    }
    let path = format!("{}/operations/{id}", url.path());
    url.set_path(&path);
    Some(url)
}

/// `readInitialPushReceipt`: the attempt's commit when Cloud committed it
/// onto an absent `main`; an error when Cloud rejected the attempt; `None`
/// when the receipt says nothing.
pub fn initial_push_receipt(
    fetch: &dyn Fetch,
    record: &Record,
    secret: &str,
) -> Result<Option<String>, PublishError> {
    let Some(url) = receipt_url(record) else {
        return Ok(None);
    };
    let username = record.credential_username.as_deref().unwrap_or_default();
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("{username}:{secret}"));
    let Some((status, body)) = fetch.get(&url, &format!("Basic {basic}")) else {
        return Ok(None);
    };
    read_receipt(record, status, &body)
}

/// What a receipt response says about the record's current attempt.
pub fn read_receipt(
    record: &Record,
    status: u16,
    body: &Value,
) -> Result<Option<String>, PublishError> {
    // Missing, denied, unavailable: never infer failure or success.
    if !(200..300).contains(&status) {
        return Ok(None);
    }
    let value = &body["data"];
    let Some(id) = uuid(&record.attempt.attempt_id) else {
        return Ok(None);
    };
    let project = record.project_id.as_deref();
    let result = &value["result"];
    let bound = value["project_id"].as_str() == project
        && value["request_key"].as_str() == Some(id.as_str())
        && result["project_id"].as_str() == project
        && result["status"] == value["status"];
    if !bound {
        return Ok(None);
    }
    let main = base64::engine::general_purpose::STANDARD.encode(MAIN);
    let refs = result["refs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let [only] = refs else {
        return Ok(None);
    };
    if only["name_b64"].as_str() != Some(main.as_str())
        || only["new"]["kind"] != "oid"
        || only["new"]["oid"].as_str() != Some(record.attempt.commit_oid.as_str())
    {
        return Ok(None);
    }
    match value["status"].as_str() {
        Some("committed") if only["observed"]["kind"] == "absent" => {
            Ok(Some(record.attempt.commit_oid.clone()))
        }
        Some("rejected") => Err(PublishError::new(
            Code::PushFailed,
            "Cloud rejected this push attempt.",
            true,
        )),
        _ => Ok(None),
    }
}

/// A lowercase UUID, or `None`.
fn uuid(value: &str) -> Option<String> {
    let parsed = uuid::Uuid::parse_str(value).ok()?;
    (value.len() == 36).then(|| parsed.hyphenated().to_string())
}

/// The receipt over HTTPS, through the Cloud client: one `GET` that never
/// follows a redirect, is never cached and gives up after [`TIMEOUT`].
pub struct Http;
impl Fetch for Http {
    fn get(&self, url: &url::Url, authorization: &str) -> Option<(u16, Value)> {
        crate::cloud_access::account::get_json(url, authorization, TIMEOUT)
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_client/cloud_access/projects/publication/receipt.rs"]
mod integration_tests;
