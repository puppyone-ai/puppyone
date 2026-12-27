//! A malformed response must not remove an account's visible projects.
use super::{CloudEntry, parse_projects, parse_time, projects_request, segment};
use crate::cloud_access::account::{Broker, Error, model::Binding};
use http::Method;
use po_contracts::cloud::ApiRequest;

pub(crate) fn read_projects(broker: &Broker, binding: &Binding) -> Result<Vec<CloudEntry>, Error> {
    let value = broker.request(binding, &projects_request())?;
    if !value["data"].is_array() {
        return Err(Error::InvalidResponse);
    }
    Ok(parse_projects(&value))
}

/// A failed lookup leaves the last successful activity date unchanged.
pub(crate) fn last_activity(broker: &Broker, binding: &Binding, project: &str) -> Option<i64> {
    let id = segment(project).ok()?;
    let request = ApiRequest {
        idempotency_key: None,
        method: Method::GET,
        path: format!("/content/{id}/commits"),
        query: vec![
            ("limit".into(), "1".into()),
            ("order".into(), "topo".into()),
        ],
        body: None,
    };
    let value = broker.request(binding, &request).ok()?;
    let commits = value["data"]["commits"]
        .as_array()
        .or(value["data"].as_array())?;
    commits
        .iter()
        .filter_map(|c| parse_time(&c["created_at"]))
        .max()
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_client/cloud_access/catalog/native.rs"]
mod integration_tests;
