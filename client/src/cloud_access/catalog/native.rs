//! A malformed response must not remove an account's visible projects.
use super::{CloudEntry, parse_projects, projects_request};
use crate::cloud_access::account::{Broker, Error, model::Binding};

pub(crate) fn read_projects(broker: &Broker, binding: &Binding) -> Result<Vec<CloudEntry>, Error> {
    let value = broker.request(binding, &projects_request())?;
    if !value["data"].is_array() {
        return Err(Error::InvalidResponse);
    }
    Ok(parse_projects(&value))
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/integration/po_client/cloud_access/catalog/native.rs"]
mod integration_tests;
